//! Écran commun aux outils : réponses, question en cours, avancement et bilan.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crossterm::style::Color;
use eframe::egui::{
    self, text::LayoutJob, vec2, Align, Color32, Context, FontId, Frame, Key, Layout, Margin,
    Panel, RichText, Role, ScrollArea, Sense, TextFormat, Ui, WidgetInfo,
};

use super::theme::{
    self, back, bar, button, card, link, strong, title, ALERT, AMBER, EDGE, GREY, INK, PANEL, SEA,
};
use crate::core::process::{open_folder, show_file};
use crate::core::screen::{Line, BAD, GOOD, MUTED, RULE, SUN};
use crate::core::stage::{self, Ask, Item, Place, Reply, State};

/// Colonne des libellés.
const LABELS: f32 = 230.0;
/// Les messages plus anciens restent en mémoire, sans ralentir l'affichage.
const SHOWN_ITEMS: usize = 500;

type Run = Arc<dyn Fn() -> io::Result<u8> + Send + Sync>;

pub struct Tool {
    name: String,
    detail: String,
    /// Rubrique où revenir.
    place: String,
    run: Run,
    thread: Option<JoinHandle<()>>,
    /// Saisie en cours, et la question à laquelle elle répond.
    text: String,
    turn: usize,
    output: Option<PathBuf>,
}

/// Ce que l'utilisateur demande à l'écran.
enum Wish {
    Reply(Reply),
    Stop,
    Again,
    Leave,
}

impl Tool {
    pub fn start(
        name: &str,
        detail: &str,
        place: &str,
        prefill: Option<&Path>,
        run: impl Fn() -> io::Result<u8> + Send + Sync + 'static,
    ) -> Self {
        let mut tool = Tool {
            name: name.into(),
            detail: detail.into(),
            place: place.into(),
            run: Arc::new(run),
            thread: None,
            text: String::new(),
            turn: 0,
            output: None,
        };
        tool.launch(prefill);
        tool
    }

    fn launch(&mut self, prefill: Option<&Path>) {
        self.leave();
        self.output = None;
        let run = self.run.clone();
        let prefill = prefill.map(|path| path.display().to_string());
        self.thread = Some(stage::start(prefill, move || run()));
    }

    /// Un travail est en cours : ni question, ni bilan à l'écran.
    pub fn is_running(&self) -> bool {
        let state = stage::state();
        self.thread.is_some() && state.ask.is_none() && state.finished.is_none()
    }

    pub fn is_named(&self, name: &str) -> bool {
        self.name == name
    }

    /// Code de fin, une fois l'outil terminé.
    pub fn finished(&self) -> Option<u8> {
        stage::state().finished
    }

    /// Quitte la question affichée ; à n'appeler que si rien n'est en cours.
    pub fn leave(&mut self) {
        stage::reply(Reply::Abort);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    /// Prend en compte les fichiers déposés.
    pub fn update(&mut self, ctx: &Context) {
        let dropped = theme::dropped(ctx);
        if dropped.is_empty() {
            return;
        }
        let place = stage::state().ask.as_ref().map(|ask| ask.place);
        if let Some(answer) = place.and_then(|place| answer(place, &dropped)) {
            stage::reply(Reply::Answer(answer));
        }
    }

    /// Affiche l'outil ; vrai si l'utilisateur veut revenir à la liste.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let mut wish = None;
        {
            let state = stage::state();
            if state.turn != self.turn {
                self.turn = state.turn;
                self.text = state
                    .ask
                    .as_ref()
                    .map_or_else(String::new, |ask| ask.draft.clone());
            }
            let running = state.ask.is_none() && state.finished.is_none();
            ui.add_enabled_ui(!running, |ui| {
                if back(ui, &self.place).clicked() {
                    wish = Some(Wish::Leave);
                }
            });
            title(ui, &self.name, &self.detail);
            ui.add_space(10.0);
            if state.finished.is_some() {
                let silent = !state.items.iter().any(|item| matches!(item, Item::Line(_)));
                if silent && state.finished == Some(0) {
                    // « Retour » choisi dans l'outil : il n'y a rien à lire.
                    wish = Some(Wish::Leave);
                }
                self.output = self.output.take().or_else(|| find_output(&state.items));
            }
            Panel::bottom("état")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin {
                    top: 12,
                    ..Margin::ZERO
                }))
                .show(ui, |ui| {
                    if let Some(code) = state.finished {
                        end(ui, code, self.output.as_deref(), &self.place, &mut wish);
                    } else if running {
                        progress(ui, &state, &mut wish);
                    }
                });
            ScrollArea::vertical()
                .auto_shrink(false)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.scope(|ui| transcript(ui, &state, &mut wish));
                    if let Some(ask) = &state.ask {
                        ui.add_space(8.0);
                        ui.push_id(state.turn, |ui| {
                            question(ui, ask, &mut self.text, &mut wish)
                        });
                    }
                });
        }
        match wish {
            None => {}
            Some(Wish::Reply(reply)) => stage::reply(reply),
            Some(Wish::Stop) => stage::stop(),
            Some(Wish::Again) => self.launch(None),
            Some(Wish::Leave) => {
                self.leave();
                return true;
            }
        }
        false
    }
}

/// Chemins choisis, sous la forme attendue par la question.
fn answer(place: Place, paths: &[PathBuf]) -> Option<String> {
    let first = paths.first()?;
    match place {
        Place::None => None,
        // Les outils lisent plusieurs chemins entre guillemets, comme dans un terminal.
        Place::Folders => Some(
            paths
                .iter()
                .map(|path| format!("\"{}\"", path.display()))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => Some(first.display().to_string()),
    }
}

/// Dernier élément créé que les messages citent.
fn find_output(items: &[Item]) -> Option<PathBuf> {
    let lines: Vec<String> = items
        .iter()
        .filter_map(|item| match item {
            Item::Line(line) => Some(line.text()),
            Item::Answer { .. } => None,
        })
        .collect();
    let is_output = |line: &&String| {
        ["Sortie", "Emplacement", "Dossier de", "Retrouvez"]
            .iter()
            .any(|word| line.contains(word))
    };
    let named = lines.iter().rev().filter(is_output);
    named
        .chain(lines.iter().rev())
        .find_map(|line| path_in(line))
}

/// Chemin complet et existant à la fin d'un message.
fn path_in(line: &str) -> Option<PathBuf> {
    let colon = line
        .match_indices(':')
        .map(|(index, _)| index)
        .find(|index| *index > 0 && line[index + 1..].starts_with(['\\', '/']))?;
    let letter = line[..colon].char_indices().next_back()?.0;
    let path = PathBuf::from(line[letter..].trim_end_matches([' ', '.', '\'']));
    (path.is_absolute() && path.exists()).then_some(path)
}

fn color(color: Color) -> Color32 {
    match color {
        SUN => AMBER,
        GOOD => SEA,
        BAD => ALERT,
        MUTED => GREY,
        RULE => EDGE,
        _ => INK,
    }
}

fn job(parts: &[(String, Color, bool)], width: f32, tree: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for (text, shade, bold) in parts {
        let font = match (tree, bold) {
            (true, _) => FontId::monospace(14.0),
            (_, true) => theme::strong_font(15.0),
            _ => FontId::proportional(15.0),
        };
        job.append(text, 0.0, TextFormat::simple(font, color(*shade)));
    }
    job
}

/// Une ligne : un texte, ou un libellé et sa valeur alignés.
fn row(ui: &mut Ui, left: LayoutJob, right: Option<LayoutJob>) {
    let room = ui.available_width();
    let text = match &right {
        Some(right) => format!("{} : {}", left.text.trim(), right.text),
        None => left.text.clone(),
    };
    let left = ui.painter().layout_job(left);
    let start = LABELS.max(left.size().x + 14.0);
    let right = right.map(|mut job| {
        job.wrap.max_width = (room - start).max(80.0);
        ui.painter().layout_job(job)
    });
    let height = right
        .as_ref()
        .map_or(0.0, |right| right.size().y)
        .max(left.size().y);
    let (rect, response) = ui.allocate_exact_size(vec2(room, height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    if ui.is_rect_visible(rect) {
        ui.painter().galley(rect.min, left, INK);
        if let Some(right) = right {
            ui.painter().galley(rect.min + vec2(start, 0.0), right, INK);
        }
    }
}

fn line(ui: &mut Ui, line: &Line) {
    let parts = line.parts();
    if line.is_blank() {
        ui.add_space(6.0);
        return;
    }
    // Un intertitre est une ligne entière dans la couleur d'accent.
    if let [(text, SUN, true)] = parts {
        ui.label(strong(text.trim(), 17.0));
        return;
    }
    let width = ui.available_width();
    if let (true, Some((value, label))) = (line.is_pair(), parts.split_last()) {
        let label: Vec<_> = label
            .iter()
            .map(|(text, shade, bold)| (text.trim_end().to_string(), *shade, *bold))
            .map(|(text, shade, bold)| match shade {
                GOOD | SUN if bold => (format!("{text}  "), shade, bold),
                _ => (text, shade, bold),
            })
            .collect();
        row(
            ui,
            job(&label, width, false),
            Some(job(std::slice::from_ref(value), width, false)),
        );
        return;
    }
    let tree = parts.iter().any(|(text, ..)| text.contains("── "));
    row(ui, job(parts, width, tree), None);
}

fn transcript(ui: &mut Ui, state: &State, wish: &mut Option<Wish>) {
    let skipped = state.items.len().saturating_sub(SHOWN_ITEMS);
    if skipped > 0 {
        let text = format!("{skipped} lignes plus anciennes ne sont pas affichées.");
        ui.label(RichText::new(text).color(GREY));
    }
    ui.spacing_mut().interact_size.y = 0.0;
    let form = state.ask.as_ref().and_then(|ask| ask.form);
    for (index, item) in state.items.iter().enumerate().skip(skipped) {
        match item {
            Item::Line(content) => line(ui, content),
            Item::Answer { step, label, shown } => {
                let step = step.filter(|_| form.is_some_and(|start| index >= start));
                let part = |text: &str, shade| [(text.to_string(), shade, false)];
                ui.horizontal(|ui| {
                    if let Some(step) = step {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            let name = format!("Modifier : {label}");
                            if link(ui, "Modifier", &name).clicked() {
                                *wish = Some(Wish::Reply(Reply::BackTo(step)));
                            }
                            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                let width = ui.available_width();
                                let label = job(&part(label, MUTED), width, false);
                                row(
                                    ui,
                                    label,
                                    Some(job(&part(shown, Color::Reset), width, false)),
                                );
                            });
                        });
                    } else {
                        let width = ui.available_width();
                        let label = job(&part(label, MUTED), width, false);
                        row(
                            ui,
                            label,
                            Some(job(&part(shown, Color::Reset), width, false)),
                        );
                    }
                });
            }
        }
    }
}

fn question(ui: &mut Ui, ask: &Ask, text: &mut String, wish: &mut Option<Wish>) {
    let hovered = ask.place != Place::None && theme::is_dropping(ui);
    let response = Frame::new()
        .fill(PANEL)
        .stroke(egui::Stroke::new(
            2.0,
            if hovered { SEA } else { Color32::TRANSPARENT },
        ))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(22, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(strong(&ask.label, 20.0));
            if !ask.hint.is_empty() {
                ui.label(RichText::new(&ask.hint).color(GREY));
            }
            ui.add_space(8.0);
            if ask.choices.is_empty() {
                entry(ui, ask, text, wish);
            } else {
                choose(ui, ask, wish);
            }
            if let Some(error) = &ask.error {
                ui.add_space(4.0);
                ui.label(RichText::new(error).color(ALERT));
            }
        });
    // Une nouvelle question est amenée à l'écran.
    let seen = ui.scope_id().with("vue");
    // La hauteur de la liste n'est à jour qu'après quelques passages.
    let passes: u8 = ui.data(|data| data.get_temp(seen).unwrap_or(0));
    if passes < 4 {
        ui.data_mut(|data| data.insert_temp(seen, passes + 1));
        response.response.scroll_to_me(Some(Align::Max));
        ui.ctx().request_repaint();
    }
}

fn choose(ui: &mut Ui, ask: &Ask, wish: &mut Option<Wish>) {
    let answer = |key: &str| Some(Wish::Reply(Reply::Answer(key.into())));
    let chosen = if ask.draft.is_empty() {
        &ask.default
    } else {
        &ask.draft
    };
    if ask.choices.iter().all(|choice| choice.detail.is_empty()) && ask.choices.len() == 2 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (index, choice) in ask.choices.iter().enumerate() {
                let primary = if chosen.is_empty() {
                    index == 0
                } else {
                    *chosen == choice.key
                };
                if button(ui, &choice.name, primary, vec2(110.0, 44.0)).clicked() {
                    *wish = answer(&choice.key);
                }
            }
        });
        return;
    }
    for choice in &ask.choices {
        // La fenêtre a déjà son lien de retour.
        if choice.key == "0" && choice.name == "Quitter" {
            continue;
        }
        if card(ui, &choice.name, &choice.detail, *chosen == choice.key).clicked() {
            *wish = answer(&choice.key);
        }
    }
}

fn entry(ui: &mut Ui, ask: &Ask, text: &mut String, wish: &mut Option<Wish>) {
    let mut picked = None;
    let folder = matches!(ask.place, Place::Folder | Place::Folders | Place::Any);
    let file = matches!(ask.place, Place::File | Place::Any);
    // Sans dossier proposé, choisir est l'action principale.
    let required = ask.place != Place::None && ask.default.is_empty();
    if folder || file {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let size = vec2(170.0, 44.0);
            if folder && button(ui, "Choisir un dossier", required, size).clicked() {
                picked = match ask.place {
                    Place::Folders => rfd::FileDialog::new().pick_folders(),
                    _ => rfd::FileDialog::new().pick_folder().map(|path| vec![path]),
                };
            }
            if file && button(ui, "Choisir un fichier", required && !folder, size).clicked() {
                picked = rfd::FileDialog::new().pick_file().map(|path| vec![path]);
            }
        });
        ui.add_space(4.0);
    }
    if let Some(path) = picked.and_then(|paths| answer(ask.place, &paths)) {
        *wish = Some(Wish::Reply(Reply::Answer(path)));
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let hint = if required {
            "ou collez son chemin ici"
        } else {
            &ask.default
        };
        let short = ask.place == Place::None && ask.default.parse::<f64>().is_ok();
        let width = if short {
            160.0
        } else {
            ui.available_width() - 134.0
        };
        let field = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(RichText::new(hint).color(GREY))
                .background_color(theme::WHITE)
                .margin(Margin::symmetric(12, 11))
                .desired_width(width),
        );
        let seen = ui.scope_id().with("saisie");
        if !ui.data(|data| data.get_temp(seen).unwrap_or(false)) {
            ui.data_mut(|data| data.insert_temp(seen, true));
            field.request_focus();
        }
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let ready = !required || !text.trim().is_empty();
        let next = ui
            .add_enabled_ui(ready, |ui| {
                button(ui, "Continuer", !required, vec2(120.0, 42.0)).clicked()
            })
            .inner;
        if next || entered {
            *wish = Some(Wish::Reply(Reply::Answer(text.trim().into())));
        }
    });
}

fn progress(ui: &mut Ui, state: &State, wish: &mut Option<Wish>) {
    let stopping = stage::is_stopping();
    let height = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 0.0);
    for gauge in &state.gauges {
        ui.horizontal(|ui| {
            ui.set_height(22.0);
            ui.label(strong(format!("{} : {}", gauge.label, gauge.count), 15.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(&gauge.left).color(GREY));
            });
        });
        bar(
            ui,
            gauge.ratio as f32,
            vec2(ui.available_width(), 12.0),
            SEA,
        );
        if !gauge.item.is_empty() {
            ui.add(egui::Label::new(RichText::new(&gauge.item).color(GREY)).truncate());
        }
        ui.add_space(6.0);
    }
    ui.spacing_mut().interact_size.y = height;
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!stopping, |ui| {
            if button(ui, "Arrêter", false, vec2(120.0, 44.0)).clicked() {
                *wish = Some(Wish::Stop);
            }
        });
        if state.gauges.is_empty() || stopping {
            ui.add(egui::Spinner::new().size(20.0).color(SEA));
            let text = match (stopping, &*state.status) {
                (true, _) => "Arrêt en cours...",
                (_, "") => "En cours...",
                (_, status) => status,
            };
            ui.label(RichText::new(text).color(GREY));
        }
    });
    ui.ctx().request_repaint_after(Duration::from_millis(250));
}

fn end(ui: &mut Ui, code: u8, output: Option<&Path>, place: &str, wish: &mut Option<Wish>) {
    if code != 0 {
        let (text, color) = match code {
            130 => ("Arrêté avant la fin.", GREY),
            _ => ("Terminé avec des erreurs.", ALERT),
        };
        ui.label(strong(text, 15.0).color(color));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if let Some(path) = output {
            if button(ui, "Ouvrir le dossier", true, vec2(0.0, 46.0)).clicked() {
                let _ = if path.is_dir() {
                    open_folder(path)
                } else {
                    show_file(path)
                };
            }
        }
        if button(ui, "Recommencer", output.is_none(), vec2(0.0, 46.0)).clicked() {
            *wish = Some(Wish::Again);
        }
        if button(ui, &format!("Retour : {place}"), false, vec2(0.0, 46.0)).clicked() {
            *wish = Some(Wish::Leave);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dossier_cite_par_le_bilan() {
        let folder = std::env::temp_dir();
        let shown = folder.display().to_string();
        let shown = shown.trim_end_matches('\\');
        let line = |text: String| Item::Line(Line::new().add(text, Color::Reset));
        assert_eq!(path_in(&format!("créé dans {shown}")), Some(shown.into()));
        assert_eq!(path_in("Durée : 3 s"), None);
        assert_eq!(path_in(&format!("{shown}\\absent-ici")), None);
        let root = &shown[..3];
        let items = [
            line(format!("Sortie : {shown}")),
            line(format!("Analyse de {root}")),
        ];
        assert_eq!(find_output(&items), Some(shown.into()));
        assert_eq!(find_output(&items[1..]), Some(root.into()));
        let paths = [PathBuf::from("a b"), PathBuf::from("c")];
        assert_eq!(answer(Place::Folders, &paths).unwrap(), "\"a b\" \"c\"");
        assert_eq!(answer(Place::Any, &paths).unwrap(), "a b");
        assert_eq!(answer(Place::None, &paths), None);
    }
}

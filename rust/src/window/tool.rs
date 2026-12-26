//! Travail d'un outil : avancement, questions restantes et bilan.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossterm::style::Color;
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align, Color32, CursorIcon, FontId, Frame, Key, Layout,
    Margin, Rect, RichText, Role, ScrollArea, Sense, Stroke, TextFormat, Ui, WidgetInfo,
};

use super::parts::{cell, figure, files, grouped, paint, segments, shape};
use super::report::{bottom, framed, sorted_table, stop_bar, table, verdict, watching, Name};
use super::theme::{self, bar, button, card, colors, focus, link, strong};
use crate::core::format::{format_duration, format_size_short};
use crate::core::process::{open_folder, show_file};
use crate::core::screen::{Line, BAD, GOOD, MUTED, RULE, SUN};
use crate::core::stage::{self, Answers, Ask, Item, Place, Reply, Share, State, Way, Work};

/// Colonne des libellés.
const LABELS: f32 = 230.0;
/// Les messages plus anciens restent en mémoire, sans ralentir l'affichage.
const SHOWN_ITEMS: usize = 500;

type Run = Arc<dyn Fn() -> io::Result<u8> + Send + Sync>;

/// Mots propres à un outil pour nommer ce qui arrive aux fichiers.
#[derive(Clone, Copy)]
pub struct Words {
    /// Dans le tableau : « Convertie », puis sous le chiffre : « converties ».
    pub done: (&'static str, &'static str),
    pub skipped: (&'static str, &'static str),
    pub kept: (&'static str, &'static str),
    pub failed: (&'static str, &'static str),
}

impl Words {
    pub const fn new(one: &'static str, several: &'static str) -> Self {
        Words {
            done: (one, several),
            skipped: ("Déjà fait", "déjà faits"),
            kept: ("Gardé", "gardés"),
            failed: ("À revoir", "à revoir"),
        }
    }
}

/// Outil lancé : avancement, questions restantes, puis bilan.
pub struct Job {
    run: Run,
    known: Answers,
    words: Words,
    /// Jusqu'à l'arrêt.
    live: bool,
    /// Des réglages peuvent être modifiés à la fin.
    editable: bool,
    /// Un dossier de résultats peut être ouvert à la fin.
    results: bool,
    thread: Option<JoinHandle<()>>,
    /// Saisie en cours, et la question à laquelle elle répond.
    text: String,
    turn: usize,
    started: Instant,
    seconds: Option<f64>,
    stopped: bool,
    output: Option<PathBuf>,
    /// Montrer les messages de l'outil plutôt que le tableau.
    messages: bool,
    /// Liste affichée : dossiers ou fichiers.
    list: usize,
}

/// Ce que l'utilisateur demande à l'écran.
enum Wish {
    Reply(Reply),
    Again,
    Edit,
}

impl Job {
    pub fn start(
        words: Words,
        known: Answers,
        run: impl Fn() -> io::Result<u8> + Send + Sync + 'static,
    ) -> Self {
        let mut job = Job {
            run: Arc::new(run),
            known,
            words,
            live: false,
            editable: true,
            results: true,
            thread: None,
            text: String::new(),
            turn: 0,
            started: Instant::now(),
            seconds: None,
            stopped: false,
            output: None,
            messages: false,
            list: 0,
        };
        job.launch();
        job
    }

    /// Sans réglages à modifier ensuite.
    pub fn fixed(mut self) -> Self {
        self.editable = false;
        self
    }

    /// Sans dossier de résultats à ouvrir.
    pub fn in_place(mut self) -> Self {
        self.results = false;
        self
    }

    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    fn launch(&mut self) {
        self.started = Instant::now();
        self.seconds = None;
        self.stopped = false;
        self.output = None;
        self.messages = false;
        let run = self.run.clone();
        self.thread = Some(stage::start(self.known.clone(), move || {
            run().inspect_err(stage::failure)
        }));
    }

    /// Un travail est en cours : ni question, ni bilan à l'écran.
    pub fn is_running(&self) -> bool {
        let state = stage::state();
        self.thread.is_some() && state.ask.is_none() && state.finished.is_none()
    }

    pub fn is_finished(&self) -> bool {
        stage::state().finished.is_some()
    }

    /// Affiche l'outil ; vrai si l'utilisateur veut revenir aux réglages.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let mut wish = None;
        {
            let state = stage::state();
            if state.turn != self.turn {
                self.turn = state.turn;
                let draft = state.ask.as_ref().map(|ask| ask.draft.clone());
                self.text = draft.unwrap_or_default();
            }
            self.stopped |= stage::is_stopping();
            if let Some(code) = state.finished {
                self.seconds
                    .get_or_insert_with(|| self.started.elapsed().as_secs_f64());
                self.output = self.output.take().or_else(|| find_output(&state.items));
                self.report(ui, &state, code, &mut wish);
            } else if let Some(ask) = &state.ask {
                bottom(ui, |ui| {
                    ui.push_id(state.turn, |ui| {
                        question(ui, ask, &mut self.text, &mut wish)
                    });
                });
                self.content(ui, &state);
            } else {
                self.running(ui, &state);
            }
        }
        match wish {
            None => {}
            Some(Wish::Reply(reply)) => stage::reply(reply),
            Some(Wish::Again) => self.launch(),
            Some(Wish::Edit) => return true,
        }
        false
    }

    fn running(&self, ui: &mut Ui, state: &State) {
        let empty = Work::default();
        let work = state.work.as_ref().unwrap_or(&empty);
        let resting = work.next.is_some();
        stop_bar(
            ui,
            if self.live {
                "Laissez SudSuite ouvert pour continuer."
            } else {
                "Si vous arrêtez, ce qui est déjà fait est gardé."
            },
        );
        framed(ui, |ui| {
            if resting {
                watching(ui, work, "Tout est à jour pour le moment.");
                return;
            }
            if let Some(gauge) = state.gauges.first() {
                let percent = (gauge.ratio * 100.0).floor();
                ui.label(strong(format!("{percent:.0} %"), 40.0));
                ui.horizontal(|ui| {
                    ui.set_height(22.0);
                    let text = format!("{} : {}", gauge.label, gauge.count);
                    ui.label(RichText::new(text).color(colors().grey));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(strong(&gauge.left, 15.0));
                    });
                });
                let size = vec2(ui.available_width(), 14.0);
                bar(ui, gauge.ratio as f32, size, colors().sea);
                current(ui, &gauge.item);
                return;
            }
            let text = if state.status.is_empty() {
                "En cours..."
            } else {
                &state.status
            };
            ui.label(strong(text, 20.0));
            if work.total > 0 {
                let text = format!("{} sur {}", work.done, work.total);
                ui.label(RichText::new(text).color(colors().grey));
                let ratio = work.done as f32 / work.total as f32;
                bar(ui, ratio, vec2(ui.available_width(), 14.0), colors().sea);
            }
            current(ui, &work.current);
        });
        if !work.deeds.is_empty() {
            ui.add_space(14.0);
            self.figures(ui, work);
            ui.add_space(14.0);
            // Les derniers d'abord.
            let count = work.deeds.len();
            let deed = |row: usize| &work.deeds[count - 1 - row];
            table(ui, count, deed, |way| self.name(way));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    fn figures(&self, ui: &mut Ui, work: &Work) {
        let words = &self.words;
        let mut figures = Vec::new();
        // « 1 convertie », « 2 converties ».
        let named = |count: usize, (one, several): (&str, &str)| match count {
            1 => one.to_lowercase(),
            _ => several.into(),
        };
        for (way, names) in [
            (Way::Done, words.done),
            (Way::Kept, words.kept),
            (Way::Skipped, words.skipped),
        ] {
            if work.count(way) > 0 {
                figures.push((work.count(way), named(work.count(way), names), false));
            }
        }
        if work.same > 0 {
            figures.push((work.same, "intacts".into(), false));
        }
        let failed = work.count(Way::Failed);
        figures.push((failed, named(failed, words.failed), failed > 0));
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.columns(figures.len(), |columns| {
            for (ui, (value, text, serious)) in columns.iter_mut().zip(figures) {
                figure(ui, value, &text, serious);
            }
        });
    }

    fn name(&self, way: Way) -> Name<'static> {
        let words = &self.words;
        match way {
            Way::Kept => (shape::SHIELD, words.kept.0, colors().sea),
            Way::Skipped => (shape::EYE, words.skipped.0, colors().grey),
            Way::Failed => (shape::WARNING, words.failed.0, colors().alert),
            _ => (shape::CHECK, words.done.0, colors().sea),
        }
    }

    /// Conclusion, puis tableau, répartition ou messages.
    fn content(&mut self, ui: &mut Ui, state: &State) {
        let empty = Work::default();
        let work = state.work.as_ref().unwrap_or(&empty);
        let (heading, detail, mark, color) = self.conclusion(state, work);
        if !heading.is_empty() {
            verdict(ui, &heading, &detail, mark, color);
            ui.add_space(14.0);
        }
        let shares = work.shares.iter().any(|shares| !shares.is_empty());
        if self.messages || work.deeds.is_empty() && !shares {
            // Une conclusion suffit : les messages la répètent.
            if self.messages || state.ask.is_some() {
                messages(ui, state);
            }
        } else if shares {
            if !work.shares[1].is_empty() {
                let options = [(0, "Dossiers", None), (1, "Plus gros fichiers", None)];
                segments(ui, &mut self.list, &options);
                ui.add_space(8.0);
            }
            let list = &work.shares[self.list.min(1)];
            let total = work.shares[0].first().map_or(0, |root| root.size);
            weights(ui, list, total);
        } else {
            self.figures(ui, work);
            ui.add_space(14.0);
            sorted_table(ui, &work.deeds, |way| self.name(way));
        }
    }

    fn report(&mut self, ui: &mut Ui, state: &State, code: u8, wish: &mut Option<Wish>) {
        let work = state.work.as_ref();
        let detailed = work.is_some_and(|work| {
            !work.deeds.is_empty() || work.shares.iter().any(|shares| !shares.is_empty())
        });
        bottom(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let size = vec2(0.0, 46.0);
                let done = work.is_some_and(|work| work.changes() > 0 || work.verdict.is_some());
                let output = self.output.as_deref().filter(|_| code == 0 || done);
                let output = output.filter(|_| self.results);
                if let Some(path) = output {
                    if button(ui, "Ouvrir le dossier", true, size).clicked() {
                        let _ = if path.is_dir() {
                            open_folder(path)
                        } else {
                            show_file(path)
                        };
                    }
                }
                if self.editable
                    && button(ui, "Modifier les réglages", output.is_none(), size).clicked()
                {
                    *wish = Some(Wish::Edit);
                }
                if (!self.editable || code != 0) && button(ui, "Recommencer", false, size).clicked()
                {
                    *wish = Some(Wish::Again);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = match (self.messages, detailed) {
                        (false, _) => "Voir le détail",
                        (_, true) => "Voir la liste",
                        _ => "Masquer le détail",
                    };
                    if link(ui, text, text).clicked() {
                        self.messages = !self.messages;
                    }
                });
            });
        });
        self.content(ui, state);
    }

    fn conclusion(&self, state: &State, work: &Work) -> (String, String, &'static str, Color32) {
        let failed = work.count(Way::Failed);
        let done = work.count(Way::Done);
        let warned = failed > 0 || state.finished.is_some_and(|code| code != 0);
        let (mark, color) = if warned {
            (shape::WARNING, colors().amber)
        } else {
            (shape::CHECK, colors().sea)
        };
        if let (false, Some((title, detail))) = (self.stopped, &work.verdict) {
            return (title.clone(), detail.clone(), mark, color);
        }
        let Some(code) = state.finished else {
            return (String::new(), String::new(), mark, color);
        };
        let time = format_duration(self.seconds.unwrap_or_default());
        let treated = format!("{} {} en {time}.", grouped(done), {
            let (one, several) = self.words.done;
            if done > 1 {
                several.to_string()
            } else {
                one.to_lowercase()
            }
        });
        if self.live && done == 0 {
            return ("Arrêté".into(), "Rien n'a changé.".into(), mark, color);
        }
        if self.stopped || code == 130 {
            let title = if self.live {
                "Arrêté"
            } else {
                "Arrêté avant la fin"
            };
            return (title.into(), treated, mark, color);
        }
        if failed > 0 {
            let title = if done == 0 {
                "Rien n'a pu être fait".into()
            } else {
                {
                    let plural = if failed > 1 { "s" } else { "" };
                    format!("Terminé, sauf pour {} élément{plural}", grouped(failed))
                }
            };
            return (title, treated, mark, color);
        }
        if code != 0 {
            // La cause est dans l'erreur, sinon dans le dernier message.
            let last = || state.items.iter().rev().find_map(Item::text);
            let cause = work.failure.clone().or_else(last).unwrap_or_default();
            let cause = cause.trim_start_matches(|letter: char| !letter.is_alphanumeric());
            return (
                "Impossible de terminer".into(),
                cause.into(),
                mark,
                colors().alert,
            );
        }
        if done == 0 {
            let detail = match work.count(Way::Skipped) {
                0 => state.items.iter().rev().find_map(Item::text),
                _ => Some("Tout était déjà fait.".into()),
            };
            return (
                "Rien à faire".into(),
                detail.unwrap_or_default(),
                mark,
                color,
            );
        }
        ("C'est fait".into(), treated, mark, color)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // Un travail en cours s'arrête proprement ; une question est abandonnée.
        if !self.is_finished() {
            stage::stop();
            stage::reply(Reply::Abort);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Élément en cours, avec un signe d'activité.
fn current(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(16.0).color(colors().sea));
        ui.add(egui::Label::new(RichText::new(text).color(colors().grey)).truncate());
    });
}

fn messages(ui: &mut Ui, state: &State) {
    ScrollArea::vertical()
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            transcript(ui, state);
        });
}

/// Poids de chaque élément ; un clic l'ouvre dans l'Explorateur.
fn weights(ui: &mut Ui, shares: &[Share], total: u64) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, 38.0, shares.len(), |ui, rows| {
            for share in &shares[rows] {
                let size = vec2(ui.available_width() - 14.0, 38.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let label = format!("Ouvrir {}", share.name);
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                if response.hovered() {
                    ui.painter().rect_filled(rect, 6, colors().ground);
                }
                let line = Stroke::new(1.0, colors().faint);
                ui.painter().hline(rect.x_range(), rect.bottom(), line);
                let ratio = share.size as f32 / total.max(1) as f32;
                let right = rect.right() - 8.0;
                let middle = rect.left() + rect.width() * 0.48;
                let left = rect.left() + 8.0 + 20.0 * share.depth.min(8) as f32;
                let mark = match share.files {
                    Some(_) => shape::FOLDER,
                    None => shape::FILE,
                };
                paint(
                    ui,
                    mark,
                    pos2(left + 9.0, rect.center().y),
                    18.0,
                    colors().sea,
                );
                let area = |from: f32, to: f32| {
                    Rect::from_min_max(pos2(from, rect.top()), pos2(to, rect.bottom()))
                };
                let font = if share.depth < 2 {
                    theme::strong_font(14.0)
                } else {
                    FontId::proportional(14.0)
                };
                cell(
                    ui,
                    area(left + 28.0, middle - 12.0),
                    &share.name,
                    font,
                    colors().ink,
                );
                let track = Rect::from_min_max(
                    pos2(middle, rect.center().y - 5.0),
                    pos2(right - 200.0, rect.center().y + 5.0),
                );
                ui.painter().rect_filled(track, 3, colors().panel);
                let filled = track.with_max_x(track.left() + track.width() * ratio.min(1.0));
                ui.painter().rect_filled(filled, 3, colors().sea);
                let size = format_size_short(share.size);
                let bold = theme::strong_font(14.0);
                cell(
                    ui,
                    area(right - 188.0, right - 104.0),
                    &size,
                    bold,
                    colors().ink,
                );
                let detail = match share.files {
                    Some(count) => files(count as usize),
                    None => format!("{:.0} %", ratio * 100.0),
                };
                let plain = FontId::proportional(13.0);
                cell(
                    ui,
                    area(right - 100.0, right),
                    &detail,
                    plain,
                    colors().grey,
                );
                focus(ui, &response, 6);
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    let _ = if share.files.is_some() {
                        open_folder(&share.path)
                    } else {
                        show_file(&share.path)
                    };
                }
            }
        });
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
        SUN => colors().amber,
        GOOD => colors().sea,
        BAD => colors().alert,
        MUTED => colors().grey,
        RULE => colors().edge,
        _ => colors().ink,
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
        ui.painter().galley(rect.min, left, colors().ink);
        if let Some(right) = right {
            ui.painter()
                .galley(rect.min + vec2(start, 0.0), right, colors().ink);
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

fn transcript(ui: &mut Ui, state: &State) {
    let skipped = state.items.len().saturating_sub(SHOWN_ITEMS);
    if skipped > 0 {
        let text = format!("{skipped} lignes plus anciennes ne sont pas affichées.");
        ui.label(RichText::new(text).color(colors().grey));
    }
    ui.spacing_mut().interact_size.y = 0.0;
    for item in &state.items[skipped..] {
        match item {
            Item::Line(content) => line(ui, content),
            Item::Answer { label, shown } => {
                let part = |text: &str, shade| [(text.to_string(), shade, false)];
                let width = ui.available_width();
                let label = job(&part(label, MUTED), width, false);
                let shown = job(&part(shown, Color::Reset), width, false);
                row(ui, label, Some(shown));
            }
        }
    }
}

fn question(ui: &mut Ui, ask: &Ask, text: &mut String, wish: &mut Option<Wish>) {
    let hovered = ask.place != Place::None && theme::is_dropping(ui);
    Frame::new()
        .fill(colors().panel)
        .stroke(egui::Stroke::new(
            2.0,
            if hovered {
                colors().sea
            } else {
                Color32::TRANSPARENT
            },
        ))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(22, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(strong(&ask.label, 20.0));
            if !ask.hint.is_empty() {
                ui.label(RichText::new(&ask.hint).color(colors().grey));
            }
            ui.add_space(8.0);
            if ask.choices.is_empty() {
                entry(ui, ask, text, wish);
            } else {
                choose(ui, ask, wish);
            }
            if let Some(error) = &ask.error {
                ui.add_space(4.0);
                ui.label(RichText::new(error).color(colors().alert));
            }
        });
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
        theme::typing(ui);
        let field = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(RichText::new(hint).color(colors().grey))
                .background_color(colors().surface)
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

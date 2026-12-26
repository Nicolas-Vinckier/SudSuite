//! Préréglages : des réglages nommés, enregistrés pour chaque outil.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, vec2, CursorIcon, Key, Margin, Response, RichText, Role, Sense, Stroke, StrokeKind,
    TextEdit, Ui, WidgetInfo,
};
use serde_json::{json, Map, Value};

use super::theme::{self, colors, focus, link, strong_font};
use crate::core::files::atomic_write_json;
use crate::core::install::settings_file;

const FILE: &str = "presets.json";
/// Longueur d'un nom, en caractères.
const LONGEST: usize = 40;

pub const LABEL: &str = "Préréglages";
pub const HELP: &str = "Enregistrez les réglages de cette page sous un nom, comme « Web 1920 px \
                        WebP », puis retrouvez-les d'un clic. Vos fichiers n'en font pas partie.";

/// Valeur de chaque réglage, par nom de réglage.
pub type Settings = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    name: String,
    values: Settings,
}

impl Preset {
    #[cfg(test)]
    pub fn new(name: &str, values: Settings) -> Self {
        let name = name.into();
        Preset { name, values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    fn is_named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.to_lowercase()
    }

    fn parse(value: &Value) -> Option<Preset> {
        let values = value.get("values")?.as_object()?.iter();
        Some(Preset {
            name: value.get("name")?.as_str()?.into(),
            values: values
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.into())))
                .collect(),
        })
    }
}

/// Tous les préréglages, par outil.
fn read(path: &Path) -> io::Result<Map<String, Value>> {
    let data = match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        data => data?,
    };
    // Repartir de zéro effacerait tout au prochain enregistrement.
    serde_json::from_slice(&data).map_err(|_| {
        io::Error::other(format!(
            "corrigez ou supprimez ce fichier : {}",
            path.display()
        ))
    })
}

fn list(all: &Map<String, Value>, tool: &str) -> Vec<Preset> {
    let presets = all.get(tool).and_then(Value::as_array);
    presets
        .into_iter()
        .flatten()
        .filter_map(Preset::parse)
        .collect()
}

/// Modifie la liste d'un outil. Elle est relue avant : une autre fenêtre a pu la
/// changer.
fn change(path: &Path, tool: &str, edit: impl FnOnce(&mut Vec<Preset>)) -> io::Result<Vec<Preset>> {
    let mut all = read(path)?;
    let mut presets = list(&all, tool);
    edit(&mut presets);
    let saved = presets
        .iter()
        .map(|preset| json!({"name": preset.name, "values": preset.values}))
        .collect();
    all.insert(tool.into(), Value::Array(saved));
    atomic_write_json(path, &Value::Object(all))?;
    Ok(presets)
}

/// Ajoute un préréglage, ou remplace celui du même nom sans changer sa place.
fn put(presets: &mut Vec<Preset>, new: Preset) {
    match presets.iter_mut().find(|one| one.is_named(&new.name)) {
        Some(old) => *old = new,
        None => presets.push(new),
    }
}

enum Step {
    Idle,
    /// Nom en cours de saisie ; vrai tant que le champ n'a pas reçu le curseur.
    Naming(String, bool),
    Removing(String),
}

/// Préréglages d'un outil, et de quoi en ajouter ou en supprimer.
pub struct Presets {
    file: PathBuf,
    tool: &'static str,
    list: Vec<Preset>,
    step: Step,
    /// Dernier préréglage choisi : le nom proposé pour l'enregistrer de nouveau.
    last: String,
    error: Option<String>,
}

impl Presets {
    pub fn new(tool: &'static str) -> Self {
        Self::open(settings_file(FILE), tool)
    }

    fn open(file: PathBuf, tool: &'static str) -> Self {
        let read = read(&file).map(|all| list(&all, tool));
        let mut presets = Presets {
            file,
            tool,
            list: Vec::new(),
            step: Step::Idle,
            last: String::new(),
            error: None,
        };
        presets.keep(read, "Préréglages illisibles");
        presets
    }

    /// Garde la nouvelle liste ; en cas d'échec, l'ancienne reste affichée.
    fn keep(&mut self, list: io::Result<Vec<Preset>>, failure: &str) {
        self.error = None;
        match list {
            Ok(list) => self.list = list,
            Err(error) => self.error = Some(format!("{failure} : {error}")),
        }
    }

    fn save(&mut self, name: &str, values: Settings) {
        let new = Preset {
            name: name.into(),
            values,
        };
        let done = change(&self.file, self.tool, |presets| put(presets, new));
        self.keep(done, "Préréglage non enregistré");
        self.last = name.into();
    }

    fn remove(&mut self, name: &str) {
        let done = change(&self.file, self.tool, |presets| {
            presets.retain(|preset| !preset.is_named(name));
        });
        self.keep(done, "Préréglage non supprimé");
    }

    /// Affiche les préréglages et renvoie celui à appliquer. `same` reconnaît
    /// celui qui correspond à la page, `values` en donne les réglages.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        same: impl Fn(&Preset) -> bool,
        values: impl FnOnce() -> Settings,
    ) -> Option<Preset> {
        // Deux préréglages peuvent se valoir : le dernier choisi passe avant.
        let last = self.list.iter().find(|one| one.is_named(&self.last));
        let active = last
            .filter(|preset| same(preset))
            .or_else(|| self.list.iter().find(|preset| same(preset)))
            .map(|preset| preset.name.clone());
        let mut chosen = None;
        // Sans préréglage, le champ du nom prend la place de cette ligne.
        if !self.list.is_empty() || matches!(self.step, Step::Idle) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                for preset in &self.list {
                    let on = active.as_ref() == Some(&preset.name);
                    if chip(ui, &preset.name, on).clicked() {
                        chosen = Some(preset.clone());
                    }
                }
                if !matches!(self.step, Step::Idle) {
                    return;
                }
                if let Some(name) = active {
                    let label = format!("Supprimer le préréglage {name}");
                    if link(ui, "Supprimer", &label).clicked() {
                        self.step = Step::Removing(name);
                    }
                } else if link(
                    ui,
                    "+ Enregistrer ces réglages",
                    "Enregistrer ces réglages comme préréglage",
                )
                .clicked()
                {
                    let known = self.list.iter().any(|one| one.is_named(&self.last));
                    let name = if known {
                        self.last.clone()
                    } else {
                        String::new()
                    };
                    self.step = Step::Naming(name, true);
                }
            });
        }
        self.ask(ui, values);
        if let Some(error) = &self.error {
            ui.add(egui::Label::new(RichText::new(error).color(colors().alert)).wrap());
        }
        if let Some(preset) = &chosen {
            self.last.clone_from(&preset.name);
            self.step = Step::Idle;
        }
        chosen
    }

    /// Demande le nom du préréglage, ou confirme sa suppression.
    fn ask(&mut self, ui: &mut Ui, values: impl FnOnce() -> Settings) {
        let (mut accepted, mut declined) = (false, false);
        match &mut self.step {
            Step::Idle => return,
            Step::Naming(name, fresh) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let field = ui
                        .scope(|ui| {
                            theme::typing(ui);
                            let width = ui.available_width().min(270.0) - 24.0;
                            let hint = RichText::new("Web 1920 px WebP").color(colors().grey);
                            ui.add(
                                TextEdit::singleline(name)
                                    .background_color(colors().surface)
                                    .margin(Margin::symmetric(12, 9))
                                    .hint_text(hint)
                                    .char_limit(LONGEST)
                                    .desired_width(width),
                            )
                        })
                        .inner;
                    field.widget_info(|| {
                        WidgetInfo::labeled(Role::TextInput, true, "Nom du préréglage")
                    });
                    if std::mem::take(fresh) {
                        field.request_focus();
                    }
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let known = self.list.iter().any(|one| one.is_named(name.trim()));
                    let text = if known { "Remplacer" } else { "Enregistrer" };
                    let ready = !name.trim().is_empty();
                    let clicked = ui.add_enabled_ui(ready, |ui| {
                        link(ui, text, &format!("{text} le préréglage")).clicked()
                    });
                    accepted = ready && (entered || clicked.inner);
                    declined = link(ui, "Annuler", "Annuler").clicked();
                });
            }
            Step::Removing(name) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.label(format!("Supprimer «\u{a0}{name}\u{a0}» ?"));
                    accepted = link(ui, "Oui, supprimer", "Oui, supprimer").clicked();
                    declined = link(ui, "Annuler", "Annuler").clicked();
                });
            }
        }
        declined |= ui.input(|input| input.key_pressed(Key::Escape));
        if !accepted && !declined {
            return;
        }
        let step = std::mem::replace(&mut self.step, Step::Idle);
        match step {
            _ if !accepted => {}
            Step::Naming(name, _) => self.save(name.trim(), values()),
            Step::Removing(name) => self.remove(&name),
            Step::Idle => {}
        }
    }
}

/// Préréglage cliquable, coché s'il correspond à la page.
fn chip(ui: &mut Ui, name: &str, on: bool) -> Response {
    let color = if on { colors().on } else { colors().sea };
    let mut job = LayoutJob::simple_singleline(name.into(), strong_font(14.0), color);
    job.wrap = TextWrapping::truncate_at_width(ui.max_rect().width() - 28.0);
    let galley = ui.painter().layout_job(job);
    let size = vec2(galley.size().x + 28.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let (fill, edge) = match (on, response.hovered()) {
        (true, _) => (colors().sea, colors().sea),
        (_, true) => (colors().panel, colors().sea),
        _ => (colors().surface, colors().edge),
    };
    let edge = Stroke::new(1.0, edge);
    ui.painter().rect(rect, 17, fill, edge, StrokeKind::Inside);
    let corner = rect.center() - galley.size() / 2.0;
    let cut = galley.elided;
    ui.painter().galley(corner, galley, color);
    focus(ui, &response, 17);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if cut {
        return response.on_hover_text(name);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, width: &str) -> Preset {
        Preset {
            name: name.into(),
            values: [("largeur".to_string(), width.to_string())].into(),
        }
    }

    #[test]
    fn meme_nom_remplace_sur_place() {
        let mut presets = vec![preset("Web", "1920"), preset("Été", "800")];
        put(&mut presets, preset("web", "1280"));
        put(&mut presets, preset("ÉTÉ", "640"));
        put(&mut presets, preset("Mail", "1024"));
        let shown = presets.iter().map(|one| (&*one.name, one.get("largeur")));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                ("web", Some("1280")),
                ("ÉTÉ", Some("640")),
                ("Mail", Some("1024"))
            ]
        );
    }

    #[test]
    fn enregistrement_au_clavier_puis_suppression() {
        let folder = std::env::temp_dir().join(format!("sudsuite_presets_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(FILE);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let values = preset("", "1920").values;
        let run = |presets: &mut Presets, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut chosen = None;
            let output = ctx.run_ui(input, |ui| {
                chosen = presets.show(ui, |one| one.values == values, || values.clone());
            });
            output.drop_without_applying_deltas();
            chosen
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        let mut presets = Presets::open(file.clone(), "master");
        presets.step = Step::Naming(String::new(), true);
        run(&mut presets, Vec::new());
        // Un nom vide ne s'enregistre pas ; Échap abandonne.
        run(&mut presets, vec![key(Key::Enter)]);
        run(&mut presets, vec![key(Key::Escape)]);
        assert!(presets.list.is_empty() && !file.exists());
        presets.step = Step::Naming(String::new(), true);
        run(&mut presets, Vec::new());
        run(&mut presets, vec![egui::Event::Text(" Été 1920 ".into())]);
        run(&mut presets, vec![key(Key::Enter)]);
        assert_eq!(presets.list, [self::preset("Été 1920", "1920")]);

        // Chaque outil garde sa liste, relue à l'ouverture suivante.
        Presets::open(file.clone(), "resize").save("Autre", values.clone());
        let mut again = Presets::open(file.clone(), "master");
        assert_eq!(again.list, presets.list);
        again.remove("été 1920");
        assert!(Presets::open(file.clone(), "master").list.is_empty());
        assert_eq!(Presets::open(file.clone(), "resize").list.len(), 1);

        // Un fichier abîmé est signalé, jamais écrasé.
        fs::write(&file, "{").unwrap();
        let mut broken = Presets::open(file.clone(), "master");
        assert!(broken.error.is_some());
        broken.save("Web", values.clone());
        assert!(broken.error.is_some() && broken.list.is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn entrees_abimees_ignorees() {
        let all = json!({
            "master": [
                {"name": "Bon", "values": {"largeur": "1920", "hauteur": 3}},
                {"name": 4, "values": {}},
                {"name": "Sans valeurs"},
                "texte"
            ],
            "resize": "texte"
        });
        let all = all.as_object().unwrap();
        assert_eq!(list(all, "master"), [preset("Bon", "1920")]);
        assert!(list(all, "resize").is_empty());
        assert!(list(all, "absent").is_empty());
    }
}

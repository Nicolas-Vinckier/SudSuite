//! Page commune aux outils : fichiers, réglages expliqués, puis travail.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::thread;

use eframe::egui::{
    self, vec2, Align, Color32, Context, Frame, Label, Layout, Margin, Rect, RichText, Role,
    ScrollArea, Sense, Slider, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, UiBuilder,
    WidgetInfo,
};

use super::parts::{files, foot, grouped, help, icon, quoted, segments, shape, switch};
use super::presets::{self, Preset, Presets, Settings};
use super::theme::{self, button, colors, link, name, strong};
use super::tool::{Job, Words};
use super::transfer::{heading, pick};
use super::Screen;
use crate::core::files::collect_files;
use crate::core::format::format_size_short;
use crate::core::output;
use crate::core::stage::Answers;
use crate::media::image::extension;
use crate::media::qr;

/// Colonne des noms de réglages.
const LABELS: f32 = 210.0;

/// Réponses données dans la page, par réglage.
#[derive(Default)]
pub struct Values(BTreeMap<&'static str, String>);

impl Values {
    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", |value| value.trim())
    }

    pub fn is(&self, key: &str, value: &str) -> bool {
        self.get(key) == value
    }

    pub fn on(&self, key: &str) -> bool {
        self.is(key, "o")
    }

    pub fn set(&mut self, key: &'static str, value: impl Into<String>) {
        self.0.insert(key, value.into());
    }
}

/// Ce que l'utilisateur a choisi.
pub struct Choice<'a> {
    pub values: &'a Values,
    pub sources: &'a [PathBuf],
    /// Fichiers trouvés dans les sources, s'ils sont comptés.
    pub count: usize,
}

impl Choice<'_> {
    pub fn first(&self) -> &Path {
        self.sources.first().map_or(Path::new(""), PathBuf::as_path)
    }
}

/// Options d'un choix : valeur, nom et tracé.
pub type Options = &'static [(&'static str, &'static str, Option<&'static str>)];

#[derive(Clone, Copy)]
pub enum Input {
    Choice(Options),
    Switch,
    /// Unité affichée après la saisie.
    Number(&'static str),
    /// De 1 à 100.
    Quality,
    /// Exemple affiché tant que rien n'est saisi.
    Text(&'static str),
    Long(&'static str),
    Color,
    /// Dossier, avec ce qui se passe sans choix.
    Folder(&'static str),
    Picture(&'static str),
}

pub struct Field {
    pub key: &'static str,
    /// Vide : le choix est placé tout en haut, avant les fichiers.
    pub label: &'static str,
    pub help: &'static str,
    pub input: Input,
    pub default: &'static str,
    pub shown: fn(&Choice) -> bool,
    /// Propre à chaque usage, ou secret : jamais mis dans un préréglage.
    pub personal: bool,
}

impl Field {
    pub const fn new(
        key: &'static str,
        label: &'static str,
        help: &'static str,
        input: Input,
        default: &'static str,
    ) -> Self {
        Field {
            key,
            label,
            help,
            input,
            default,
            shown: |_| true,
            personal: false,
        }
    }

    pub const fn when(mut self, shown: fn(&Choice) -> bool) -> Self {
        self.shown = shown;
        self
    }

    pub const fn personal(mut self) -> Self {
        self.personal = true;
        self
    }

    fn accepts(&self, value: &str) -> bool {
        match self.input {
            Input::Choice(options) => options.iter().any(|(key, ..)| *key == value),
            Input::Switch => ["o", "n"].contains(&value),
            Input::Quality => value.parse().is_ok_and(|one| (1..=100).contains(&one)),
            Input::Color => value.strip_prefix('#').is_some_and(|digits| {
                digits.len() == 6 && digits.chars().all(|one| one.is_ascii_hexdigit())
            }),
            _ => true,
        }
    }

    /// Valeur d'un préréglage ; celle de départ si elle manque ou n'existe plus.
    fn recall<'a>(&self, preset: &'a Preset) -> &'a str {
        let value = preset.get(self.key).filter(|value| self.accepts(value));
        value.unwrap_or(self.default)
    }
}

/// Fichiers ou dossiers attendus.
#[derive(Clone, Copy)]
pub struct Want {
    pub title: &'static str,
    pub detail: &'static str,
    /// Extensions acceptées ; vide, un fichier quelconque.
    pub kinds: &'static [&'static str],
    pub file: bool,
    pub folder: bool,
    pub many: bool,
    /// Compter les fichiers de ces extensions : `Some(vrai)` avec les sous-dossiers.
    pub count: Option<bool>,
}

pub type Run = Box<dyn Fn() -> io::Result<u8> + Send + Sync>;

/// Description d'un outil.
pub struct Sheet {
    pub key: &'static str,
    pub detail: &'static str,
    pub words: Words,
    pub fields: &'static [Field],
    pub want: fn(&Values) -> Option<Want>,
    pub action: fn(&Values) -> &'static str,
    /// Ce qui va se passer, ou ce qui manque.
    pub plan: fn(&Choice) -> Result<String, String>,
    pub launch: fn(&Choice) -> (Answers, Run),
    /// Logiciel manquant, par exemple.
    pub warning: fn() -> Option<&'static str>,
    pub prepare: fn(&mut Values, &mut Vec<PathBuf>),
}

impl Sheet {
    /// Réglages qu'un préréglage retient.
    fn kept(&self) -> impl Iterator<Item = &'static Field> {
        self.fields.iter().filter(|field| !field.personal)
    }

    /// Un seul réglage se choisit déjà d'un clic.
    pub fn has_presets(&self) -> bool {
        self.kept().count() > 1
    }

    pub fn settings(&self, values: &Values) -> Settings {
        let pair = |field: &Field| (field.key.into(), values.get(field.key).into());
        self.kept().map(pair).collect()
    }

    /// Vrai si le préréglage donne la page actuelle. Un réglage masqué ne compte
    /// pas : il ne change rien.
    pub fn matches(&self, choice: &Choice, preset: &Preset) -> bool {
        self.kept()
            .filter(|field| (field.shown)(choice))
            .all(|field| choice.values.is(field.key, field.recall(preset)))
    }

    pub fn apply(&self, preset: &Preset, values: &mut Values) {
        for field in self.kept() {
            values.set(field.key, field.recall(preset));
        }
    }
}

struct Found {
    count: usize,
    size: u64,
}

pub struct Form {
    place: &'static str,
    name: &'static str,
    sheet: &'static Sheet,
    values: Values,
    sources: Vec<PathBuf>,
    found: Option<Found>,
    search: Option<Receiver<Found>>,
    /// Dépôt refusé.
    notice: Option<String>,
    warning: Option<&'static str>,
    summary: Result<String, String>,
    /// Aperçu du QR code, ou ce qui l'empêche.
    preview: Option<Result<TextureHandle, String>>,
    presets: Option<Presets>,
    job: Option<Job>,
}

impl Form {
    pub fn new(
        ctx: &Context,
        place: &'static str,
        name: &'static str,
        sheet: &'static Sheet,
        waiting: Vec<PathBuf>,
    ) -> Self {
        let mut values = Values::default();
        for field in sheet.fields {
            values.set(field.key, field.default);
        }
        let mut sources = Vec::new();
        (sheet.prepare)(&mut values, &mut sources);
        let mut form = Form {
            place,
            name,
            sheet,
            values,
            sources: Vec::new(),
            found: None,
            search: None,
            notice: None,
            warning: (sheet.warning)(),
            summary: Err(String::new()),
            preview: None,
            presets: sheet.has_presets().then(|| Presets::new(sheet.key)),
            job: None,
        };
        let given = !waiting.is_empty();
        form.receive(ctx, if given { waiting } else { sources });
        if !given {
            form.notice = None;
        }
        form
    }

    fn want(&self) -> Option<Want> {
        (self.sheet.want)(&self.values)
    }

    /// Choisit l'action prévue pour ces fichiers : décompresser une archive, par
    /// exemple.
    fn adapt(&mut self, paths: &[PathBuf]) {
        let fit = |want: Option<Want>| {
            want.is_some_and(|want| paths.iter().any(|path| fits(&want, path)))
        };
        let Some(field) = self.sheet.fields.first() else {
            return;
        };
        let (true, Input::Choice(options)) = (field.label.is_empty(), &field.input) else {
            return;
        };
        if fit(self.want()) {
            return;
        }
        let before = self.values.get(field.key).to_string();
        for (key, ..) in *options {
            self.values.set(field.key, *key);
            if fit(self.want()) {
                self.sources.clear();
                return;
            }
        }
        self.values.set(field.key, before);
    }

    /// Ajoute ce qui convient ; le reste est refusé avec une explication.
    fn receive(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        self.notice = None;
        self.adapt(&paths);
        if let Some(want) = self.want() {
            let all = paths.len();
            let fit: Vec<PathBuf> = paths.into_iter().filter(|path| fits(&want, path)).collect();
            if fit.len() < all {
                self.notice = Some(refusal(&want));
            }
            if !fit.is_empty() {
                if !want.many {
                    self.sources.clear();
                }
                for path in fit {
                    if !self.sources.contains(&path) {
                        self.sources.push(path);
                    }
                }
                if !want.many {
                    self.sources.truncate(1);
                }
            }
        }
        self.recount(ctx);
    }

    /// Compte en arrière-plan : un dossier peut contenir beaucoup de fichiers.
    fn recount(&mut self, ctx: &Context) {
        (self.found, self.search) = (None, None);
        let want = self.want();
        if let (Some(want), false) = (want, self.sources.is_empty()) {
            if let Some(deep) = want.count {
                let (sender, receiver) = channel();
                let (sources, ctx) = (self.sources.clone(), ctx.clone());
                thread::spawn(move || {
                    let _ = sender.send(search(&sources, want.kinds, deep));
                    ctx.request_repaint();
                });
                self.search = Some(receiver);
            }
        }
        self.changed(ctx);
    }

    fn choice(&self) -> Choice<'_> {
        Choice {
            values: &self.values,
            sources: &self.sources,
            count: self.found.as_ref().map_or(0, |found| found.count),
        }
    }

    /// Le résumé peut lire le disque : il n'est refait qu'après un changement.
    fn changed(&mut self, ctx: &Context) {
        self.summary = self.summarize();
        if self.sheet.key == "qr" {
            self.preview = match super::sheets::qr_arguments(&self.choice(), true) {
                Err(_) => None,
                Ok(arguments) => Some(qr::preview(&arguments).map(|image| {
                    let image = image.to_rgba8();
                    let size = [image.width() as usize, image.height() as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                    ctx.load_texture("qr", image, TextureOptions::LINEAR)
                })),
            };
        }
    }

    fn summarize(&self) -> Result<String, String> {
        if let Some(want) = self.want() {
            if self.sources.is_empty() {
                return Err(format!("{}.", want.title));
            }
            if self.search.is_some() {
                return Err("Recherche des fichiers...".into());
            }
            if self.found.as_ref().is_some_and(|found| found.count == 0) {
                return Err("Aucun fichier utilisable à cet endroit.".into());
            }
        }
        (self.sheet.plan)(&self.choice())
    }

    fn launch(&mut self) {
        let (answers, run) = (self.sheet.launch)(&self.choice());
        self.job = Some(Job::start(self.sheet.words, answers, run));
    }

    fn edit(&mut self, ui: &mut Ui) {
        let action = (self.sheet.action)(&self.values);
        let mut summary = self.summary.clone();
        if let Some(Err(error)) = &self.preview {
            summary = Err(error.clone());
        }
        if foot(ui, summary, action) {
            self.launch();
            return;
        }
        let ctx = ui.ctx().clone();
        let mut area = ui.available_rect_before_wrap();
        if self.sheet.key == "qr" {
            let mut side = area;
            side.min.x = side.max.x - 236.0;
            area.max.x = side.min.x - 24.0;
            self.show_preview(&mut ui.new_child(UiBuilder::new().max_rect(side)));
        }
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(area));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let (mut changed, mut refill) = (false, false);
            for field in self.sheet.fields.iter().filter(|one| one.label.is_empty()) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    refill |= control(ui, field, &mut self.values);
                    help(ui, field.help);
                });
                ui.add_space(8.0);
            }
            if refill {
                self.refit(&ctx);
            }
            if let Some(want) = self.want() {
                self.show_sources(ui, &want);
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(colors().alert, notice);
            }
            if let Some(warning) = self.warning {
                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    icon(ui, shape::WARNING, 22.0, colors().amber);
                    ui.add(Label::new(RichText::new(warning).color(colors().amber)).wrap());
                });
            }
            ui.add_space(12.0);
            self.show_presets(ui);
            for field in self.sheet.fields.iter().filter(|one| !one.label.is_empty()) {
                if !(field.shown)(&self.choice()) {
                    continue;
                }
                changed |= row(ui, field, &mut self.values);
            }
            if changed {
                self.changed(&ctx);
            }
        });
    }

    /// Retire ce qui ne convient plus à la nouvelle action.
    fn refit(&mut self, ctx: &Context) {
        if let Some(want) = self.want() {
            self.sources.retain(|path| fits(&want, path));
        }
        self.notice = None;
        self.recount(ctx);
    }

    fn show_presets(&mut self, ui: &mut Ui) {
        let Some(mut presets) = self.presets.take() else {
            return;
        };
        let gap = 10.0;
        let chosen = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let layout = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(vec2(LABELS - gap, 40.0), layout, |ui| {
                ui.set_min_size(vec2(LABELS - gap, 40.0));
                ui.label(strong(presets::LABEL, 15.0));
                help(ui, presets::HELP);
            });
            ui.vertical(|ui| {
                let choice = self.choice();
                presets.show(
                    ui,
                    |preset| self.sheet.matches(&choice, preset),
                    || self.sheet.settings(&self.values),
                )
            })
            .inner
        });
        self.presets = Some(presets);
        ui.add_space(8.0);
        let Some(preset) = chosen.inner else {
            return;
        };
        let action = |form: &Self| {
            let field = form.sheet.fields.iter().find(|one| one.label.is_empty());
            field.map(|field| form.values.get(field.key).to_string())
        };
        let before = action(self);
        self.sheet.apply(&preset, &mut self.values);
        if action(self) == before {
            self.changed(ui.ctx());
        } else {
            self.refit(ui.ctx());
        }
    }

    fn show_preview(&self, ui: &mut Ui) {
        Frame::new()
            .fill(colors().panel)
            .corner_radius(14)
            .inner_margin(16)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(strong("Aperçu", 15.0));
                let (rect, _) = ui.allocate_exact_size(vec2(204.0, 204.0), Sense::hover());
                match &self.preview {
                    Some(Ok(texture)) => {
                        let image = egui::Image::new((texture.id(), rect.size()));
                        image.paint_at(ui, rect);
                    }
                    _ => {
                        ui.painter().rect_filled(rect, 8, colors().surface);
                        super::parts::paint(ui, shape::QR, rect.center(), 72.0, colors().edge);
                    }
                }
                let hint = "Testez-le avec votre téléphone avant de l'imprimer.";
                ui.label(RichText::new(hint).size(13.0).color(colors().grey));
            });
    }

    fn show_sources(&mut self, ui: &mut Ui, want: &Want) {
        let hovered = theme::is_dropping(ui);
        let mut picked = Vec::new();
        let mut clear = false;
        if self.sources.is_empty() {
            picked = drop_zone(ui, want, hovered);
        } else {
            let edge = if hovered {
                colors().sea
            } else {
                colors().faint
            };
            Frame::new()
                .stroke(Stroke::new(if hovered { 2.0 } else { 1.0 }, edge))
                .corner_radius(12)
                .inner_margin(Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let size = vec2(ui.available_width(), 46.0);
                    let layout = Layout::right_to_left(Align::Center);
                    ui.allocate_ui_with_layout(size, layout, |ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        clear = link(ui, "Changer", "Changer").clicked();
                        if want.many {
                            if want.folder && link(ui, "+ Dossier", "Ajouter un dossier").clicked()
                            {
                                picked = pick_folders(true);
                            }
                            if want.file && link(ui, "+ Fichiers", "Ajouter des fichiers").clicked()
                            {
                                picked = pick_files(want);
                            }
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let folder = self.sources[0].is_dir();
                            let mark = if folder { shape::FOLDER } else { shape::FILE };
                            icon(ui, mark, 34.0, colors().sea);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                let (title, detail) = self.describe();
                                ui.add(Label::new(strong(title, 16.0)).truncate());
                                let detail = RichText::new(detail).size(13.0).color(colors().grey);
                                ui.add(Label::new(detail).truncate());
                            });
                        });
                    });
                });
        }
        let ctx = ui.ctx().clone();
        if clear {
            self.sources.clear();
            self.notice = None;
            self.recount(&ctx);
        }
        if !picked.is_empty() {
            self.receive(&ctx, picked);
        }
    }

    /// Titre et détail des éléments choisis.
    fn describe(&self) -> (String, String) {
        let title = match &self.sources[..] {
            [] => String::new(),
            [path] => name(path),
            paths => format!("{} éléments", grouped(paths.len())),
        };
        let place = match &self.sources[..] {
            [path] => path.display().to_string(),
            paths => paths
                .iter()
                .map(|path| name(path))
                .collect::<Vec<_>>()
                .join(", "),
        };
        let detail = match &self.found {
            Some(found)
                if self.sources.len() > 1 || self.sources.iter().any(|one| one.is_dir()) =>
            {
                format!(
                    "{}, {} · {place}",
                    files(found.count),
                    format_size_short(found.size)
                )
            }
            Some(found) => format!("{} · {place}", format_size_short(found.size)),
            None => place,
        };
        (title, detail)
    }
}

impl Screen for Form {
    fn is_running(&self) -> bool {
        self.job.as_ref().is_some_and(Job::is_running)
    }

    fn update(&mut self, ctx: &Context) {
        if let Some(found) = self.search.as_ref().and_then(|found| found.try_recv().ok()) {
            self.found = Some(found);
            self.search = None;
            self.changed(ctx);
        }
        let dropped = theme::dropped(ctx);
        if !dropped.is_empty() && self.job.is_none() {
            self.receive(ctx, dropped);
        }
    }

    fn show(&mut self, ui: &mut Ui) -> bool {
        let running = self.is_running();
        let detail = match (&self.job, &self.sources[..]) {
            (None, _) | (_, []) => self.sheet.detail.to_string(),
            (_, [path]) => format!("{}.", quoted(path)),
            (_, paths) => format!("{} éléments choisis.", paths.len()),
        };
        let leave = heading(ui, self.place, self.name, &detail, running);
        match &mut self.job {
            None => self.edit(ui),
            Some(job) => {
                if job.show(ui) {
                    self.job = None;
                    // Ce qui manquait a pu être installé entre-temps.
                    self.warning = (self.sheet.warning)();
                    // Les fichiers ont pu bouger pendant le travail.
                    self.sources.retain(|path| path.exists());
                    let ctx = ui.ctx().clone();
                    self.recount(&ctx);
                }
            }
        }
        leave
    }
}

fn accepts(kinds: &[&str], path: &Path) -> bool {
    kinds.is_empty() || kinds.contains(&&*extension(path))
}

fn fits(want: &Want, path: &Path) -> bool {
    if path.is_dir() {
        return want.folder;
    }
    want.file && path.is_file() && accepts(want.kinds, path)
}

fn refusal(want: &Want) -> String {
    match (want.file, want.kinds) {
        (false, _) => "Déposez un dossier, pas un fichier.".into(),
        (_, []) => "Cet élément ne convient pas à cet outil.".into(),
        (_, kinds) => format!("Fichiers acceptés : {}.", kinds.join(", ").to_uppercase()),
    }
}

fn search(sources: &[PathBuf], kinds: &[&str], deep: bool) -> Found {
    let mut paths = if deep {
        collect_files(sources)
    } else {
        let folders = sources.iter().filter_map(|folder| folder.read_dir().ok());
        folders
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.is_file())
            .collect()
    };
    paths.retain(|path| accepts(kinds, path));
    let size = |path: &PathBuf| path.metadata().map_or(0, |metadata| metadata.len());
    Found {
        count: paths.len(),
        size: paths.iter().map(size).sum(),
    }
}

fn pick_folders(many: bool) -> Vec<PathBuf> {
    let picker = rfd::FileDialog::new();
    if many {
        return picker.pick_folders().unwrap_or_default();
    }
    picker.pick_folder().into_iter().collect()
}

fn pick_files(want: &Want) -> Vec<PathBuf> {
    let mut picker = rfd::FileDialog::new();
    if !want.kinds.is_empty() {
        picker = picker.add_filter("Fichiers acceptés", want.kinds);
    }
    if want.many {
        return picker.pick_files().unwrap_or_default();
    }
    picker.pick_file().into_iter().collect()
}

fn drop_zone(ui: &mut Ui, want: &Want, hovered: bool) -> Vec<PathBuf> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 158.0), Sense::hover());
    let fill = if hovered {
        colors().panel
    } else {
        colors().drop
    };
    ui.painter().rect_filled(rect, 12, fill);
    dashed(ui, rect, if hovered { colors().sea } else { colors().edge });
    let layout = Layout::top_down(Align::Center);
    let builder = UiBuilder::new().max_rect(rect.shrink(18.0)).layout(layout);
    let ui = &mut ui.new_child(builder);
    ui.spacing_mut().item_spacing.y = 3.0;
    let title = if hovered {
        "Relâchez pour ajouter"
    } else {
        want.title
    };
    ui.label(strong(title, 19.0));
    ui.label(RichText::new(want.detail).color(colors().grey));
    ui.add_space(12.0);
    let (width, gap) = (184.0, 12.0);
    let count = f32::from(u8::from(want.file) + u8::from(want.folder));
    let mut picked = Vec::new();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let used = count * width + (count - 1.0) * gap;
        ui.add_space((ui.available_width() - used) / 2.0 - gap);
        let size = vec2(width, 44.0);
        if want.folder && button(ui, "Choisir un dossier", true, size).clicked() {
            picked = pick_folders(want.many);
        }
        let text = if want.many {
            "Choisir des fichiers"
        } else {
            "Choisir un fichier"
        };
        if want.file && button(ui, text, !want.folder, size).clicked() {
            picked = pick_files(want);
        }
    });
    picked
}

pub fn dashed(ui: &Ui, rect: Rect, color: Color32) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    let line = Stroke::new(1.5, color);
    ui.painter()
        .extend(egui::Shape::dashed_line(&corners, line, 8.0, 6.0));
}

/// Réglage : son nom, son aide et de quoi le changer.
fn row(ui: &mut Ui, field: &Field, values: &mut Values) -> bool {
    let mut changed = false;
    let layout = if matches!(field.input, Input::Long(_)) {
        Layout::left_to_right(Align::Min)
    } else {
        Layout::left_to_right(Align::Center)
    };
    let height = if matches!(field.input, Input::Long(_)) {
        92.0
    } else {
        46.0
    };
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), layout, |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = 10.0;
        let left = ui.cursor().left();
        ui.label(strong(field.label, 15.0));
        help(ui, field.help);
        let used = ui.cursor().left() - left;
        ui.add_space((LABELS - used).max(0.0));
        changed = control(ui, field, values);
    });
    ui.add_space(4.0);
    changed
}

fn control(ui: &mut Ui, field: &Field, values: &mut Values) -> bool {
    theme::typing(ui);
    let value = values.0.entry(field.key).or_default();
    let before = value.clone();
    let named = |response: egui::Response| {
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, field.label));
    };
    let edit = |text| {
        TextEdit::singleline(text)
            .background_color(colors().surface)
            .margin(Margin::symmetric(12, 9))
    };
    match field.input {
        Input::Choice(options) => {
            let known = options.iter().find(|(key, ..)| key == value);
            let mut current = known.map_or("", |(key, ..)| *key);
            if segments(ui, &mut current, options) {
                *value = current.into();
            }
        }
        Input::Switch => {
            let mut on = value == "o";
            let text = if on { "Oui" } else { "Non" };
            switch(ui, &mut on, text);
            *value = if on { "o" } else { "n" }.into();
        }
        Input::Number(unit) => {
            named(ui.add(edit(value).desired_width(90.0)));
            ui.label(RichText::new(unit).color(colors().grey));
        }
        Input::Quality => {
            let mut number: u8 = value.parse().unwrap_or(80);
            ui.spacing_mut().slider_width = 220.0;
            let slider = ui.add(Slider::new(&mut number, 1..=100).show_value(false));
            slider.widget_info(|| WidgetInfo::labeled(Role::Slider, true, field.label));
            ui.label(strong(format!("{number} sur 100"), 15.0));
            let (risk, detail) = crate::media::transform::quality_risk(number);
            let text = format!("Risque {}", risk.to_lowercase());
            ui.label(RichText::new(text).color(colors().grey))
                .on_hover_text(detail);
            *value = number.to_string();
        }
        Input::Text(hint) => {
            let hint = RichText::new(hint).color(colors().grey);
            let width = ui.available_width().min(360.0) - 24.0;
            named(ui.add(edit(value).hint_text(hint).desired_width(width)));
        }
        Input::Long(hint) => {
            let hint = RichText::new(hint).color(colors().grey);
            let width = ui.available_width() - 28.0;
            named(
                ui.add(
                    TextEdit::multiline(value)
                        .background_color(colors().surface)
                        .margin(Margin::symmetric(12, 9))
                        .hint_text(hint)
                        .desired_rows(3)
                        .desired_width(width),
                ),
            );
        }
        Input::Color => {
            let mut color = [0; 3];
            for (index, part) in color.iter_mut().enumerate() {
                let start = 1 + 2 * index;
                let digits = value.get(start..start + 2).unwrap_or_default();
                *part = u8::from_str_radix(digits, 16).unwrap_or(0);
            }
            ui.spacing_mut().interact_size.x = 64.0;
            ui.spacing_mut().interact_size.y = 32.0;
            let response = ui.color_edit_button_srgb(&mut color);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, field.label));
            let [red, green, blue] = color;
            *value = format!("#{red:02x}{green:02x}{blue:02x}");
            ui.label(RichText::new(value.as_str()).color(colors().grey));
        }
        Input::Folder(empty) | Input::Picture(empty) => {
            let folder = matches!(field.input, Input::Folder(_));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let text = if value.is_empty() {
                    "Choisir"
                } else {
                    "Changer"
                };
                let label = format!("{text} : {}", field.label);
                if link(ui, text, &label).clicked() {
                    let picked = if folder {
                        pick(Some(&PathBuf::from(&*value)).filter(|path| path.is_dir()))
                    } else {
                        rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "svg"])
                            .pick_file()
                    };
                    if let Some(path) = picked {
                        *value = path.display().to_string();
                    }
                }
                if !value.is_empty() && link(ui, "Annuler", "Annuler ce choix").clicked() {
                    value.clear();
                }
                let shown = if value.is_empty() {
                    RichText::new(place(empty)).color(colors().grey)
                } else {
                    strong(value.as_str(), 14.0)
                };
                ui.add(Label::new(shown).truncate());
            });
        }
    }
    *value != before
}

/// `*` désigne le dossier de résultats habituel.
fn place(text: &str) -> String {
    match (text, output::chosen()) {
        ("*", Some(folder)) => format!("Votre dossier {}", quoted(&folder)),
        ("*", None) => "À côté des originaux".into(),
        _ => text.into(),
    }
}

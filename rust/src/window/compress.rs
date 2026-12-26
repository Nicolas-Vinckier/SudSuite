//! Écran « Alléger des images » : choix, réglages avec aperçu, avancement, bilan.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, CursorIcon, Frame, Layout,
    Margin, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder,
};
use image::RgbaImage;

use super::parts::help;
use super::presets::{self, Preset, Presets, Settings as Values};
use super::theme::{self, back, bar, button, choices, colors, name, strong, title};
use crate::core::format::{format_duration, format_size_short};
use crate::core::interrupt;
use crate::core::output;
use crate::core::process::open_folder;
use crate::media::transform::compress::engine::{
    find_images, gain, start, total_size, Event, Request, Settings, Summary, Trials,
};
use crate::media::transform::quality_risk;

const NAME: &str = "Alléger des images";
/// Sous-dossier des résultats, s'ils sont réunis.
const TASK: &str = "Images allégées";
const COLUMN: f32 = 270.0;
/// Place gardée sous les réglages pour le bouton et son explication.
const FOOT: f32 = 130.0;

/// Images trouvées dans ce que l'utilisateur a choisi.
struct Selection {
    source: PathBuf,
    files: Vec<PathBuf>,
    size: u64,
}

impl Selection {
    fn folder(&self) -> &Path {
        if self.source.is_dir() {
            return &self.source;
        }
        self.source.parent().unwrap_or(&self.source)
    }
}

struct Batch {
    events: Receiver<Event>,
    total: usize,
    done: usize,
    last: String,
    started: Instant,
}

enum View {
    Welcome,
    Searching(Receiver<Selection>),
    Settings,
    Running(Batch),
    Report(Summary),
}

/// Textures avant et après, entières puis en taille réelle.
struct Pictures {
    path: PathBuf,
    whole: [TextureHandle; 2],
    detail: [TextureHandle; 2],
}

pub struct Compress {
    view: View,
    message: Option<String>,
    selection: Option<Selection>,
    /// Dossier commun des derniers résultats ; sinon, à côté des originaux.
    output: Option<PathBuf>,
    index: usize,
    /// Les résultats sont réunis dans un dossier choisi.
    together: bool,
    lossy: bool,
    quality: u8,
    webp: bool,
    presets: Presets,
    trials: Trials,
    pictures: Option<Pictures>,
    detail: bool,
    /// Position de la séparation entre avant et après, de 0 à 1.
    split: f32,
}

impl Compress {
    pub fn new(ctx: &Context, paths: Vec<PathBuf>) -> Self {
        let wake = ctx.clone();
        let mut tool = Compress {
            view: View::Welcome,
            message: None,
            selection: None,
            output: None,
            index: 0,
            together: output::chosen().is_some(),
            lossy: true,
            quality: 80,
            webp: true,
            presets: Presets::new("compressor"),
            trials: Trials::new(true, move || wake.request_repaint()),
            pictures: None,
            detail: false,
            split: 0.5,
        };
        tool.open(ctx, paths);
        tool
    }

    pub fn is_running(&self) -> bool {
        matches!(self.view, View::Running(_))
    }

    fn settings(&self) -> Settings {
        settings(self.lossy, self.quality, self.webp)
    }

    fn values(&self) -> Values {
        let flag = |on| if on { "o" } else { "n" };
        [
            ("perte", flag(self.lossy).to_string()),
            ("qualité", self.quality.to_string()),
            ("webp", flag(self.webp).to_string()),
        ]
        .map(|(key, value)| (key.to_string(), value))
        .into()
    }

    fn apply(&mut self, preset: &Preset) {
        (self.lossy, self.quality, self.webp) = recall(preset);
    }

    /// Cherche les images en arrière-plan : un dossier peut en contenir beaucoup.
    fn open(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        let Some(source) = paths.first().cloned() else {
            return;
        };
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let files = find_images(&paths);
            let size = total_size(&files);
            let _ = sender.send(Selection {
                source,
                files,
                size,
            });
            ctx.request_repaint();
        });
        self.message = None;
        self.view = View::Searching(receiver);
    }

    /// Prend en compte les fichiers déposés et le travail d'arrière-plan.
    pub fn update(&mut self, ctx: &Context) {
        let dropped = theme::dropped(ctx);
        if !dropped.is_empty() && !matches!(self.view, View::Running(_) | View::Searching(_)) {
            self.open(ctx, dropped);
        }
        let mut next = None;
        match &mut self.view {
            View::Searching(receiver) => {
                if let Ok(selection) = receiver.try_recv() {
                    if selection.files.is_empty() {
                        self.message =
                            Some("Aucune image PNG, JPEG, WebP ou GIF à cet endroit.".into());
                        next = Some(View::Welcome);
                    } else {
                        self.selection = Some(selection);
                        self.index = 0;
                        self.pictures = None;
                        next = Some(View::Settings);
                    }
                }
            }
            View::Running(batch) => {
                for event in batch.events.try_iter() {
                    match event {
                        Event::File(path, done) => {
                            batch.done = done;
                            batch.last = name(&path);
                        }
                        Event::End(summary) => next = Some(View::Report(summary)),
                    }
                }
            }
            _ => {}
        }
        if let Some(next) = next {
            self.view = next;
        }
        if matches!(self.view, View::Settings) {
            self.try_settings(ctx);
        }
    }

    fn current(&self) -> Option<&PathBuf> {
        self.selection.as_ref()?.files.get(self.index)
    }

    fn try_settings(&mut self, ctx: &Context) {
        let Some(path) = self.current().cloned() else {
            return;
        };
        let settings = self.settings();
        self.trials.ask(Request {
            path: path.clone(),
            settings,
        });
        if !self.trials.refresh() {
            return;
        }
        if let Some((Ok(trial), _)) = self.trials.latest(&path) {
            if let Some(views) = &trial.views {
                let load = |name: &str, images: &[RgbaImage; 2]| {
                    [0, 1].map(|side| {
                        let image = &images[side];
                        let size = [image.width() as usize, image.height() as usize];
                        let pixels = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                        ctx.load_texture(format!("{name}{side}"), pixels, TextureOptions::LINEAR)
                    })
                };
                self.pictures = Some(Pictures {
                    whole: load("entière", &views.whole),
                    detail: load("détail", &views.detail),
                    path,
                });
            }
        }
    }

    /// Affiche l'outil ; vrai si l'utilisateur veut revenir à la liste.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let leave = ui
            .add_enabled_ui(!self.is_running(), |ui| back(ui, "Images").clicked())
            .inner;
        match &self.view {
            View::Welcome => self.welcome(ui),
            View::Searching(_) => {
                title(ui, NAME, "Recherche des images...");
                ui.add_space(20.0);
                ui.spinner();
            }
            View::Settings => self.edit(ui),
            View::Running(batch) => running(ui, batch),
            View::Report(summary) => {
                let source = self.selection.as_ref().map(Selection::folder);
                let source = source.unwrap_or(Path::new(""));
                if report(ui, summary, self.output.as_deref(), source) {
                    self.view = View::Welcome;
                }
            }
        }
        leave
    }

    fn welcome(&mut self, ui: &mut Ui) {
        title(ui, NAME, "Tout se passe sur votre PC.");
        ui.add_space(16.0);
        let hovered = theme::is_dropping(ui);
        let size = vec2(ui.available_width(), 300.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let fill = if hovered {
            colors().panel
        } else {
            colors().drop
        };
        ui.painter().rect_filled(rect, 12, fill);
        let color = if hovered { colors().sea } else { colors().edge };
        let mut outline: Vec<Pos2> = vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
        outline.push(rect.left_top());
        ui.painter().extend(egui::Shape::dashed_line(
            &outline,
            Stroke::new(2.0, color),
            8.0,
            6.0,
        ));
        let mut picked = None;
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink(24.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(52.0);
                let text = if hovered {
                    "Relâchez pour ajouter"
                } else {
                    "Déposez des images ou un dossier"
                };
                ui.label(strong(text, 21.0));
                ui.label(RichText::new("PNG, JPEG, WebP ou GIF").color(colors().grey));
                ui.add_space(14.0);
                // Deux boutons centrés côte à côte.
                let (width, gap) = (190.0, 12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.add_space((ui.available_width() - 2.0 * width - gap) / 2.0);
                    if button(ui, "Choisir un dossier", true, vec2(width, 46.0)).clicked() {
                        picked = rfd::FileDialog::new()
                            .pick_folder()
                            .map(|folder| vec![folder]);
                    }
                    if button(ui, "Choisir des images", false, vec2(width, 46.0)).clicked() {
                        picked = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "mpo", "gif"])
                            .pick_files();
                    }
                });
            });
        });
        if let Some(message) = &self.message {
            ui.add_space(8.0);
            ui.label(RichText::new(message).color(colors().alert));
        }
        if let Some(paths) = picked {
            let ctx = ui.ctx().clone();
            self.open(&ctx, paths);
        }
    }

    fn edit(&mut self, ui: &mut Ui) {
        let Some(selection) = &self.selection else {
            return;
        };
        let (count, files) = (selection.files.len(), selection.files.clone());
        let source = selection.source.clone();
        let place = if self.together {
            "Résultats dans votre dossier SudSuite. Les originaux ne changent pas."
        } else {
            "Résultats à côté des originaux, avec le suffixe _min. Les originaux ne changent pas ; \
             un ancien résultat est remplacé."
        };
        let detail = format!(
            "{} : {}, {}",
            name(&selection.source),
            images(count),
            format_size_short(selection.size)
        );
        ui.horizontal(|ui| {
            title(ui, NAME, &detail);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Changer d'images", false, vec2(0.0, 44.0)).clicked() {
                    self.view = View::Welcome;
                }
            });
        });
        ui.add_space(12.0);
        let area = ui.available_rect_before_wrap();
        let mut left = area;
        left.max.x -= COLUMN + 28.0;
        let mut right = area;
        right.min.x = area.max.x - COLUMN;
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| self.preview(ui));
        ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
            let room = (ui.available_height() - FOOT).max(80.0);
            egui::ScrollArea::vertical()
                .max_height(room)
                .show(ui, |ui| self.options(ui));
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                let text = format!("Alléger {}", images(count));
                if button(ui, &text, true, vec2(COLUMN, 50.0)).clicked() {
                    let ctx = ui.ctx().clone();
                    self.output = if source.is_dir() {
                        output::folder_for(TASK, &source)
                    } else {
                        output::folder(TASK)
                    };
                    let (settings, folder) = (self.settings(), self.output.clone());
                    self.view = View::Running(Batch {
                        events: start(files, settings, folder, move || ctx.request_repaint()),
                        total: count,
                        done: 0,
                        last: String::new(),
                        started: Instant::now(),
                    });
                }
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(place).small().color(colors().grey))
                        .halign(Align::Min),
                );
            });
        });
        ui.advance_cursor_after_rect(area);
    }

    fn options(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(strong(presets::LABEL, 15.0));
            help(ui, presets::HELP);
        });
        let now = self.settings();
        let same = |preset: &Preset| {
            let (lossy, quality, webp) = recall(preset);
            settings(lossy, quality, webp) == now
        };
        let values = self.values();
        if let Some(preset) = self.presets.show(ui, same, || values) {
            self.apply(&preset);
        }
        ui.add_space(8.0);
        ui.label(strong("Mode", 15.0));
        choices(ui, |ui| {
            ui.radio_value(&mut self.lossy, false, "Sans perte");
            ui.radio_value(&mut self.lossy, true, "Avec perte, bien plus léger");
        });
        if !self.lossy {
            ui.label(RichText::new("L'image reste identique.").color(colors().grey));
            return;
        }
        choices(ui, |ui| ui.checkbox(&mut self.webp, "Convertir en WebP"));
        ui.add_space(8.0);
        let label = ui.label(strong(format!("Qualité : {} sur 100", self.quality), 15.0));
        ui.spacing_mut().slider_width = COLUMN - 4.0;
        ui.add(egui::Slider::new(&mut self.quality, 1..=100).show_value(false))
            .labelled_by(label.id);
        let (risk, description) = quality_risk(self.quality);
        ui.label(strong(format!("Risque {}", risk.to_lowercase()), 15.0));
        ui.label(RichText::new(description).color(colors().grey));
    }

    fn preview(&mut self, ui: &mut Ui) {
        let Some(path) = self.current().cloned() else {
            return;
        };
        let total = self.selection.as_ref().map_or(0, |all| all.files.len());
        let size = vec2(ui.available_width(), ui.available_height() - 50.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 12, colors().ground);
        if response.dragged() || response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                self.split = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            }
        }
        let trial = self.trials.latest(&path);
        let pictures = self
            .pictures
            .as_ref()
            .filter(|pictures| pictures.path == path);
        match (trial, pictures) {
            (Some((Err(error), _)), _) => {
                message(
                    ui,
                    rect,
                    &format!("Image illisible : {error}"),
                    colors().alert,
                );
            }
            (Some((Ok(trial), current)), Some(pictures)) => {
                response.on_hover_cursor(CursorIcon::ResizeHorizontal);
                let textures = if self.detail {
                    &pictures.detail
                } else {
                    &pictures.whole
                };
                compare(ui, rect, textures, self.split, self.detail);
                let before = format!("Avant, {}", format_size_short(trial.original));
                tag(ui, rect.left_bottom() + vec2(12.0, -12.0), false, &before);
                let after = if !current {
                    "Calcul...".to_string()
                } else if trial.size >= trial.original {
                    "Déjà optimale".to_string()
                } else {
                    format!(
                        "Après, {} (−{} %)",
                        format_size_short(trial.size),
                        gain(trial.original, trial.size)
                    )
                };
                tag(ui, rect.right_bottom() + vec2(-12.0, -12.0), true, &after);
            }
            _ => message(ui, rect, "Préparation de l'aperçu...", colors().grey),
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            choices(ui, |ui| ui.checkbox(&mut self.detail, "Taille réelle"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if total > 1 {
                    let next = button(ui, "→", false, vec2(40.0, 40.0));
                    if next.on_hover_text("Image suivante").clicked() {
                        self.index = (self.index + 1) % total;
                    }
                    let previous = button(ui, "←", false, vec2(40.0, 40.0));
                    if previous.on_hover_text("Image précédente").clicked() {
                        self.index = (self.index + total - 1) % total;
                    }
                    let place = format!("{} sur {total}", self.index + 1);
                    ui.label(RichText::new(place).color(colors().grey));
                }
                ui.add(egui::Label::new(strong(name(&path), 15.0)).truncate());
            });
        });
    }
}

fn settings(lossy: bool, quality: u8, webp: bool) -> Settings {
    if lossy {
        Settings::Lossy { quality, webp }
    } else {
        Settings::Lossless
    }
}

/// Perte, qualité et WebP d'un préréglage ; une valeur absente ou inconnue
/// redevient celle de départ.
fn recall(preset: &Preset) -> (bool, u8, bool) {
    let quality = preset.get("qualité").and_then(|value| value.parse().ok());
    (
        preset.get("perte") != Some("n"),
        quality.filter(|one| (1..=100).contains(one)).unwrap_or(80),
        preset.get("webp") != Some("n"),
    )
}

/// Dessine l'avant à gauche de la séparation et l'après à droite.
fn compare(ui: &Ui, rect: Rect, textures: &[TextureHandle; 2], split: f32, detail: bool) {
    let size = textures[0].resolution_vec2();
    // En taille réelle, un pixel de l'image vaut un pixel de l'écran.
    let scale = if detail {
        1.0 / ui.ctx().pixels_per_point()
    } else {
        (rect.width() / size.x).min(rect.height() / size.y).min(1.0)
    };
    let image = Rect::from_center_size(rect.center(), size * scale);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let line = rect.left() + rect.width() * split;
    let (mut before, mut after) = (rect, rect);
    before.max.x = line;
    after.min.x = line;
    for (clip, texture) in [before, after].into_iter().zip(textures) {
        ui.painter()
            .with_clip_rect(clip.intersect(ui.clip_rect()))
            .image(texture.id(), image, uv, Color32::WHITE);
    }
    let painter = ui.painter();
    painter.vline(line, rect.y_range(), Stroke::new(4.0, colors().ink));
    painter.vline(line, rect.y_range(), Stroke::new(2.0, colors().surface));
    painter.circle(
        pos2(line, rect.center().y),
        9.0,
        colors().surface,
        Stroke::new(1.5, colors().ink),
    );
}

fn tag(ui: &Ui, corner: Pos2, right: bool, text: &str) {
    let font = theme::strong_font(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, colors().surface);
    let size = galley.size() + vec2(20.0, 10.0);
    let left = if right { corner.x - size.x } else { corner.x };
    let rect = Rect::from_min_size(pos2(left, corner.y - size.y), size);
    ui.painter().rect_filled(rect, 6, colors().ink);
    ui.painter()
        .galley(rect.min + vec2(10.0, 5.0), galley, colors().surface);
}

fn message(ui: &Ui, rect: Rect, text: &str, color: Color32) {
    let font = egui::FontId::proportional(15.0);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, color);
}

fn running(ui: &mut Ui, batch: &Batch) {
    title(ui, NAME, "Compression en cours");
    ui.add_space(24.0);
    let elapsed = batch.started.elapsed().as_secs_f64();
    let left = elapsed / batch.done.max(1) as f64 * (batch.total - batch.done) as f64;
    let stopping = interrupt::requested();
    let state = if stopping {
        "Arrêt après les images en cours...".to_string()
    } else if batch.done == 0 {
        "Démarrage...".to_string()
    } else {
        format!("Encore {} environ", format_duration(left))
    };
    ui.horizontal(|ui| {
        ui.label(strong(
            format!("{} sur {}", images(batch.done), batch.total),
            21.0,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(state).color(colors().grey));
        });
    });
    let ratio = batch.done as f32 / batch.total.max(1) as f32;
    bar(ui, ratio, vec2(ui.available_width(), 16.0), colors().sea);
    ui.label(RichText::new(&batch.last).color(colors().grey));
    ui.add_space(16.0);
    ui.add_enabled_ui(!stopping, |ui| {
        if button(ui, "Arrêter", false, vec2(120.0, 46.0)).clicked() {
            interrupt::request();
        }
    });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(250));
}

/// Affiche le bilan ; vrai si l'utilisateur veut continuer avec d'autres images.
fn report(ui: &mut Ui, summary: &Summary, output: Option<&Path>, source: &Path) -> bool {
    // Sans image allégée, le dossier des résultats n'est pas créé.
    let folder = output.filter(|folder| folder.is_dir()).unwrap_or(source);
    let done = summary.done + summary.skipped + summary.errors.len();
    let (heading, detail) = if summary.interrupted {
        let detail = format!("{} sur {} traitées", images(done), summary.total);
        ("Compression arrêtée", detail)
    } else {
        let time = format_duration(summary.seconds);
        ("C'est fait", format!("{} en {time}", images(done)))
    };
    title(ui, heading, &detail);
    ui.add_space(12.0);
    Frame::new()
        .fill(colors().panel)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(28, 22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let percent = gain(summary.original, summary.size);
            if summary.saved() > 0 {
                let saved = format!("{} gagnés", format_size_short(summary.saved()));
                ui.label(strong(saved, 48.0).color(colors().sea));
                ui.label(format!("Vos images pèsent {percent} % de moins."));
            } else {
                ui.label(strong("Rien à gagner", 48.0).color(colors().sea));
                ui.label("Aucune image ne pouvait être allégée avec ces réglages.");
            }
            ui.add_space(10.0);
            let after = summary.size as f32 / summary.original.max(1) as f32;
            for (label, size, ratio, color) in [
                ("Avant", summary.original, 1.0, colors().edge),
                ("Après", summary.size, after, colors().sea),
            ] {
                ui.horizontal(|ui| {
                    ui.set_min_height(24.0);
                    ui.add_sized([56.0, 24.0], egui::Label::new(label).halign(Align::Min));
                    let width = ui.available_width() - 90.0;
                    bar(ui, ratio, vec2(width, 16.0), color);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(strong(format_size_short(size), 15.0));
                    });
                });
            }
        });
    ui.add_space(10.0);
    ui.columns(3, |columns| {
        let figures = [
            (summary.done, "allégées"),
            (summary.skipped, "déjà optimales, non copiées"),
            (summary.errors.len(), "non traitées"),
        ];
        for (ui, (value, label)) in columns.iter_mut().zip(figures) {
            ui.spacing_mut().item_spacing.y = 2.0;
            let line = ui.max_rect();
            ui.painter()
                .hline(line.x_range(), line.top(), Stroke::new(1.0, colors().faint));
            ui.add_space(8.0);
            ui.label(strong(value.to_string(), 24.0));
            ui.label(RichText::new(label).color(colors().grey));
        }
    });
    ui.add_space(10.0);
    if summary.animated > 0 {
        ui.label(format!(
            "Animations réduites à leur première image : {}",
            summary.animated
        ));
    }
    if summary.done > 0 {
        let text = match output {
            Some(_) => "Enregistrées dans votre dossier de résultats",
            None => "Enregistrées à côté des originaux, avec le suffixe _min",
        };
        ui.label(RichText::new(text).color(colors().grey));
        ui.add(egui::Label::new(strong(folder.display().to_string(), 15.0)).truncate());
    }
    let room = (ui.available_height() - 64.0).max(40.0);
    egui::ScrollArea::vertical()
        .max_height(room)
        .show(ui, |ui| {
            for (path, error) in &summary.errors {
                ui.label(RichText::new(format!("{} : {error}", name(path))).color(colors().alert));
            }
        });
    let mut again = false;
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if button(ui, "Ouvrir le dossier", true, vec2(0.0, 46.0)).clicked() {
                let _ = open_folder(folder);
            }
            again = button(ui, "Alléger d'autres images", false, vec2(0.0, 46.0)).clicked();
        });
    });
    again
}

fn images(count: usize) -> String {
    format!("{count} image{}", if count > 1 { "s" } else { "" })
}

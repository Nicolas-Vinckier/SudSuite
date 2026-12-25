//! Version fenêtre de SudSuite.

mod compress;
mod theme;
mod tool;

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use eframe::egui::{
    self, vec2, Align2, Color32, Context, CornerRadius, Frame, Margin, Panel, RichText, Role,
    ScrollArea, Sense, Ui, ViewportCommand, WidgetInfo,
};

use crate::core::browser::sections;
use crate::core::install::{self, Update};
use crate::core::launcher::{self, Entry};
use crate::core::stage;
use compress::Compress;
use theme::{button, card, choices, link, strong, title, Icon, GREY};
use tool::Tool;

const PROGRAM: &str = "sudsuite-fenetre";
const SETUP: &str = "Mises à jour";

enum View {
    Tools(Icon),
    Compress(Box<Compress>),
    Tool(Tool),
    Setup,
}

struct App {
    entries: &'static [Entry],
    view: View,
    /// Rubrique de l'outil ouvert.
    icon: Icon,
    /// Fichiers déposés avant d'avoir choisi un outil.
    waiting: Vec<PathBuf>,
    search: Option<Receiver<Option<String>>>,
    newer: Option<String>,
    automatic: bool,
    /// Le programme vient d'être remplacé.
    updated: Arc<AtomicBool>,
    program: Option<PathBuf>,
    /// La fenêtre se ferme dès que le travail en cours s'est arrêté.
    closing: bool,
}

/// Les outils qui écrivent dans le dossier courant utilisent « Documents ».
#[cfg(windows)]
fn enter_documents() {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    const FOLDERS: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders";
    // `ExpandString` n'est pas nécessaire : seul %USERPROFILE% y est utilisé.
    let documents = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(FOLDERS)
        .and_then(|key| key.get_value::<String, _>("Personal"));
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let documents = documents
        .unwrap_or_else(|_| "%USERPROFILE%\\Documents".into())
        .replace("%USERPROFILE%", &profile);
    if std::env::set_current_dir(documents).is_err() {
        let _ = std::env::set_current_dir(profile);
    }
}

#[cfg(not(windows))]
fn enter_documents() {}

pub fn run(entries: &'static [Entry]) -> ExitCode {
    // Des fichiers déposés sur l'icône du programme arrivent en arguments.
    let waiting: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .filter_map(|path| std::path::absolute(path).ok())
        .filter(|path| path.exists())
        .collect();
    enter_documents();
    thread::spawn(|| {
        // Juste après une mise à jour, l'ancien programme finit de se fermer.
        thread::sleep(Duration::from_secs(3));
        install::clean();
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SudSuite")
            .with_icon(theme::app_icon())
            .with_inner_size([1080.0, 720.0])
            .with_min_inner_size([860.0, 620.0])
            .with_drag_and_drop(true),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "SudSuite",
        options,
        Box::new(move |context| {
            theme::install(&context.egui_ctx);
            Ok(Box::new(App::new(&context.egui_ctx, entries, waiting)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("SudSuite")
                .set_description(format!("La fenêtre n'a pas pu s'ouvrir : {error}"))
                .show();
            ExitCode::FAILURE
        }
    }
}

impl App {
    fn new(ctx: &Context, entries: &'static [Entry], waiting: Vec<PathBuf>) -> Self {
        let wake = ctx.clone();
        stage::open(move || wake.request_repaint());
        // La recherche ne retarde pas la fenêtre, et n'installe jamais rien.
        let (sender, receiver) = channel();
        let wake = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(install::newer_version());
            wake.request_repaint();
        });
        App {
            entries,
            view: View::Tools(Icon::Images),
            icon: Icon::Images,
            waiting,
            search: Some(receiver),
            newer: None,
            automatic: install::is_automatic(),
            updated: Arc::default(),
            // Une fois remplacé, le programme en cours change de nom.
            program: std::env::current_exe().ok(),
            closing: false,
        }
    }

    fn is_running(&self) -> bool {
        match &self.view {
            View::Compress(tool) => tool.is_running(),
            View::Tool(tool) => tool.is_running(),
            _ => false,
        }
    }

    fn open(&mut self, view: View) {
        if let View::Tool(tool) = &mut self.view {
            tool.leave();
        }
        self.view = view;
    }

    fn open_entry(&mut self, ctx: &Context, entry: &'static Entry) {
        let waiting = std::mem::take(&mut self.waiting);
        if entry.key == "compressor" {
            self.open(View::Compress(Box::new(Compress::new(ctx, waiting))));
            return;
        }
        let launcher::Tool::Run(run) = entry.tool else {
            return;
        };
        let prefill = waiting.first().map(PathBuf::as_path);
        let tool = Tool::start(entry.label, entry.detail, entry.group, prefill, move || {
            run(&[])
        });
        self.open(View::Tool(tool));
    }

    fn update_program(&mut self) {
        let updated = self.updated.clone();
        let tool = Tool::start(
            SETUP,
            "SudSuite redémarre ensuite.",
            SETUP,
            None,
            move || {
                let result = install::update(PROGRAM)?;
                updated.store(result == Update::Done, Ordering::SeqCst);
                Ok(result.code())
            },
        );
        self.open(View::Tool(tool));
    }

    fn update(&mut self, ctx: &Context) {
        if let Some(Ok(newer)) = self.search.as_ref().map(Receiver::try_recv) {
            self.newer = newer;
            self.search = None;
        }
        match &mut self.view {
            View::Compress(tool) => tool.update(ctx),
            View::Tool(tool) => {
                tool.update(ctx);
                if self.updated.load(Ordering::SeqCst) && tool.finished().is_some() {
                    self.updated.store(false, Ordering::SeqCst);
                    let started = self.program.as_ref().map(|path| Command::new(path).spawn());
                    if matches!(started, Some(Ok(_))) {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
            View::Tools(_) => {
                let dropped = theme::dropped(ctx);
                if !dropped.is_empty() {
                    self.waiting = dropped;
                }
            }
            View::Setup => {}
        }
        if ctx.input(|input| input.viewport().close_requested()) && self.is_running() {
            // Fermer maintenant couperait l'écriture des fichiers en cours.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            stage::stop();
            self.closing = true;
        }
        if self.closing && !self.is_running() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(strong("SudSuite", 22.0).color(theme::SEA));
        });
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let enabled = !self.is_running();
        let current = (!matches!(self.view, View::Setup)).then_some(self.icon);
        for (icon, name, color) in Icon::ALL {
            if section(ui, icon, name, color, current == Some(icon), enabled) {
                self.icon = icon;
                self.open(View::Tools(icon));
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    let version = format!("Version {}", install::VERSION);
                    if link(ui, &version, &format!("{version}, mises à jour")).clicked() {
                        self.open(View::Setup);
                    }
                });
                if let Some(version) = &self.newer {
                    let text = format!("Mettre à jour en {version}");
                    ui.add_space(4.0);
                    let size = vec2(ui.available_width(), 44.0);
                    if button(ui, &text, true, size).clicked() {
                        self.update_program();
                    }
                }
            });
        });
    }

    fn tools(&mut self, ui: &mut Ui, icon: Icon) {
        let (_, name, _) = Icon::ALL[icon as usize];
        let hovered = theme::is_dropping(ui);
        let detail = match &self.waiting[..] {
            _ if hovered => "Relâchez, puis choisissez l'outil à utiliser.".to_string(),
            [] => "Choisissez un outil. Tout se passe sur votre PC.".to_string(),
            [path] => format!(
                "Choisissez l'outil à utiliser pour « {} ».",
                theme::name(path)
            ),
            paths => format!(
                "Choisissez l'outil à utiliser pour {} éléments.",
                paths.len()
            ),
        };
        title(ui, name, &detail);
        if !self.waiting.is_empty() && link(ui, "Ne pas les utiliser", "Oublier").clicked() {
            self.waiting.clear();
        }
        ui.add_space(14.0);
        let mut chosen = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let sections = sections(self.entries);
            for (_, tools) in sections.iter().filter(|(group, _)| *group == name) {
                for entry in tools {
                    if card(ui, entry.label, entry.detail, false).clicked() {
                        chosen = Some(*entry);
                    }
                }
            }
        });
        if let Some(entry) = chosen {
            let ctx = ui.ctx().clone();
            self.open_entry(&ctx, entry);
        }
    }

    fn setup(&mut self, ui: &mut Ui) {
        title(ui, SETUP, &format!("Version {}", install::VERSION));
        ui.add_space(16.0);
        let text = match &self.newer {
            Some(version) => format!("Mettre à jour en {version}"),
            None => "Chercher et installer".into(),
        };
        if button(ui, &text, true, vec2(220.0, 46.0)).clicked() {
            self.update_program();
            return;
        }
        ui.label(
            RichText::new(
                "La nouvelle version est vérifiée avant de remplacer celle-ci, puis SudSuite \
                 redémarre.",
            )
            .color(GREY),
        );
        ui.add_space(18.0);
        let mut automatic = self.automatic;
        let text = "Chercher une nouvelle version chaque jour";
        choices(ui, |ui| ui.checkbox(&mut automatic, text));
        ui.label(
            RichText::new("Interroge GitHub et vous prévient, sans rien installer.").color(GREY),
        );
        if automatic != self.automatic && install::set_automatic(automatic).is_ok() {
            self.automatic = automatic;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.update(&ctx);
        Panel::left("navigation")
            .exact_size(224.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::GROUND)
                    .inner_margin(Margin::symmetric(12, 18)),
            )
            .show(ui, |ui| self.navigation(ui));
        let corner = CornerRadius {
            nw: 14,
            ..CornerRadius::ZERO
        };
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::WHITE)
                    .corner_radius(corner)
                    .inner_margin(Margin::symmetric(32, 22)),
            )
            .show(ui, |ui| {
                let leave = match &mut self.view {
                    View::Compress(tool) => tool.show(ui),
                    View::Tool(tool) => tool.show(ui),
                    View::Tools(icon) => {
                        let icon = *icon;
                        self.tools(ui, icon);
                        false
                    }
                    View::Setup => {
                        self.setup(ui);
                        false
                    }
                };
                if leave {
                    self.view = match &self.view {
                        View::Tool(tool) if tool.is_named(SETUP) => View::Setup,
                        _ => View::Tools(self.icon),
                    };
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let View::Tool(tool) = &mut self.view {
            tool.leave();
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::GROUND.to_normalized_gamma_f32()
    }
}

/// Rubrique de la suite ; vrai si elle est choisie.
fn section(
    ui: &mut Ui,
    icon: Icon,
    name: &str,
    color: Color32,
    selected: bool,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if selected {
        ui.painter().rect_filled(rect, 8, theme::SELECTED);
    } else if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 8, theme::PANEL);
    }
    theme::focus(ui, &response, 8);
    let fade = |color: Color32| {
        if enabled || selected {
            color
        } else {
            color.gamma_multiply(0.55)
        }
    };
    icon.paint(ui, rect.left_center() + vec2(23.0, 0.0), 22.0, fade(color));
    let font = if selected {
        theme::strong_font(15.0)
    } else {
        egui::FontId::proportional(15.0)
    };
    ui.painter().text(
        rect.left_center() + vec2(46.0, -1.0),
        Align2::LEFT_CENTER,
        name,
        font,
        fade(theme::INK),
    );
    let clicked = response.clicked();
    if !enabled {
        response.on_hover_text("Arrêtez d'abord l'opération en cours.");
    }
    clicked
}

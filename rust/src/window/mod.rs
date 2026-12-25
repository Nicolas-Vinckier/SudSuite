//! Version fenêtre de SudSuite.

mod catalog;
mod compress;
mod folders;
mod form;
mod parts;
mod removal;
mod report;
mod repos;
mod sheets;
mod theme;
mod tool;
mod transfer;
mod vault;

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
use crate::core::desktop;
use crate::core::install::{self, Update};
use crate::core::launcher::Entry;
use crate::core::output;
use crate::core::process::open_folder;
use crate::core::stage;
use compress::Compress;
use folders::Folders;
use form::Form;
use repos::Repos;
use theme::{button, choices, link, strong, title, Icon, GREY};
use tool::{Job, Words};
use vault::Vault;

pub use removal::run as uninstall;

const SETUP: &str = "Réglages";
const UPDATE: &str = "Mises à jour";

/// Ce que la recherche automatique a trouvé.
enum News {
    Available(String),
    Downloading(String),
    /// Déjà installée : elle sert au prochain lancement.
    Ready(String),
}

/// Écran propre à un outil.
trait Screen {
    fn is_running(&self) -> bool;
    /// Prend en compte les fichiers déposés.
    fn update(&mut self, ctx: &Context);
    /// Affiche l'outil ; vrai si l'utilisateur veut revenir à la liste.
    fn show(&mut self, ui: &mut Ui) -> bool;
}

enum View {
    Screen(Box<dyn Screen>),
    Tools(Icon),
    Compress(Box<Compress>),
    Update(Box<Job>),
    Setup,
    Install,
}

struct App {
    entries: &'static [Entry],
    view: View,
    /// Rubrique de l'outil ouvert.
    icon: Icon,
    /// Fichiers déposés avant d'avoir choisi un outil.
    waiting: Vec<PathBuf>,
    search: Receiver<News>,
    news: Option<News>,
    automatic: bool,
    /// Installer une nouvelle version sans demander.
    alone: bool,
    /// Ce programme est la copie installée.
    installed: bool,
    /// Dossier commun des résultats, ou à côté des originaux.
    results: Option<PathBuf>,
    /// Choix de l'écran d'installation.
    shortcut: bool,
    message: Option<String>,
    /// Le programme vient d'être remplacé.
    updated: Arc<AtomicBool>,
    program: Option<PathBuf>,
    /// La fenêtre se ferme dès que le travail en cours s'est arrêté.
    closing: bool,
}

/// Un chemin tapé sans dossier part de « Documents », pas du dossier du programme.
fn enter_documents() {
    if std::env::set_current_dir(output::documents()).is_err() {
        let _ = std::env::set_current_dir(std::env::var_os("USERPROFILE").unwrap_or_default());
    }
}

fn dialog(level: rfd::MessageLevel, text: &str) -> rfd::MessageDialog {
    rfd::MessageDialog::new()
        .set_level(level)
        .set_title("SudSuite")
        .set_description(text)
}

fn viewport(size: [f32; 2]) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("SudSuite")
        .with_icon(theme::app_icon())
        .with_inner_size(size)
}

/// Ouvre une fenêtre et attend sa fermeture.
fn show<A: eframe::App + 'static>(
    viewport: egui::ViewportBuilder,
    app: impl FnOnce(&Context) -> A + 'static,
) -> ExitCode {
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "SudSuite",
        options,
        Box::new(move |context| {
            theme::install(&context.egui_ctx);
            Ok(Box::new(app(&context.egui_ctx)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let text = format!("La fenêtre n'a pas pu s'ouvrir : {error}");
            dialog(rfd::MessageLevel::Error, &text).show();
            ExitCode::FAILURE
        }
    }
}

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
        desktop::refresh();
    });
    let viewport = viewport([1080.0, 720.0])
        .with_min_inner_size([860.0, 620.0])
        .with_drag_and_drop(true);
    show(viewport, move |ctx| App::new(ctx, entries, waiting))
}

/// Cherche une nouvelle version ; la copie installée se met à jour seule, sauf
/// réglage contraire. Le programme en cours n'est jamais interrompu.
fn watch(ctx: &Context, alone: bool) -> Receiver<News> {
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let Some(version) = install::newer_version() else {
            return;
        };
        let tell = |news| {
            let _ = sender.send(news);
            ctx.request_repaint();
        };
        if alone {
            tell(News::Downloading(version.clone()));
            if install::prepare(desktop::PROGRAM, &version).is_ok() {
                tell(News::Ready(version));
                return;
            }
        }
        // Après un échec, le bouton montre ce qui ne va pas.
        tell(News::Available(version));
    });
    receiver
}

impl App {
    fn new(ctx: &Context, entries: &'static [Entry], waiting: Vec<PathBuf>) -> Self {
        let wake = ctx.clone();
        stage::open(move || wake.request_repaint());
        let installed = desktop::is_current();
        let alone = output::updates_alone();
        // L'installation est proposée une fois, sauf si des fichiers attendent.
        let propose = !installed && !output::is_decided() && waiting.is_empty();
        App {
            entries,
            view: if propose {
                View::Install
            } else {
                View::Tools(Icon::Images)
            },
            installed,
            results: output::chosen(),
            shortcut: true,
            message: None,
            icon: Icon::Images,
            waiting,
            search: watch(ctx, installed && alone),
            news: None,
            automatic: install::is_automatic(),
            alone,
            updated: Arc::default(),
            // Une fois remplacé, le programme en cours change de nom.
            program: std::env::current_exe().ok(),
            closing: false,
        }
    }

    fn is_running(&self) -> bool {
        match &self.view {
            View::Compress(tool) => tool.is_running(),
            View::Update(job) => job.is_running(),
            View::Screen(tool) => tool.is_running(),
            _ => false,
        }
    }

    fn open(&mut self, view: View) {
        self.message = None;
        // Un choix non validé sur l'écran d'installation est oublié.
        self.results = output::chosen();
        self.view = view;
    }

    fn open_entry(&mut self, ctx: &Context, entry: &'static Entry) {
        let waiting = std::mem::take(&mut self.waiting);
        if entry.key == "compressor" {
            self.open(View::Compress(Box::new(Compress::new(ctx, waiting))));
            return;
        }
        let (place, name) = (entry.group, entry.label);
        let screen: Option<Box<dyn Screen>> = match entry.key {
            "folder" => Some(Box::new(Folders::new(place, name, waiting))),
            "vault" => Some(Box::new(Vault::new(place, name, waiting))),
            "git" => Some(Box::new(Repos::new(place, name, waiting))),
            key => sheets::find(key).map(|sheet| {
                Box::new(Form::new(ctx, place, name, sheet, waiting)) as Box<dyn Screen>
            }),
        };
        if let Some(screen) = screen {
            self.open(View::Screen(screen));
        }
    }

    fn update_program(&mut self) {
        let updated = self.updated.clone();
        let words = Words::new("Installée", "installées");
        let job = Job::start(words, Vec::new(), move || {
            let result = install::update(desktop::PROGRAM)?;
            updated.store(result == Update::Done, Ordering::SeqCst);
            Ok(result.code())
        });
        self.open(View::Update(Box::new(job.fixed())));
    }

    /// Ouvre la version qui vient d'être installée, puis ferme celle-ci.
    fn restart(&self, ctx: &Context) {
        let started = self.program.as_ref().map(|path| Command::new(path).spawn());
        if matches!(started, Some(Ok(_))) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Bouton de mise à jour, si une nouvelle version est prête ou disponible.
    fn update_button(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let (text, ready) = match &self.news {
            Some(News::Available(version)) => (format!("Mettre à jour en {version}"), false),
            Some(News::Ready(version)) => (format!("Redémarrer en {version}"), true),
            _ => return,
        };
        // Dans une ligne, le bouton centre son texte.
        let clicked = ui.horizontal(|ui| button(ui, &text, true, size).clicked());
        if !clicked.inner {
            return;
        }
        if ready {
            self.restart(ui.ctx());
        } else {
            self.update_program();
        }
    }

    fn update(&mut self, ctx: &Context) {
        if let Some(news) = self.search.try_iter().last() {
            self.news = Some(news);
        }
        let mut restart = false;
        match &mut self.view {
            View::Compress(tool) => tool.update(ctx),
            View::Screen(tool) => tool.update(ctx),
            View::Update(job) => {
                if self.updated.load(Ordering::SeqCst) && job.is_finished() {
                    self.updated.store(false, Ordering::SeqCst);
                    restart = true;
                }
            }
            View::Tools(_) => {
                let dropped = theme::dropped(ctx);
                if !dropped.is_empty() {
                    self.waiting = dropped;
                }
            }
            View::Setup | View::Install => {}
        }
        if restart {
            self.restart(ctx);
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
            ui.add_space(6.0);
            theme::logo(ui, 40.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(strong("Sud", 22.0).color(theme::LOGO_SUD));
            ui.label(strong("Suite", 22.0).color(theme::LOGO_SUITE));
        });
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let enabled = !self.is_running();
        let current = (!matches!(self.view, View::Setup | View::Install)).then_some(self.icon);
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
                    if link(ui, SETUP, SETUP).clicked() {
                        self.open(View::Setup);
                    }
                    if !self.installed {
                        ui.add_space(12.0);
                        if link(ui, "Installer", "Installer SudSuite").clicked() {
                            self.open(View::Install);
                        }
                    }
                });
                ui.add_space(4.0);
                let size = vec2(ui.available_width(), 44.0);
                self.update_button(ui, size);
            });
        });
    }

    fn tools(&mut self, ui: &mut Ui, icon: Icon) {
        let (_, name, color) = Icon::ALL[icon as usize];
        let hovered = theme::is_dropping(ui);
        let detail = match &self.waiting[..] {
            _ if hovered => "Relâchez, puis choisissez l'outil à utiliser.".to_string(),
            [] => {
                "Choisissez un outil, ou déposez d'abord vos fichiers ici. Tout se passe sur votre PC."
                    .to_string()
            },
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
            for (_, tools) in sections(self.entries)
                .iter()
                .filter(|(group, _)| *group == name)
            {
                chosen = catalog::grid(ui, tools, color);
            }
        });
        if let Some(entry) = chosen {
            let ctx = ui.ctx().clone();
            self.open_entry(&ctx, entry);
        }
    }

    /// Dossier commun des résultats, avec de quoi le changer.
    fn results_folder(&mut self, ui: &mut Ui) {
        let Some(folder) = self.results.clone() else {
            return;
        };
        ui.add(egui::Label::new(strong(folder.display().to_string(), 15.0)).truncate());
        ui.label(RichText::new("Chaque outil y a son sous-dossier.").color(GREY));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            if link(ui, "Changer de dossier", "Changer de dossier").clicked() {
                let start = folder.ancestors().find(|folder| folder.is_dir());
                let mut picker = rfd::FileDialog::new();
                if let Some(start) = start {
                    picker = picker.set_directory(start);
                }
                if let Some(folder) = picker.pick_folder() {
                    self.results = Some(folder);
                }
            }
            if folder.is_dir() && link(ui, "Ouvrir", "Ouvrir le dossier").clicked() {
                let _ = open_folder(&folder);
            }
        });
    }

    fn show_message(&self, ui: &mut Ui) {
        if let Some(message) = &self.message {
            ui.add_space(8.0);
            ui.label(RichText::new(message).color(theme::ALERT));
        }
    }

    fn setup(&mut self, ui: &mut Ui) {
        title(ui, SETUP, &format!("Version {}", install::VERSION));
        ui.add_space(18.0);
        ui.label(strong("Résultats", 17.0));
        let before = self.results.clone();
        let mut together = before.is_some();
        choices(ui, |ui| {
            ui.radio_value(&mut together, true, "Réunis dans un seul dossier");
            ui.radio_value(&mut together, false, "À côté des fichiers d'origine");
        });
        if together != before.is_some() {
            self.results = together.then(output::proposed);
        }
        self.results_folder(ui);
        if self.results != before {
            self.message = None;
            if let Err(error) = output::choose(self.results.as_deref()) {
                self.results = before;
                self.message = Some(format!("Réglage non enregistré : {error}"));
            }
        }
        self.show_message(ui);

        ui.add_space(24.0);
        ui.label(strong(UPDATE, 17.0));
        ui.add_space(4.0);
        let size = vec2(220.0, 46.0);
        let text = match &self.news {
            None => {
                let text = "Chercher et installer";
                let clicked = ui.horizontal(|ui| button(ui, text, true, size).clicked());
                if clicked.inner {
                    self.update_program();
                    return;
                }
                "La nouvelle version est vérifiée avant de remplacer celle-ci, puis SudSuite \
                 redémarre."
                    .into()
            }
            Some(News::Downloading(version)) => {
                format!("La version {version} se télécharge. Vous pouvez continuer à travailler.")
            }
            Some(News::Ready(version)) => {
                format!("La version {version} est installée et servira au prochain lancement.")
            }
            Some(News::Available(_)) => {
                "Elle est vérifiée avant de remplacer celle-ci, puis SudSuite redémarre.".into()
            }
        };
        self.update_button(ui, size);
        if !matches!(self.view, View::Setup) {
            return;
        }
        ui.label(RichText::new(text).color(GREY));
        ui.add_space(10.0);
        let mut automatic = self.automatic;
        let text = "Chercher une nouvelle version chaque jour";
        choices(ui, |ui| ui.checkbox(&mut automatic, text));
        ui.label(RichText::new("Interroge GitHub, sans rien envoyer de vos fichiers.").color(GREY));
        if automatic != self.automatic && install::set_automatic(automatic).is_ok() {
            self.automatic = automatic;
        }
        // Un fichier téléchargé n'est remplacé qu'à la demande.
        if !self.installed {
            return;
        }
        ui.add_space(10.0);
        let mut alone = self.alone;
        ui.add_enabled_ui(self.automatic, |ui| {
            choices(ui, |ui| {
                ui.checkbox(&mut alone, "L'installer sans me demander")
            });
        });
        ui.label(
            RichText::new("Elle sert au lancement suivant, sans interrompre votre travail.")
                .color(GREY),
        );
        if alone != self.alone && output::set_updates_alone(alone).is_ok() {
            self.alone = alone;
        }
    }

    fn install(&mut self, ui: &mut Ui) {
        theme::logo(ui, 112.0);
        ui.add_space(6.0);
        title(
            ui,
            "Installer SudSuite",
            "Dans le menu Démarrer, sans droits d'administrateur. Le fichier téléchargé peut \
             ensuite être supprimé.",
        );
        ui.add_space(18.0);
        ui.label(strong("Où ranger les résultats ?", 17.0));
        self.results.get_or_insert_with(output::proposed);
        self.results_folder(ui);
        ui.add_space(14.0);
        choices(ui, |ui| {
            ui.checkbox(&mut self.shortcut, "Ajouter un raccourci sur le Bureau")
        });
        ui.add_space(14.0);
        let (mut accepted, mut declined) = (false, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            accepted = button(ui, "Installer", true, vec2(160.0, 48.0)).clicked();
            declined = button(ui, "Utiliser sans installer", false, vec2(0.0, 48.0)).clicked();
        });
        ui.label(
            RichText::new("Sans installer, les résultats vont à côté des fichiers d'origine.")
                .color(GREY),
        );
        self.show_message(ui);
        if accepted {
            let done = output::choose(self.results.as_deref())
                .and_then(|()| desktop::install(self.shortcut))
                .and_then(|program| Command::new(program).spawn());
            match done {
                Ok(_) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                Err(error) => self.message = Some(format!("Installation impossible : {error}")),
            }
        }
        if declined {
            // Un choix déjà fait dans les réglages reste valable.
            if !output::is_decided() {
                let _ = output::choose(None);
            }
            self.open(View::Tools(self.icon));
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
                    View::Update(job) => {
                        let detail = "SudSuite redémarre ensuite.";
                        let running = job.is_running();
                        let leave = transfer::heading(ui, SETUP, UPDATE, detail, running);
                        job.show(ui);
                        leave
                    }
                    View::Screen(tool) => tool.show(ui),
                    View::Tools(icon) => {
                        let icon = *icon;
                        self.tools(ui, icon);
                        false
                    }
                    View::Setup => {
                        self.setup(ui);
                        false
                    }
                    View::Install => {
                        self.install(ui);
                        false
                    }
                };
                if leave {
                    self.view = match &self.view {
                        View::Update(_) => View::Setup,
                        _ => View::Tools(self.icon),
                    };
                }
            });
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

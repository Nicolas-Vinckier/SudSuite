//! Version fenêtre de SudSuite.

mod catalog;
mod compress;
mod folders;
mod form;
mod parts;
mod presets;
mod removal;
mod report;
mod repos;
mod search;
mod sheets;
mod theme;
mod tool;
mod transfer;
mod vault;

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Context, CornerRadius, Frame, Margin, Panel, Rect, RichText,
    Role, ScrollArea, Sense, ThemePreference, Ui, ViewportCommand, WidgetInfo,
};

use crate::core::browser::sections;
use crate::core::desktop;
use crate::core::install::{self, Update};
use crate::core::launcher::Entry;
use crate::core::output;
use crate::core::process::open_folder;
use crate::core::stage;
use crate::core::store;
use compress::Compress;
use folders::Folders;
use form::Form;
use parts::segments;
use repos::Repos;
use theme::{button, choices, colors, link, strong, title, Icon};
use tool::{Job, Words};
use vault::Vault;

pub use removal::run as uninstall;

const SETUP: &str = "Réglages";
const UPDATE: &str = "Mises à jour";

/// Largeur du champ de recherche.
const SEARCH_WIDTH: f32 = 260.0;

/// Délai entre deux recherches automatiques, tant que la fenêtre reste ouverte.
const SEARCH_EVERY: Duration = Duration::from_secs(4 * 3600);

/// Où en est la recherche d'une nouvelle version.
enum Search {
    Running,
    /// Version plus récente, ou `None` si celle-ci est la dernière.
    Found(Option<String>),
    Failed(String),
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
    /// Outil cherché, vide hors d'une recherche.
    query: String,
    /// Fichiers déposés avant d'avoir choisi un outil.
    waiting: Vec<PathBuf>,
    searches: Receiver<Search>,
    /// Lance une recherche sans attendre la prochaine.
    ask: Sender<()>,
    search: Option<Search>,
    /// Version à installer ; une recherche ratée ne la fait pas oublier.
    newer: Option<String>,
    automatic: bool,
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
            context.egui_ctx.set_theme(theme::chosen());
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

/// Cherche une nouvelle version à l'ouverture, puis de temps en temps ou à la
/// demande. Rien n'est jamais installé ici.
fn watch(ctx: &Context) -> (Sender<()>, Receiver<Search>) {
    let (ask, asked) = channel();
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let tell = |search| {
            let _ = sender.send(search);
            ctx.request_repaint();
        };
        let mut wanted = install::is_automatic();
        loop {
            if wanted {
                tell(Search::Running);
                tell(match install::search() {
                    Ok(version) => Search::Found(version),
                    Err(error) => Search::Failed(error.to_string()),
                });
            }
            wanted = match asked.recv_timeout(SEARCH_EVERY) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => install::is_automatic(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    });
    (ask, receiver)
}

impl App {
    fn new(ctx: &Context, entries: &'static [Entry], waiting: Vec<PathBuf>) -> Self {
        let wake = ctx.clone();
        stage::open(move || wake.request_repaint());
        let store = store::is_store();
        if store && !output::is_decided() {
            // Même choix de départ que l'installation, modifiable dans les réglages.
            let _ = output::choose(Some(&output::proposed()));
        }
        let installed = store || desktop::is_current();
        let (ask, searches) = watch(ctx);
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
            query: String::new(),
            waiting,
            searches,
            ask,
            search: None,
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
            View::Update(job) => job.is_running(),
            View::Screen(tool) => tool.is_running(),
            _ => false,
        }
    }

    fn open(&mut self, view: View) {
        self.message = None;
        self.query.clear();
        // Un choix non validé sur l'écran d'installation est oublié.
        self.results = output::chosen();
        self.view = view;
    }

    fn open_entry(&mut self, ctx: &Context, entry: &'static Entry) {
        let waiting = std::mem::take(&mut self.waiting);
        if let Some(icon) = Icon::of(entry.group) {
            self.icon = icon;
        }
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

    fn update(&mut self, ctx: &Context) {
        for search in self.searches.try_iter() {
            if let Search::Found(version) = &search {
                self.newer.clone_from(version);
            }
            self.search = Some(search);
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
            ui.label(strong("Sud", 22.0).color(colors().logo_sud));
            ui.label(strong("Suite", 22.0).color(colors().logo_suite));
        });
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let enabled = !self.is_running();
        // Une recherche porte sur toutes les rubriques.
        let outside = matches!(self.view, View::Setup | View::Install) || self.is_searching();
        let current = (!outside).then_some(self.icon);
        for (icon, name) in Icon::ALL {
            if section(ui, icon, name, current == Some(icon), enabled) {
                self.icon = icon;
                self.open(View::Tools(icon));
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                let mut setup = false;
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    setup = link(ui, SETUP, SETUP).clicked();
                    if let Some(version) = &self.newer {
                        ui.add_space(8.0);
                        setup |= badge(ui, "Mise à jour", version).clicked();
                    }
                });
                if setup {
                    self.open(View::Setup);
                }
                if !self.installed {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        if link(ui, "Installer", "Installer SudSuite").clicked() {
                            self.open(View::Install);
                        }
                    });
                }
            });
        });
    }

    fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    fn tools(&mut self, ui: &mut Ui, icon: Icon) {
        let (_, name) = Icon::ALL[icon as usize];
        // À droite du titre, au bord des cartes, le champ garde sa place quand les résultats changent.
        let row = ui.available_rect_before_wrap();
        let corner = pos2(row.right() - 12.0 - SEARCH_WIDTH, row.top());
        let place = Rect::from_min_size(corner, vec2(SEARCH_WIDTH, 38.0));
        let entered = search::field(ui, &mut self.query, place);
        let searching = self.is_searching();
        let tools = if searching {
            search::find(self.entries, &self.query)
        } else {
            let sections = sections(self.entries);
            let group = sections.into_iter().find(|(group, _)| *group == name);
            let tools = group.map(|(_, tools)| tools).unwrap_or_default();
            tools
                .into_iter()
                .map(|entry| (entry, icon.color()))
                .collect()
        };
        let hovered = theme::is_dropping(ui);
        let detail = match &self.waiting[..] {
            _ if hovered => "Relâchez, puis choisissez l'outil à utiliser.".to_string(),
            _ if searching => match tools.len() {
                0 => "Aucun outil trouvé. Essayez un autre mot, comme « photo » ou « PDF ».".into(),
                1 => "1 outil trouvé. Entrée l'ouvre.".into(),
                count => format!("{count} outils trouvés. Entrée ouvre le premier."),
            },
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
        title(ui, if searching { "Recherche" } else { name }, &detail);
        if !self.waiting.is_empty() && link(ui, "Ne pas les utiliser", "Oublier").clicked() {
            self.waiting.clear();
        }
        ui.add_space(14.0);
        let area = ScrollArea::vertical().id_salt(&self.query);
        let grid = area
            .auto_shrink(false)
            .show(ui, |ui| catalog::grid(ui, &tools));
        let first = tools.first().filter(|_| entered && searching);
        let chosen = grid.inner.or(first.map(|(entry, _)| *entry));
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
        ui.label(RichText::new("Chaque outil y a son sous-dossier.").color(colors().grey));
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
            ui.label(RichText::new(message).color(colors().alert));
        }
    }

    /// Choix du thème, appliqué tout de suite.
    fn appearance(&mut self, ui: &mut Ui) {
        ui.label(strong("Thème", 17.0));
        ui.add_space(4.0);
        let mut theme = ui.ctx().options(|options| options.theme_preference);
        let options = [
            (ThemePreference::System, "Système", None),
            (ThemePreference::Light, "Clair", None),
            (ThemePreference::Dark, "Sombre", None),
        ];
        // Dans une ligne, le cadre s'arrête au dernier choix.
        let changed = ui.horizontal(|ui| segments(ui, &mut theme, &options)).inner;
        ui.label(RichText::new("« Système » suit le thème de Windows.").color(colors().grey));
        if changed {
            let saved = theme::choose(ui.ctx(), theme);
            self.message = saved
                .err()
                .map(|error| format!("Réglage non enregistré : {error}"));
        }
    }

    fn setup(&mut self, ui: &mut Ui) {
        title(ui, SETUP, &format!("Version {}", install::VERSION));
        ui.add_space(18.0);
        self.appearance(ui);
        ui.add_space(24.0);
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
        if store::is_store() {
            ui.label(RichText::new(store::MANAGED).color(colors().grey));
            return;
        }
        let size = vec2(220.0, 46.0);
        let searching = matches!(self.search, Some(Search::Running));
        if let Some(version) = &self.newer {
            ui.label(format!("La version {version} est disponible."));
            ui.add_space(4.0);
            let text = format!("Installer la version {version}");
            // Dans une ligne, le bouton centre son texte.
            if ui
                .horizontal(|ui| button(ui, &text, true, size).clicked())
                .inner
            {
                self.update_program();
                return;
            }
        } else {
            let clicked = ui.add_enabled_ui(!searching, |ui| {
                ui.horizontal(|ui| button(ui, "Rechercher", false, size).clicked())
                    .inner
            });
            if clicked.inner {
                let _ = self.ask.send(());
            }
        }
        let text = match &self.search {
            _ if self.newer.is_some() => {
                "Elle est vérifiée avant de remplacer celle-ci, puis SudSuite redémarre.".into()
            }
            Some(Search::Running) => "Recherche en cours...".into(),
            Some(Search::Found(_)) => "SudSuite est à jour.".into(),
            Some(Search::Failed(error)) => format!("La recherche n'a pas abouti : {error}"),
            None => "Rien n'est installé sans votre accord.".into(),
        };
        ui.label(RichText::new(text).color(colors().grey));
        ui.add_space(10.0);
        let mut automatic = self.automatic;
        let text = "Chercher automatiquement les nouvelles versions";
        choices(ui, |ui| ui.checkbox(&mut automatic, text));
        ui.label(
            RichText::new(
                "Interroge GitHub, sans rien envoyer de vos fichiers. Une nouvelle version est \
                 signalée à côté de « Réglages », jamais installée sans vous.",
            )
            .color(colors().grey),
        );
        if automatic != self.automatic && install::set_automatic(automatic).is_ok() {
            self.automatic = automatic;
            if automatic {
                let _ = self.ask.send(());
            }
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
                .color(colors().grey),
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
        theme::follow(&ctx);
        self.update(&ctx);
        Panel::left("navigation")
            .exact_size(224.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(colors().ground)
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
                    .fill(colors().surface)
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
                        let area = ScrollArea::vertical().auto_shrink(false);
                        area.show(ui, |ui| self.setup(ui));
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
        colors().ground.to_normalized_gamma_f32()
    }
}

/// Pastille qui signale une nouvelle version.
fn badge(ui: &mut Ui, text: &str, version: &str) -> egui::Response {
    let font = theme::strong_font(13.0);
    let text = ui.painter().layout_no_wrap(text.into(), font, colors().on);
    let (rect, response) = ui.allocate_exact_size(text.size() + vec2(18.0, 6.0), Sense::click());
    let name = format!("Mise à jour {version} disponible");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &name));
    ui.painter().rect_filled(rect, 12, colors().alert);
    let corner = rect.center() - text.size() / 2.0;
    ui.painter().galley(corner, text, colors().on);
    theme::focus(ui, &response, 12);
    response.on_hover_text(format!("La version {version} est disponible."))
}

/// Rubrique de la suite ; vrai si elle est choisie.
fn section(ui: &mut Ui, icon: Icon, name: &str, selected: bool, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if selected {
        ui.painter().rect_filled(rect, 8, colors().selected);
    } else if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 8, colors().panel);
    }
    theme::focus(ui, &response, 8);
    let fade = |color: Color32| {
        if enabled || selected {
            color
        } else {
            color.gamma_multiply(0.55)
        }
    };
    icon.paint(
        ui,
        rect.left_center() + vec2(23.0, 0.0),
        22.0,
        fade(icon.color()),
    );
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
        fade(colors().ink),
    );
    let clicked = response.clicked();
    if !enabled {
        response.on_hover_text("Arrêtez d'abord l'opération en cours.");
    }
    clicked
}

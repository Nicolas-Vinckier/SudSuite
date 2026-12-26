//! Écran « Chiffrer un dossier ».

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{vec2, Align, Context, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder};

use super::parts::{self, facts, foot, help, paint, quoted, scheme, segments, shape, Fact, Spot};
use super::theme::{self, colors, link, strong};
use super::transfer::{heading, pick, Plan, Transfer, Wish};
use super::Screen;
use crate::core::process::show_file;
use crate::security::vault::{self, Action, Request};

const KEY_HELP: &str =
    "La clé est un petit fichier qui sert à relire vos documents chiffrés. Sans \
                        elle, personne ne peut les ouvrir, vous non plus. Gardez-en une copie sur \
                        une clé USB, jamais dans le même cloud.";

pub struct Vault {
    place: &'static str,
    name: &'static str,
    action: Action,
    /// Fichiers lisibles, puis dossier du cloud.
    paths: [Option<PathBuf>; 2],
    /// Présence de la clé, ou ce qui la rend inutilisable.
    key: Result<bool, String>,
    problem: Option<String>,
    /// Suite de la dernière action ; vrai si elle a réussi.
    notice: Option<(bool, String)>,
    transfer: Option<Transfer>,
}

impl Vault {
    pub fn new(place: &'static str, name: &'static str, waiting: Vec<PathBuf>) -> Self {
        let mut tool = Vault {
            place,
            name,
            action: Action::Encrypt,
            paths: [None, None],
            key: Ok(false),
            problem: None,
            notice: None,
            transfer: None,
        };
        tool.read_key();
        tool.receive(waiting);
        tool
    }

    fn read_key(&mut self) {
        self.key = vault::has_key().map_err(|error| error.to_string());
    }

    fn receive(&mut self, paths: Vec<PathBuf>) {
        let refused = parts::receive(&mut self.paths, paths).err();
        self.notice = refused.map(|text| (false, text));
        self.check();
    }

    fn request(&self) -> Option<Request> {
        let [Some(local), Some(cloud)] = &self.paths else {
            return None;
        };
        Some(Request {
            action: self.action,
            local: local.clone(),
            cloud: cloud.clone(),
        })
    }

    fn check(&mut self) {
        let result = self.request().map(|request| request.check());
        self.problem = result.and_then(Result::err).map(|error| error.to_string());
    }

    fn launch(&mut self) {
        self.read_key();
        self.check();
        let (Some(request), None, Ok(true)) = (self.request(), &self.problem, &self.key) else {
            return;
        };
        let words = |on: bool, text: &str| if on { text.to_string() } else { String::new() };
        let result = match self.action {
            Action::Decrypt => &request.local,
            _ => &request.cloud,
        };
        self.notice = None;
        self.transfer = Some(Transfer::start(Plan {
            to_right: words(self.action != Action::Decrypt, "Chiffrés vers le cloud"),
            to_left: words(self.action != Action::Encrypt, "Déchiffrés sur ce PC"),
            trial: false,
            live: self.action == Action::Follow,
            result: result.clone(),
            run: Arc::new(move || request.run()),
        }));
    }

    /// Exécute une action sur la clé et retient ce qu'elle a donné.
    fn with_key(&mut self, result: std::io::Result<String>) {
        self.notice = Some(match result {
            Ok(text) => (true, text),
            Err(error) => (false, error.to_string()),
        });
        self.read_key();
    }

    fn copy_key(&mut self) {
        if let Some(folder) = pick(None) {
            let copied = vault::copy_key(&vault::key_path(), &folder, self.paths[1].as_deref());
            let text = |path: PathBuf| format!("Clé copiée : {}", path.display());
            self.with_key(copied.map(text));
        }
    }

    fn middle(&mut self, ui: &mut Ui) {
        let ready = self.key == Ok(true);
        ui.add_space(12.0);
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, 72.0), Sense::hover());
        let center = rect.center();
        let color = if ready { colors().sea } else { colors().alert };
        ui.painter().circle_filled(center, 36.0, color);
        paint(ui, shape::KEY, center, 38.0, colors().on);
        let arrow = match self.action {
            Action::Encrypt => shape::RIGHT,
            Action::Decrypt => shape::LEFT,
            Action::Follow => shape::BOTH,
        };
        for side in [-1.0, 1.0] {
            paint(
                ui,
                arrow,
                center + vec2(side * 58.0, 0.0),
                24.0,
                colors().sea,
            );
        }
        let row = ui.available_rect_before_wrap();
        let row = row.with_max_y(row.top() + 28.0);
        let text = if ready { "Votre clé" } else { "Pas de clé" };
        // Le « ? » suit le texte, l'ensemble étant centré.
        let left = (row.width() - 104.0).max(0.0) / 2.0;
        let layout = Layout::left_to_right(Align::Center);
        let builder = UiBuilder::new()
            .max_rect(row.with_min_x(row.left() + left))
            .layout(layout);
        ui.scope_builder(builder, |ui| {
            ui.label(strong(text, 15.0));
            help(ui, KEY_HELP);
        });
        ui.spacing_mut().item_spacing.y = 6.0;
        if ready {
            if link(ui, "Copier la clé ailleurs", "Copier la clé ailleurs").clicked() {
                self.copy_key();
            }
            if link(ui, "Voir le fichier", "Voir le fichier de la clé").clicked() {
                let _ = show_file(&vault::key_path());
            }
        } else if self.key == Ok(false) {
            if link(ui, "Créer ma clé", "Créer ma clé").clicked() {
                let text = "Clé créée. Copiez-la tout de suite sur une clé USB.";
                self.with_key(vault::new_key().map(|()| text.into()));
            }
            if link(ui, "J'en ai déjà une", "Importer une clé").clicked() {
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    let text = "Clé installée sur ce PC.";
                    self.with_key(
                        vault::import_key(&file, &vault::key_path()).map(|()| text.into()),
                    );
                }
            }
        }
    }

    fn consequences(&self) -> [Fact; 3] {
        let fact = |shape, title, text: &str, serious| Fact {
            shape,
            title,
            text: text.into(),
            serious,
        };
        match self.action {
            Action::Encrypt => [
                fact(
                    shape::EYE,
                    "Ce que voit le cloud",
                    "Des fichiers « .sud » illisibles. Leurs noms restent visibles.",
                    false,
                ),
                fact(
                    shape::SHIELD,
                    "Vos originaux",
                    "Ils restent où ils sont, sans changement.",
                    false,
                ),
                fact(
                    shape::WARNING,
                    "À ne pas perdre",
                    "Sans la clé, impossible de relire les fichiers chiffrés.",
                    true,
                ),
            ],
            Action::Decrypt => [
                fact(
                    shape::EYE,
                    "Sur ce PC",
                    "Vos fichiers redeviennent lisibles.",
                    false,
                ),
                fact(
                    shape::SHIELD,
                    "Dans le cloud",
                    "Les fichiers chiffrés ne changent pas.",
                    false,
                ),
                fact(
                    shape::WARNING,
                    "Un fichier déjà présent",
                    "Il est remplacé par celui du cloud, même s'il est plus récent.",
                    true,
                ),
            ],
            Action::Follow => [
                fact(
                    shape::BOTH,
                    "Un fichier modifié",
                    "Il est mis à jour de l'autre côté en quelques secondes.",
                    false,
                ),
                fact(
                    shape::SHIELD,
                    "Modifié des deux côtés",
                    "Les deux versions sont gardées.",
                    false,
                ),
                fact(
                    shape::WARNING,
                    "Un fichier supprimé",
                    "Il est aussi supprimé de l'autre côté, sans passer par la Corbeille.",
                    true,
                ),
            ],
        }
    }

    fn summary(&self) -> Result<String, String> {
        if let Err(error) = &self.key {
            return Err(error.clone());
        }
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let [Some(local), Some(cloud)] = &self.paths else {
            return Err("Choisissez les deux dossiers, ou déposez-les ici.".into());
        };
        if self.key == Ok(false) {
            return Err("Créez votre clé, ou importez celle de votre autre PC.".into());
        }
        let (local, cloud) = (quoted(local), quoted(cloud));
        Ok(match self.action {
            Action::Encrypt => format!("Une copie chiffrée de {local} est créée dans {cloud}."),
            Action::Decrypt => format!("Une copie lisible de {cloud} est créée dans {local}."),
            Action::Follow => format!("{local} et {cloud} restent identiques, jusqu'à l'arrêt."),
        })
    }

    fn edit(&mut self, ui: &mut Ui) {
        let action = match self.action {
            Action::Encrypt => "Chiffrer",
            Action::Decrypt => "Déchiffrer",
            Action::Follow => "Démarrer",
        };
        if foot(ui, self.summary(), action) {
            self.launch();
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                let options = [
                    (Action::Encrypt, "Chiffrer", Some(shape::LOCK)),
                    (Action::Decrypt, "Déchiffrer", Some(shape::UNLOCK)),
                    (Action::Follow, "Garder à jour", Some(shape::LOOP)),
                ];
                segments(ui, &mut self.action, &options);
                help(
                    ui,
                    "« Chiffrer » crée une copie illisible sans votre clé. « Déchiffrer » fait \
                     l'inverse, par exemple sur un autre PC. « Garder à jour » fait les deux en \
                     continu.",
                );
            });
            ui.add_space(12.0);
            let spot = |shape, title, detail| Spot {
                shape,
                color: colors().ink,
                title,
                detail,
            };
            let spots = [
                spot(shape::COMPUTER, "Fichiers lisibles", "Sur ce PC"),
                spot(
                    shape::CLOUD,
                    "Dossier du cloud",
                    "OneDrive, Google Drive...",
                ),
            ];
            let paths = self.paths.clone();
            let picked = scheme(ui, spots, &paths, |ui| self.middle(ui));
            if let Some(index) = picked {
                if let Some(folder) = pick(paths[index].as_ref()) {
                    self.paths[index] = Some(folder);
                    self.notice = None;
                    self.check();
                }
            }
            if let Some((good, text)) = &self.notice {
                ui.add_space(4.0);
                let color = if *good { colors().sea } else { colors().alert };
                ui.label(strong(text, 15.0).color(color));
            }
            ui.add_space(16.0);
            facts(ui, self.consequences());
            if self.action != Action::Decrypt && self.key == Ok(true) {
                ui.add_space(10.0);
                let text = "Pour relire ces fichiers sur un autre PC, il faut y importer la clé.";
                ui.label(RichText::new(text).size(14.0).color(colors().grey));
            }
        });
    }
}

impl Screen for Vault {
    fn is_running(&self) -> bool {
        self.transfer.as_ref().is_some_and(Transfer::is_running)
    }

    fn update(&mut self, ctx: &Context) {
        let dropped = theme::dropped(ctx);
        if !dropped.is_empty() && self.transfer.is_none() {
            self.receive(dropped);
        }
    }

    fn show(&mut self, ui: &mut Ui) -> bool {
        let running = self.is_running();
        let detail = "Vos fichiers deviennent illisibles avant de partir dans le cloud.";
        let leave = heading(ui, self.place, self.name, detail, running);
        match &mut self.transfer {
            None => self.edit(ui),
            Some(transfer) => {
                if let Some(Wish::Edit | Wish::Real) = transfer.show(ui) {
                    self.transfer = None;
                    self.check();
                }
            }
        }
        leave
    }
}

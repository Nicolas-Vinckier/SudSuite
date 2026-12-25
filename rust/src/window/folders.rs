//! Écran « Synchroniser deux dossiers ».

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    vec2, Color32, ComboBox, Context, CursorIcon, Label, Role, ScrollArea, Sense, Ui, WidgetInfo,
};

use super::parts::{
    self, facts, foot, help, paint, quoted, scheme, segments, shape, switch, Fact, Spot,
};
use super::theme::{self, focus, strong, SEA, WHITE};
use super::transfer::{heading, pick, Plan, Transfer, Wish};
use super::Screen;
use crate::git::folder::{Request, Side};

const GREEN: Color32 = Color32::from_rgb(36, 122, 101);
const ORANGE: Color32 = Color32::from_rgb(190, 108, 20);
const INTERVALS: [(u64, &str); 6] = [
    (10, "toutes les 10 secondes"),
    (30, "toutes les 30 secondes"),
    (60, "toutes les minutes"),
    (300, "toutes les 5 minutes"),
    (900, "toutes les 15 minutes"),
    (3600, "toutes les heures"),
];

pub struct Folders {
    place: &'static str,
    name: &'static str,
    paths: [Option<PathBuf>; 2],
    /// Dossier de référence, ou dans les deux sens.
    source: Option<Side>,
    live: bool,
    interval: u64,
    trial: bool,
    /// Ce qui empêche de lancer.
    problem: Option<String>,
    /// Dépôt refusé.
    notice: Option<String>,
    transfer: Option<Transfer>,
}

impl Folders {
    pub fn new(place: &'static str, name: &'static str, waiting: Vec<PathBuf>) -> Self {
        let mut tool = Folders {
            place,
            name,
            paths: [None, None],
            source: None,
            live: false,
            interval: 60,
            trial: false,
            problem: None,
            notice: None,
            transfer: None,
        };
        tool.receive(waiting);
        tool
    }

    fn receive(&mut self, paths: Vec<PathBuf>) {
        self.notice = parts::receive(&mut self.paths, paths).err();
        self.check();
    }

    fn request(&self) -> Option<Request> {
        let [Some(left), Some(right)] = &self.paths else {
            return None;
        };
        Some(Request {
            left: left.clone(),
            right: right.clone(),
            source: self.source,
            interval: self.live.then_some(self.interval),
            dry_run: self.trial,
        })
    }

    /// Les dossiers sont relus sur le disque : seulement quand ils changent.
    fn check(&mut self) {
        let result = self.request().map(|request| request.check());
        self.problem = result.and_then(Result::err).map(|error| error.to_string());
    }

    /// Noms des dossiers ; leur position s'ils ne suffisent pas à les distinguer.
    fn names(&self) -> [String; 2] {
        let names = [0, 1].map(|index| self.paths[index].as_deref().map(quoted));
        match names {
            [Some(left), Some(right)] if left != right => [left, right],
            _ => ["le premier dossier".into(), "le second".into()],
        }
    }

    fn direction(&self) -> String {
        let [left, right] = self.names();
        match self.source {
            None => "Dans les deux sens".into(),
            Some(Side::Left) => format!("De {left} vers {right}"),
            Some(Side::Right) => format!("De {right} vers {left}"),
        }
    }

    fn launch(&mut self) {
        self.check();
        let (Some(request), None) = (self.request(), &self.problem) else {
            return;
        };
        let [left, right] = self.names();
        let (to_right, to_left) = (format!("Vers {right}"), format!("Vers {left}"));
        let only = |side, text| {
            if self.source == Some(side) {
                String::new()
            } else {
                text
            }
        };
        let result = match self.source {
            Some(Side::Right) => &request.left,
            _ => &request.right,
        };
        self.transfer = Some(Transfer::start(Plan {
            to_right: only(Side::Right, to_right),
            to_left: only(Side::Left, to_left),
            trial: self.trial,
            live: self.live,
            result: result.clone(),
            run: Arc::new(move || request.run()),
        }));
    }

    fn middle(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        let (rect, response) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::click());
        let direction = self.direction();
        let label = format!("Changer le sens de la copie : {direction}");
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        let fill = if response.hovered() { theme::INK } else { SEA };
        ui.painter().circle_filled(rect.center(), 42.0, fill);
        let arrow = match self.source {
            None => shape::BOTH,
            Some(Side::Left) => shape::RIGHT,
            Some(Side::Right) => shape::LEFT,
        };
        paint(ui, arrow, rect.center(), 40.0, WHITE);
        focus(ui, &response, 42);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.source = match self.source {
                None => Some(Side::Left),
                Some(Side::Left) => Some(Side::Right),
                Some(Side::Right) => None,
            };
        }
        ui.add_space(2.0);
        ui.add(Label::new(strong(direction, 15.0)).wrap());
        let hint = eframe::egui::RichText::new("Cliquez pour changer de sens");
        ui.label(hint.size(13.0).color(theme::GREY));
    }

    fn consequences(&self) -> [Fact; 3] {
        let [left, right] = self.names();
        let (new, changed, removed) = match self.source {
            None => (
                "Il est copié dans l'autre dossier.".to_string(),
                "La version la plus récente remplace l'autre.".to_string(),
                "Il est recopié depuis l'autre dossier. Pour l'enlever, supprimez-le des deux \
                 côtés."
                    .to_string(),
            ),
            Some(side) => {
                let (from, to) = match side {
                    Side::Left => (left, right),
                    Side::Right => (right, left),
                };
                (
                    format!("Ajouté dans {from}, il est copié dans {to}."),
                    format!("La version de {from} remplace l'autre, même plus récente."),
                    format!("Supprimé de {from}, il reste dans {to}."),
                )
            }
        };
        let fact = |shape, title, text, serious| Fact {
            shape,
            title,
            text,
            serious,
        };
        [
            fact(shape::PLUS, "Un nouveau fichier", new, false),
            fact(
                shape::BOTH,
                "Un fichier modifié",
                changed,
                self.source.is_some(),
            ),
            fact(shape::BIN, "Un fichier supprimé", removed, false),
        ]
    }

    fn options(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
            let options = [(false, "Une fois", None), (true, "En continu", None)];
            segments(ui, &mut self.live, &options);
            help(
                ui,
                "« En continu » laisse SudSuite surveiller les deux dossiers et recopier chaque \
                 changement, jusqu'à ce que vous l'arrêtiez.",
            );
            if self.live {
                let text = |seconds| INTERVALS.iter().find(|(known, _)| *known == seconds);
                let current = text(self.interval).map_or("", |(_, text)| text);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = WHITE;
                ComboBox::from_id_salt("intervalle")
                    .selected_text(current)
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for (seconds, text) in INTERVALS {
                            ui.selectable_value(&mut self.interval, seconds, text);
                        }
                    });
            }
            ui.add_space(14.0);
            switch(ui, &mut self.trial, "Essai sans copie");
            help(
                ui,
                "SudSuite montre la liste des fichiers qu'il copierait, sans toucher à rien. \
                 Conseillé la première fois.",
            );
        });
    }

    fn summary(&self) -> Result<String, String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        if self.paths.iter().any(Option::is_none) {
            return Err("Choisissez les deux dossiers, ou déposez-les ici.".into());
        }
        let rhythm = if self.live {
            "en continu"
        } else {
            "une seule fois"
        };
        let trial = if self.trial {
            " C'est un essai : rien ne sera modifié."
        } else {
            ""
        };
        Ok(format!("{}, {rhythm}.{trial}", self.direction()))
    }

    fn edit(&mut self, ui: &mut Ui) {
        let action = match (self.trial, self.live) {
            (true, _) => "Lancer l'essai",
            (_, true) => "Démarrer",
            _ => "Synchroniser",
        };
        if foot(ui, self.summary(), action) {
            self.launch();
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let spot = |color, title| Spot {
                shape: shape::FOLDER,
                color,
                title,
                detail: "Déposez-le ici, ou",
            };
            let spots = [
                spot(GREEN, "Premier dossier"),
                spot(ORANGE, "Second dossier"),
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
            if let Some(notice) = &self.notice {
                ui.colored_label(theme::ALERT, notice);
            }
            ui.add_space(16.0);
            facts(ui, self.consequences());
            ui.add_space(18.0);
            self.options(ui);
        });
    }
}

impl Screen for Folders {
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
        let detail = match &self.transfer {
            None => "Pour garder le même contenu à deux endroits.".into(),
            Some(_) => {
                let [left, right] = self.names();
                match self.source {
                    None => format!("{left} et {right}, dans les deux sens."),
                    Some(_) => format!("{}.", self.direction()),
                }
            }
        };
        let leave = heading(ui, self.place, self.name, &detail, running);
        match &mut self.transfer {
            None => self.edit(ui),
            Some(transfer) => match transfer.show(ui) {
                None => {}
                Some(Wish::Edit) => {
                    self.transfer = None;
                    self.check();
                }
                Some(Wish::Real) => {
                    self.transfer = None;
                    self.trial = false;
                    self.launch();
                }
            },
        }
        leave
    }
}

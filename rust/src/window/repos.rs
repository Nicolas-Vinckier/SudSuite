//! Écran « Mettre à jour ses dépôts Git » : la liste, puis le passage.

use std::path::{Path, PathBuf};

use eframe::egui::{
    vec2, Align, ComboBox, Context, Label, Layout, Margin, RichText, Role, ScrollArea, Sense,
    Stroke, TextEdit, Ui, WidgetInfo,
};

use super::parts::{foot, help, icon, segments, shape};
use super::theme::{self, button, colors, link, name, strong};
use super::tool::{Job, Words};
use super::transfer::{heading, pick};
use super::Screen;
use crate::git::repos::{is_git_repo, scan_parent, update, Config, MINIMUM_INTERVAL};

const INTERVALS: [(u64, &str); 5] = [
    (60, "toutes les minutes"),
    (300, "toutes les 5 minutes"),
    (900, "toutes les 15 minutes"),
    (1800, "toutes les 30 minutes"),
    (3600, "toutes les heures"),
];

const WORDS: Words = Words {
    done: ("Mis à jour", "mis à jour"),
    skipped: ("Déjà à jour", "déjà à jour"),
    kept: ("Gardé", "gardés"),
    failed: ("À revoir", "à revoir"),
};

pub struct Repos {
    place: &'static str,
    name: &'static str,
    /// Liste enregistrée, ou ce qui empêche de la lire.
    config: Result<Config, String>,
    live: bool,
    notice: Option<(String, bool)>,
    job: Option<Job>,
}

impl Repos {
    pub fn new(place: &'static str, name: &'static str, waiting: Vec<PathBuf>) -> Self {
        let mut tool = Repos {
            place,
            name,
            config: Config::load().map_err(|error| error.to_string()),
            live: false,
            notice: None,
            job: None,
        };
        for path in waiting {
            tool.add(&path);
        }
        tool
    }

    /// Ajoute un dépôt, ou tous ceux que contient le dossier.
    fn add(&mut self, path: &Path) {
        let Ok(config) = &mut self.config else {
            return;
        };
        if is_git_repo(path) {
            let path = path.to_string_lossy();
            let known = config.repos.iter().any(|repo| repo.path == path);
            if !known {
                config.add_or_update(&path, "");
                config.save();
            }
            self.notice = known.then(|| ("Ce dépôt est déjà dans la liste.".into(), false));
            return;
        }
        let before = config.repos.len();
        self.notice = Some(match scan_parent(&mut config.repos, path) {
            Err(error) => (format!("Dossier illisible : {error}"), true),
            Ok(scan) if scan.found == 0 => {
                config.repos.truncate(before);
                let text = "Aucun dépôt Git dans ce dossier, ni juste en dessous.";
                (text.into(), true)
            }
            Ok(scan) => {
                config.save();
                let mut text = format!("Dépôts trouvés : {}, ajoutés : {}", scan.found, scan.added);
                if scan.removed > 0 {
                    text += &format!(", retirés car disparus : {}", scan.removed);
                }
                (text + ".", false)
            }
        });
    }

    fn list(ui: &mut Ui, config: &mut Config) {
        let mut removed = None;
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, repo) in config.repos.iter_mut().enumerate() {
            let size = vec2(ui.available_width(), 58.0);
            let layout = Layout::right_to_left(Align::Center);
            let response = ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.set_height(58.0);
                ui.spacing_mut().item_spacing.x = 12.0;
                let title = name(Path::new(&repo.path));
                ui.add_space(6.0);
                if link(ui, "Retirer", &format!("Retirer {title}")).clicked() {
                    removed = Some(index);
                }
                theme::typing(ui);
                let branch = ui.add(
                    TextEdit::singleline(&mut repo.branch)
                        .hint_text(RichText::new("automatique").color(colors().grey))
                        .background_color(colors().surface)
                        .margin(Margin::symmetric(10, 8))
                        .desired_width(130.0),
                );
                branch.widget_info(|| {
                    WidgetInfo::labeled(Role::TextInput, true, format!("Branche de {title}"))
                });
                changed |= branch.lost_focus();
                ui.label(RichText::new("Branche").size(14.0).color(colors().grey));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let present = is_git_repo(Path::new(&repo.path));
                    let color = if present {
                        colors().sea
                    } else {
                        colors().alert
                    };
                    icon(ui, shape::BRANCH, 26.0, color);
                    ui.vertical(|ui| {
                        ui.add_space(9.0);
                        ui.spacing_mut().interact_size.y = 0.0;
                        ui.add(Label::new(strong(title, 15.0)).truncate());
                        let detail = if present {
                            RichText::new(&repo.path).color(colors().grey)
                        } else {
                            RichText::new(format!("Introuvable : {}", repo.path))
                                .color(colors().alert)
                        };
                        ui.add(Label::new(detail.size(13.0)).truncate());
                    });
                });
            });
            let rect = response.response.rect;
            let line = Stroke::new(1.0, colors().faint);
            ui.painter().hline(rect.x_range(), rect.bottom(), line);
        }
        if let Some(index) = removed {
            config.repos.remove(index);
        }
        if changed || removed.is_some() {
            for repo in &mut config.repos {
                repo.branch = repo.branch.trim().into();
            }
            config.save();
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        let Ok(config) = &mut self.config else {
            return;
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let options = [(false, "Une fois", None), (true, "En continu", None)];
            segments(ui, &mut self.live, &options);
            help(
                ui,
                "« En continu » recommence à intervalle régulier, jusqu'à ce que vous l'arrêtiez.",
            );
            if self.live {
                let known = INTERVALS.iter().find(|(time, _)| *time == config.interval);
                let other = format!("toutes les {} secondes", config.interval);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = colors().surface;
                let before = config.interval;
                ComboBox::from_id_salt("intervalle")
                    .selected_text(known.map_or(&*other, |(_, text)| text))
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for (time, text) in INTERVALS {
                            theme::option(ui, &mut config.interval, time, text);
                        }
                    });
                if config.interval != before {
                    config.save();
                }
            }
        });
    }

    fn edit(&mut self, ui: &mut Ui) {
        let config = match &mut self.config {
            Ok(config) => config,
            Err(error) => {
                ui.colored_label(colors().alert, &*error);
                return;
            }
        };
        let summary = match config.repos.len() {
            0 => Err("Ajoutez au moins un dépôt.".into()),
            count => Ok(format!(
                "{count} {} et envoyés, {}. Votre travail en cours est mis de côté puis remis.",
                if count > 1 {
                    "dépôts récupérés"
                } else {
                    "dépôt : changements récupérés"
                },
                if self.live {
                    "en continu"
                } else {
                    "une seule fois"
                }
            )),
        };
        if foot(ui, summary, "Mettre à jour") {
            config.interval = config.interval.max(MINIMUM_INTERVAL);
            config.save();
            let live = self.live;
            let run = move || update(live).map(|()| 0);
            self.job = Some(Job::start(WORDS, Vec::new(), run).live(live).in_place());
            return;
        }
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let first = config.repos.is_empty();
            if button(ui, "Ajouter un dossier", first, vec2(180.0, 44.0)).clicked() {
                picked = pick(None);
            }
            help(
                ui,
                "Choisissez un dépôt, ou le dossier qui les contient tous : SudSuite les trouve. \
                 Vous pouvez aussi les déposer ici.",
            );
            ui.add_space(12.0);
            ui.label(RichText::new("Branche").color(colors().grey));
            help(
                ui,
                "La version du projet à tenir à jour, souvent main. Laissez vide pour que \
                 SudSuite la trouve.",
            );
        });
        if let Some(path) = picked {
            self.add(&path);
        }
        if let Some((text, serious)) = &self.notice {
            ui.colored_label(
                if *serious {
                    colors().alert
                } else {
                    colors().sea
                },
                text,
            );
        }
        ui.add_space(8.0);
        self.options(ui);
        ui.add_space(8.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let Ok(config) = &mut self.config else {
                return;
            };
            if config.repos.is_empty() {
                let size = vec2(ui.available_width(), 160.0);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let hovered = theme::is_dropping(ui);
                super::form::dashed(ui, rect, if hovered { colors().sea } else { colors().edge });
                ui.painter().text(
                    rect.center(),
                    eframe::egui::Align2::CENTER_CENTER,
                    "Déposez vos dépôts, ou le dossier qui les contient",
                    theme::strong_font(17.0),
                    colors().grey,
                );
            } else {
                Self::list(ui, config);
            }
        });
    }
}

impl Screen for Repos {
    fn is_running(&self) -> bool {
        self.job.as_ref().is_some_and(Job::is_running)
    }

    fn update(&mut self, ctx: &Context) {
        if self.job.is_none() {
            for path in theme::dropped(ctx) {
                self.add(&path);
            }
        }
    }

    fn show(&mut self, ui: &mut Ui) -> bool {
        let running = self.is_running();
        let detail = "Récupère et envoie les changements de tous vos projets d'un coup.";
        let leave = heading(ui, self.place, self.name, detail, running);
        match &mut self.job {
            None => self.edit(ui),
            Some(job) => {
                if job.show(ui) {
                    self.job = None;
                }
            }
        }
        leave
    }
}

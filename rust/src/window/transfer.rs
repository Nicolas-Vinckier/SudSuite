//! Avancement et bilan d'une copie entre deux dossiers.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui::{vec2, Align, Color32, Layout, RichText, Spinner, Ui};

use super::parts::{figure, files, shape};
use super::report::{bottom, framed, sorted_table, stop_bar, table, verdict, watching, Name};
use super::theme::{self, bar, button, colors, strong};
use crate::core::format::{format_duration, format_size_short};
use crate::core::process::open_folder;
use crate::core::stage::{self, Way, Work};

/// Ce qui est lancé, et les mots pour en parler.
pub struct Plan {
    pub run: Arc<dyn Fn() -> io::Result<()> + Send + Sync>,
    /// « vers « Photos » », selon le sens.
    pub to_right: String,
    pub to_left: String,
    /// Rien n'est modifié.
    pub trial: bool,
    /// Jusqu'à l'arrêt.
    pub live: bool,
    /// Dossier à ouvrir à la fin.
    pub result: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    /// Revenir aux réglages, gardés tels quels.
    Edit,
    /// Refaire pour de vrai ce qui vient d'être essayé.
    Real,
}

pub struct Transfer {
    plan: Plan,
    thread: Option<JoinHandle<()>>,
    started: Instant,
    seconds: Option<f64>,
    stopped: bool,
}

impl Transfer {
    pub fn start(plan: Plan) -> Self {
        let mut transfer = Transfer {
            plan,
            thread: None,
            started: Instant::now(),
            seconds: None,
            stopped: false,
        };
        transfer.launch();
        transfer
    }

    fn launch(&mut self) {
        let run = self.plan.run.clone();
        self.started = Instant::now();
        self.seconds = None;
        self.stopped = false;
        self.thread = Some(stage::start(Vec::new(), move || {
            run().inspect_err(stage::failure)?;
            Ok(0)
        }));
    }

    pub fn is_running(&self) -> bool {
        self.thread.is_some() && stage::state().finished.is_none()
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Wish> {
        self.stopped |= stage::is_stopping();
        let (mut wish, mut again) = (None, false);
        {
            let state = stage::state();
            let empty = Work::default();
            let work = state.work.as_ref().unwrap_or(&empty);
            if state.finished.is_some() {
                self.seconds
                    .get_or_insert_with(|| self.started.elapsed().as_secs_f64());
                // Une panne du programme n'est décrite que dans les messages.
                let crash = state.finished != Some(0) && work.failure.is_none();
                let crash = crash.then(|| state.items.iter().rev().find_map(stage::Item::text));
                self.report(ui, work, crash.flatten(), &mut wish, &mut again);
            } else {
                self.running(ui, work);
            }
        }
        if again {
            self.launch();
        }
        wish
    }

    fn running(&self, ui: &mut Ui, work: &Work) {
        stop_bar(
            ui,
            if self.plan.live {
                "Laissez SudSuite ouvert pour continuer."
            } else {
                "Si vous arrêtez, les fichiers déjà copiés sont gardés."
            },
        );
        let resting = work.next.is_some() || self.plan.live && work.done >= work.total;
        framed(ui, |ui| {
            if work.started.is_none() {
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(22.0).color(colors().sea));
                    ui.label(strong("Comparaison des deux dossiers...", 17.0));
                });
            } else if resting {
                watching(ui, work, "Chaque changement est recopié.");
            } else {
                advance(ui, work, self.plan.trial);
            }
        });
        ui.add_space(14.0);
        self.figures(ui, work);
        if self.plan.live && !work.deeds.is_empty() {
            ui.add_space(14.0);
            // Les derniers changements d'abord.
            let count = work.deeds.len();
            table(
                ui,
                count,
                |row| &work.deeds[count - 1 - row],
                |way| self.name(way),
            );
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    fn figures(&self, ui: &mut Ui, work: &Work) {
        let removed = work.count(Way::RemovedLeft) + work.count(Way::RemovedRight);
        let (right, left) = (work.count(Way::Right), work.count(Way::Left));
        let failed = work.count(Way::Failed);
        let mut figures = Vec::new();
        if !self.plan.to_right.is_empty() {
            figures.push((right, self.plan.to_right.as_str(), false));
        }
        if !self.plan.to_left.is_empty() {
            figures.push((left, self.plan.to_left.as_str(), false));
        }
        for (value, text) in [
            (removed, "supprimés"),
            (work.count(Way::Kept), "en double, modifiés des deux côtés"),
            (work.same, "déjà identiques"),
        ] {
            if value > 0 {
                figures.push((value, text, false));
            }
        }
        figures.push((failed, "à revoir", failed > 0));
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.columns(figures.len(), |columns| {
            for (ui, (value, text, serious)) in columns.iter_mut().zip(figures) {
                figure(ui, value, text, serious);
            }
        });
    }

    fn report(
        &self,
        ui: &mut Ui,
        work: &Work,
        crash: Option<String>,
        wish: &mut Option<Wish>,
        again: &mut bool,
    ) {
        let failure = work.failure.clone().or(crash);
        bottom(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let size = vec2(0.0, 46.0);
                let real = self.plan.trial && failure.is_none() && work.changes() > 0;
                if real && button(ui, "Copier pour de vrai", true, size).clicked() {
                    *wish = Some(Wish::Real);
                }
                let retry = failure.is_some() || work.count(Way::Failed) > 0;
                if !real && button(ui, "Recommencer", retry, size).clicked() {
                    *again = true;
                }
                if !self.plan.trial && button(ui, "Ouvrir le dossier", !retry, size).clicked() {
                    let _ = open_folder(&self.plan.result);
                }
                if button(ui, "Modifier les réglages", false, size).clicked() {
                    *wish = Some(Wish::Edit);
                }
            });
        });
        let (heading, detail, mark, color) = self.conclusion(work, failure);
        verdict(ui, &heading, &detail, mark, color);
        if work.started.is_none() {
            return;
        }
        ui.add_space(14.0);
        self.figures(ui, work);
        if !work.deeds.is_empty() {
            ui.add_space(14.0);
            sorted_table(ui, &work.deeds, |way| self.name(way));
        }
    }

    fn conclusion(
        &self,
        work: &Work,
        failure: Option<String>,
    ) -> (String, String, &'static str, Color32) {
        let time = format_duration(self.seconds.unwrap_or_default());
        let (changes, failed) = (work.changes(), work.count(Way::Failed));
        let good = |heading: &str, detail| (heading.into(), detail, shape::CHECK, colors().sea);
        if let Some(failure) = failure {
            return (
                "Impossible de terminer".into(),
                failure,
                shape::WARNING,
                colors().alert,
            );
        }
        let treated = if changes > 1 { "traités" } else { "traité" };
        let treated = format!("{} {treated} en {time}.", files(changes));
        if self.stopped {
            if self.plan.live {
                return good("Surveillance arrêtée", treated);
            }
            let detail = format!(
                "{} sur {}. Le reste n'a pas été touché.",
                work.done,
                files(work.total)
            );
            return (
                "Arrêté avant la fin".into(),
                detail,
                shape::WARNING,
                colors().amber,
            );
        }
        if failed > 0 {
            let heading = format!("Terminé, sauf pour {}", files(failed));
            return (heading, treated, shape::WARNING, colors().amber);
        }
        if changes == 0 {
            let detail = match work.same {
                0 => "Aucun fichier à copier dans ces dossiers.".into(),
                1 => "Le fichier est déjà identique.".into(),
                same => format!("Les {} sont déjà identiques.", files(same)),
            };
            return good("Rien à copier", detail);
        }
        if self.plan.trial {
            let verb = if changes > 1 { "seraient" } else { "serait" };
            let plural = if changes > 1 { "s" } else { "" };
            let detail = format!("{} {verb} copié{plural}.", files(changes));
            return good("Essai terminé, rien n'a été modifié", detail);
        }
        good("C'est fait", treated)
    }

    fn name(&self, way: Way) -> Name<'_> {
        match way {
            Way::Right => (shape::RIGHT, &self.plan.to_right, colors().sea),
            Way::Left => (shape::LEFT, &self.plan.to_left, colors().blue),
            Way::RemovedLeft | Way::RemovedRight => (shape::BIN, "Supprimé", colors().amber),
            Way::Kept => (shape::BOTH, "Les deux gardés", colors().amber),
            // Une copie entre deux dossiers n'annonce que les autres.
            Way::Done | Way::Skipped => (shape::CHECK, "Traité", colors().sea),
            Way::Failed => (shape::WARNING, "À revoir", colors().alert),
        }
    }
}

fn advance(ui: &mut Ui, work: &Work, trial: bool) {
    let by_size = work.bytes > 0;
    let ratio = if by_size {
        work.copied as f64 / work.bytes as f64
    } else {
        work.done as f64 / work.total.max(1) as f64
    };
    let ratio = ratio.clamp(0.0, 1.0);
    let elapsed = work
        .started
        .map_or(0.0, |start| start.elapsed().as_secs_f64());
    ui.label(strong(format!("{:.0} %", (ratio * 100.0).floor()), 40.0));
    ui.horizontal(|ui| {
        ui.set_height(22.0);
        let verb = if trial { "examinés" } else { "traités" };
        let mut text = format!("{} {verb} sur {}", work.done, files(work.total));
        if by_size && !trial {
            text += &format!(", soit {}", format_size_short(work.bytes));
        }
        ui.label(RichText::new(text).color(colors().grey));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Trop tôt, l'estimation serait fausse.
            if ratio > 0.02 && elapsed > 2.0 {
                let left = elapsed * (1.0 - ratio) / ratio;
                ui.label(strong(
                    format!("Encore {} environ", format_duration(left)),
                    15.0,
                ));
            }
        });
    });
    bar(
        ui,
        ratio as f32,
        vec2(ui.available_width(), 14.0),
        colors().sea,
    );
    let current = RichText::new(work.current.replace('/', "\\")).color(colors().grey);
    ui.horizontal(|ui| {
        // Un gros fichier fige le pourcentage : l'activité reste visible.
        ui.add(Spinner::new().size(16.0).color(colors().sea));
        ui.add(eframe::egui::Label::new(current).truncate());
    });
}

impl Drop for Transfer {
    fn drop(&mut self) {
        // Un transfert en cours est arrêté proprement avant de disparaître.
        if self.is_running() {
            stage::stop();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Choix d'un dossier, en partant de celui déjà choisi.
pub fn pick(current: Option<&PathBuf>) -> Option<PathBuf> {
    let mut picker = rfd::FileDialog::new();
    if let Some(folder) = current {
        picker = picker.set_directory(folder);
    }
    picker.pick_folder()
}

/// Titre commun aux deux outils.
pub fn heading(ui: &mut Ui, place: &str, name: &str, detail: &str, running: bool) -> bool {
    let leave = ui
        .add_enabled_ui(!running, |ui| theme::back(ui, place).clicked())
        .inner;
    theme::title(ui, name, detail);
    ui.add_space(14.0);
    leave
}

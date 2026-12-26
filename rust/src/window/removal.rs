//! Désinstallation demandée depuis les paramètres de Windows.

use std::path::PathBuf;
use std::process::ExitCode;

use eframe::egui::{self, vec2, Frame, Margin, RichText, Ui, ViewportCommand};

use super::theme::{self, button, choices, colors, strong, title};
use crate::core::{desktop, install};

struct Removal {
    everything: bool,
    has_key: bool,
    commands: Vec<&'static str>,
    /// Fichiers de l'utilisateur gardés dans tous les cas.
    set_aside: Option<PathBuf>,
    result: Option<Result<(), String>>,
}

pub fn run() -> ExitCode {
    let viewport = super::viewport([580.0, 560.0]).with_resizable(false);
    super::show(viewport, |_| Removal {
        everything: false,
        has_key: install::has_key(),
        commands: install::installed_commands(),
        set_aside: install::set_aside(),
        result: None,
    })
}

impl Removal {
    fn ask(&mut self, ui: &mut Ui) {
        title(
            ui,
            "Désinstaller SudSuite ?",
            "Vos fichiers et vos résultats ne sont pas touchés.",
        );
        ui.add_space(18.0);
        choices(ui, |ui| {
            ui.checkbox(&mut self.everything, strong("Tout supprimer", 16.0))
        });
        let mut erased = vec!["vos réglages".to_string()];
        if self.has_key {
            erased.push("votre clé de chiffrement".into());
        }
        if !self.commands.is_empty() {
            erased.push(format!(
                "les commandes du terminal ({})",
                self.commands.join(", ")
            ));
        }
        let detail = format!("Efface aussi : {}.", erased.join(", "));
        ui.label(RichText::new(detail).color(colors().grey));
        if self.everything && self.has_key {
            ui.add_space(8.0);
            ui.label(
                strong(
                    "Sans votre clé, les fichiers chiffrés avec elle seront illisibles, \
                     définitivement.",
                    15.0,
                )
                .color(colors().alert),
            );
        }
        if let Some(folder) = self.set_aside.as_ref().filter(|_| self.everything) {
            ui.add_space(8.0);
            ui.label(format!(
                "Les fichiers mis de côté par vos synchronisations restent dans {}.",
                folder.display()
            ));
        }
        if let Some(Err(error)) = &self.result {
            ui.add_space(8.0);
            let text = format!("La désinstallation a échoué : {error}");
            ui.label(RichText::new(text).color(colors().alert));
        }
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if button(ui, "Désinstaller", true, vec2(160.0, 48.0)).clicked() {
                let result = desktop::uninstall(self.everything);
                self.result = Some(result.map(drop).map_err(|error| error.to_string()));
            }
            if button(ui, "Annuler", false, vec2(0.0, 48.0)).clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for Removal {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        theme::follow(ui.ctx());
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(colors().surface)
                    .inner_margin(Margin::symmetric(32, 26)),
            )
            .show(ui, |ui| {
                theme::logo(ui, 72.0);
                ui.add_space(6.0);
                if !matches!(self.result, Some(Ok(()))) {
                    self.ask(ui);
                    return;
                }
                title(
                    ui,
                    "SudSuite est désinstallé",
                    "Vous pouvez fermer cette fenêtre.",
                );
                ui.add_space(20.0);
                let closed = ui.horizontal(|ui| button(ui, "Fermer", true, vec2(140.0, 48.0)));
                if closed.inner.clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        colors().surface.to_normalized_gamma_f32()
    }
}

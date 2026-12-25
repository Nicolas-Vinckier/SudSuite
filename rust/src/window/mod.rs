//! Version fenêtre de SudSuite.

mod compress;
mod theme;

use std::process::ExitCode;

use eframe::egui::{self, vec2, Align2, Color32, CornerRadius, Frame, Margin, Panel, Sense, Ui};

use compress::Compress;
use theme::Icon;

struct App {
    compress: Compress,
    /// La fenêtre se ferme dès que le lot en cours s'est arrêté.
    closing: bool,
}

pub fn run() -> ExitCode {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SudSuite")
            .with_icon(theme::app_icon())
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([860.0, 600.0])
            .with_drag_and_drop(true),
        centered: true,
        ..Default::default()
    };
    // Des fichiers déposés sur l'icône du programme arrivent en arguments.
    let paths = std::env::args_os().skip(1).map(Into::into).collect();
    let result = eframe::run_native(
        "SudSuite",
        options,
        Box::new(|context| {
            theme::install(&context.egui_ctx);
            Ok(Box::new(App {
                compress: Compress::new(&context.egui_ctx, paths),
                closing: false,
            }))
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.compress.update(&ctx);
        if ctx.input(|input| input.viewport().close_requested()) && self.compress.is_running() {
            // Fermer maintenant couperait l'écriture des images en cours.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.compress.stop();
            self.closing = true;
        }
        if self.closing && !self.compress.is_running() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        Panel::left("navigation")
            .exact_size(224.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::GROUND)
                    .inner_margin(Margin::symmetric(12, 18)),
            )
            .show(ui, navigation);
        let corner = CornerRadius {
            nw: 14,
            ..CornerRadius::ZERO
        };
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::GROUND))
            .show(ui, |ui| {
                Frame::new()
                    .fill(theme::WHITE)
                    .corner_radius(corner)
                    .inner_margin(Margin::symmetric(32, 26))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.compress.show(ui);
                    });
            });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::GROUND.to_normalized_gamma_f32()
    }
}

/// Catégories de la suite. Seules les images sont disponibles dans cet essai.
fn navigation(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(theme::strong("SudSuite", 22.0).color(theme::SEA));
    });
    ui.add_space(12.0);
    ui.spacing_mut().item_spacing.y = 4.0;
    for (icon, name, color) in Icon::ALL {
        let available = icon == Icon::Images;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        if available {
            ui.painter().rect_filled(rect, 8, theme::SELECTED);
        } else {
            response.on_hover_text("Pas encore disponible dans cet essai");
        }
        let fade = |color: Color32| {
            if available {
                color
            } else {
                color.gamma_multiply(0.55)
            }
        };
        icon.paint(ui, rect.left_center() + vec2(23.0, 0.0), 22.0, fade(color));
        let font = if available {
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
    }
}

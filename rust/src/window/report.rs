//! Morceaux communs aux avancements et aux bilans.

use std::time::{Duration, Instant};

use eframe::egui::{
    vec2, Align, Color32, FontId, Frame, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui,
};

use super::parts::{cell, icon, paint, shape};
use super::theme::{button, colors, strong, strong_font};
use crate::core::format::format_duration;
use crate::core::stage::{self, Deed, Way, Work};

const ROW: f32 = 36.0;

/// Tracé, nom et couleur d'un résultat.
pub type Name<'a> = (&'static str, &'a str, Color32);

/// Bandeau du bas, toujours visible.
pub fn bottom(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Panel::bottom("suite")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            top: 12,
            ..Margin::ZERO
        }))
        .show(ui, add);
}

pub fn stop_bar(ui: &mut Ui, text: &str) {
    let stopping = stage::is_stopping();
    bottom(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.set_height(46.0);
            ui.add_enabled_ui(!stopping, |ui| {
                if button(ui, "Arrêter", false, vec2(120.0, 46.0)).clicked() {
                    stage::stop();
                }
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let text = if stopping {
                    "Arrêt après l'élément en cours..."
                } else {
                    text
                };
                ui.label(RichText::new(text).size(14.0).color(colors().grey));
            });
        });
    });
}

pub fn framed(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .stroke(Stroke::new(1.0, colors().faint))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(24, 20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// Conclusion : une pastille, un titre et son explication.
pub fn verdict(ui: &mut Ui, heading: &str, detail: &str, mark: &'static str, color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 24.0, color);
        paint(ui, mark, rect.center(), 28.0, colors().on);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(strong(heading, 20.0));
            ui.label(RichText::new(detail).color(colors().grey));
        });
    });
}

/// Les échecs d'abord : ce sont eux qui demandent une action.
pub fn sorted_table<'a>(ui: &mut Ui, deeds: &'a [Deed], name: impl Fn(Way) -> Name<'a>) {
    let (failed, others): (Vec<&Deed>, Vec<&Deed>) =
        deeds.iter().partition(|deed| deed.way == Way::Failed);
    let count = failed.len();
    let deed = |row: usize| match row.checked_sub(count) {
        Some(row) => others[row],
        None => failed[row],
    };
    table(ui, deeds.len(), deed, name);
}

/// Tableau des fichiers ; `name` donne le tracé, le nom et la couleur d'un résultat.
pub fn table<'a>(
    ui: &mut Ui,
    count: usize,
    deed: impl Fn(usize) -> &'a Deed,
    name: impl Fn(Way) -> Name<'a>,
) {
    let split = |rect: Rect| {
        let rect = rect.shrink2(vec2(14.0, 0.0));
        let (first, last) = (rect.width() * 0.32, rect.width() * 0.38);
        let (first, rest) = rect.split_left_right_at_x(rect.left() + first);
        let (middle, last) = rest.split_left_right_at_x(rest.right() - last);
        let gap = |mut rect: Rect| {
            rect.set_right(rect.right() - 12.0);
            rect
        };
        (gap(first), gap(middle), last)
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 8, colors().ground);
    let (first, middle, last) = split(rect);
    for (rect, text) in [
        (first, "Résultat"),
        (middle, "Fichier"),
        (last, "Explication"),
    ] {
        cell(ui, rect, text, strong_font(13.0), colors().grey);
    }
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, ROW, count, |ui, rows| {
            for row in rows {
                let deed = deed(row);
                let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
                let line = Stroke::new(1.0, colors().faint);
                ui.painter().hline(rect.x_range(), rect.bottom(), line);
                let (first, middle, last) = split(rect);
                let (mark, text, color) = name(deed.way);
                paint(ui, mark, first.left_center() + vec2(9.0, 0.0), 18.0, color);
                let name = first.with_min_x(first.left() + 28.0);
                cell(ui, name, text, strong_font(14.0), color);
                let plain = FontId::proportional(14.0);
                cell(
                    ui,
                    middle,
                    &deed.path.replace('/', "\\"),
                    plain.clone(),
                    colors().ink,
                );
                cell(ui, last, &deed.note, plain, colors().grey);
            }
        });
}

/// Entre deux passages, en continu.
pub fn watching(ui: &mut Ui, work: &Work, detail: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        icon(ui, shape::LOOP, 34.0, colors().sea);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(strong("Surveillance en cours", 20.0));
            let wait = work
                .next
                .map(|next| next.saturating_duration_since(Instant::now()));
            let text = match wait {
                Some(wait) if wait > Duration::from_secs(3) => format!(
                    "Prochaine vérification dans {}.",
                    format_duration(wait.as_secs_f64())
                ),
                _ => detail.into(),
            };
            ui.label(RichText::new(text).color(colors().grey));
        });
    });
}

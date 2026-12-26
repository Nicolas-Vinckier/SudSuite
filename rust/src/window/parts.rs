//! Éléments communs aux outils : infobulles, choix, dossiers et schéma.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, CursorIcon, FontId, Frame,
    Layout, Margin, Panel, Popup, PopupKind, Pos2, Rect, RectAlign, Response, RichText, Role,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo,
};

use super::theme::{self, button, colors, focus, link, name, strong, strong_font};
use crate::media::image::draw_svg;

/// Tracés dans un carré de 24 unités.
pub mod shape {
    pub const BOTH: &str = "M3 8h18l-4-4M21 16H3l4 4";
    pub const RIGHT: &str = "M3 12h18M15 6l6 6-6 6";
    pub const LEFT: &str = "M21 12H3M9 6l-6 6 6 6";
    pub const FOLDER: &str = "M3 6h6l2 2h10v11H3z";
    pub const FILE: &str = "M6 3h8l4 4v14H6zM14 3v4h4";
    pub const IMAGE: &str = "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4";
    pub const CALENDAR: &str = "M4 6h16v14H4zM4 10h16M8 3v4M16 3v4";
    pub const PEN: &str = "M4 20l1-5L16 4l4 4L9 19zM13 7l4 4";
    pub const SHRINK: &str = "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5";
    pub const RESIZE: &str = "M4 9V4h5M20 15v5h-5M4 4l7 7M20 20l-7-7";
    pub const WAND: &str = "M4 20L15 9M17 3v4M15 5h4M20 11v3M18.5 12.5h3M9 4v3M7.5 5.5h3";
    pub const CUTOUT: &str =
        "M3 7V3h4M17 3h4v4M12 6a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM5 21c0-4 3-6 7-6s7 2 7 6z";
    pub const QR: &str = "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h2v2M20 14v6h-4M14 20v-1";
    pub const PAGES: &str = "M8 3h8l4 4v10H8zM4 7v14h12";
    pub const GRID: &str = "M4 5h16v14H4zM4 10h16M4 14.5h16M10 5v14";
    pub const TEXT: &str = "M4 7V4h3M17 4h3v3M20 17v3h-3M7 20H4v-3M8 9h8M12 9v7";
    pub const DOCUMENT: &str = "M6 3h8l4 4v14H6zM9 12h6M9 16h6";
    pub const ARCHIVE: &str = "M4 4h16v5H4zM5.5 9v11h13V9M10 13h4";
    pub const CHART: &str = "M5 20v-8h3v8zM10.5 20V4h3v16zM16 20v-5h3v5z";
    pub const COPIES: &str = "M8 8h12v12H8zM4 16V4h12";
    pub const BRANCH: &str =
        "M6 8v8M6 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM6 16a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM17 6a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM17 10c0 5-10 2-11 6";
    pub const LOCK: &str = "M5 11h14v10H5zM8 11V8a4 4 0 0 1 8 0v3M12 15v2";
    pub const UNLOCK: &str = "M5 11h14v10H5zM8 11V8a4 4 0 0 1 7.5-2M12 15v2";
    pub const LOOP: &str = "M4 12a8 8 0 0 1 14-5l2 2M20 4v5h-5M20 12a8 8 0 0 1-14 5l-2-2M4 20v-5h5";
    pub const CLOUD: &str = "M7 19a5 5 0 0 1-.5-10A6 6 0 0 1 18 10a4.5 4.5 0 0 1 0 9z";
    pub const COMPUTER: &str = "M3 5h18v11H3zM9 20h6M12 16v4";
    pub const KEY: &str = "M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM11 12l8-8M16 7l3 3";
    pub const CHECK: &str = "M5 12l5 5 9-10";
    pub const EYE: &str =
        "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z";
    pub const PLUS: &str = "M12 5v14M5 12h14";
    pub const SHIELD: &str = "M12 3l8 3v6l-3 6-5 3-5-3-3-6V6z";
    pub const WARNING: &str = "M12 4l9 16H3zM12 10v4M12 17v.5";
    pub const SEARCH: &str = "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5L20 20";
    pub const CROSS: &str = "M6 6l12 12M18 6L6 18";
    pub const FILM: &str = "M4 5h16v14H4zM8 5v14M16 5v14M4 9.7h4M4 14.3h4M16 9.7h4M16 14.3h4";
    pub const PLAYER: &str = "M4 5h16v14H4zM10 9l5 3-5 3z";
    pub const NOTE: &str =
        "M9 18V6l10-2v12M6.5 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM16.5 13.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z";
    pub const BIN: &str = "M5 7h14M10 4h4M7 7l1 13h8l1-13M10 11v5M14 11v5";
}

fn picture(ctx: &Context, shape: &'static str, size: f32) -> TextureHandle {
    let pixels = (size * ctx.pixels_per_point()).round() as u32;
    let id = egui::Id::unique(("tracé", shape, pixels));
    if let Some(texture) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return texture;
    }
    // Un grand dessin garde un trait fin, sur un fond léger.
    let (width, fill) = if size > 40.0 { (1.4, 0.2) } else { (1.8, 0.0) };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" \
         fill=\"#fff\" fill-opacity=\"{fill}\" \
         stroke=\"#fff\" stroke-width=\"{width}\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\"><path d=\"{shape}\"/></svg>"
    );
    let image = draw_svg(svg.as_bytes(), None, (Some(pixels), None)).unwrap_or_default();
    let image = image.to_rgba8();
    let sides = [image.width() as usize, image.height() as usize];
    let image = ColorImage::from_rgba_unmultiplied(sides, image.as_raw());
    let texture = ctx.load_texture("tracé", image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

pub fn paint(ui: &Ui, shape: &'static str, center: Pos2, size: f32, color: Color32) {
    let texture = picture(ui.ctx(), shape, size);
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole, color);
}

pub fn icon(ui: &mut Ui, shape: &'static str, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, shape, rect.center(), size, color);
}

/// « ? » qui explique un choix, au survol, au clic ou au clavier.
pub fn help(ui: &mut Ui, text: &str) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Aide : {text}")));
    let shown = response.hovered() || response.has_focus();
    let (fill, color) = if shown {
        (colors().sea, colors().on)
    } else {
        (colors().surface, colors().sea)
    };
    let edge = Stroke::new(1.5, if shown { colors().sea } else { colors().edge });
    ui.painter().circle(rect.center(), 11.0, fill, edge);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "?",
        strong_font(13.0),
        color,
    );
    let frame = Frame::new()
        .fill(colors().ink)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 12));
    Popup::from_response(&response)
        .kind(PopupKind::Tooltip)
        .open(shown)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[
            RectAlign::BOTTOM_END,
            RectAlign::TOP_START,
            RectAlign::TOP_END,
        ])
        .gap(8.0)
        .frame(frame)
        .show(|ui| {
            ui.set_max_width(320.0);
            ui.label(RichText::new(text).size(14.0).color(colors().surface));
        });
    response.on_hover_cursor(CursorIcon::Help);
}

/// Choix côte à côte, dont un seul est actif.
pub fn segments<T: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str, Option<&'static str>)],
) -> bool {
    let before = *current;
    Frame::new()
        .fill(colors().ground)
        .corner_radius(10)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // Dans une petite fenêtre, les marges se resserrent.
                let measure = |text: &str| {
                    let font = strong_font(15.0);
                    ui.painter()
                        .layout_no_wrap(text.into(), font, colors().grey)
                        .size()
                        .x
                };
                let content = options.iter().map(|(_, text, shape)| {
                    measure(text) + if shape.is_some() { 30.0 } else { 4.0 }
                });
                let free = ui.available_width() - content.sum::<f32>();
                let margin = (free / (2 * options.len()) as f32).clamp(6.0, 16.0);
                for (value, text, shape) in options {
                    let on = *current == *value;
                    let color = if on { colors().sea } else { colors().grey };
                    let galley =
                        ui.painter()
                            .layout_no_wrap((*text).into(), strong_font(15.0), color);
                    let room = if shape.is_some() { 26.0 } else { 0.0 };
                    let size = vec2(galley.size().x + room + 2.0 * margin, 38.0);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    response
                        .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *text));
                    if on {
                        let edge = Stroke::new(1.0, colors().edge);
                        ui.painter()
                            .rect(rect, 7, colors().surface, edge, StrokeKind::Inside);
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 7, colors().panel);
                    }
                    let left = rect.left_center() + vec2(margin, 0.0);
                    if let Some(shape) = shape {
                        paint(ui, shape, left + vec2(9.0, 0.0), 18.0, color);
                    }
                    let text = left + vec2(room, -galley.size().y / 2.0);
                    ui.painter().galley(text, galley, color);
                    focus(ui, &response, 7);
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        *current = *value;
                    }
                }
            });
        });
    *current != before
}

pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.into(), strong_font(15.0), colors().ink);
    let size = vec2(68.0 + galley.size().x, 40.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, text));
    let track = Rect::from_center_size(rect.left_center() + vec2(28.0, 0.0), vec2(44.0, 24.0));
    let slide = ui.ctx().animate_bool(response.id, *on);
    let fill = if *on { colors().sea } else { colors().edge };
    ui.painter().rect_filled(track, 12, fill);
    let knob = track.left_center() + vec2(12.0 + 20.0 * slide, 0.0);
    ui.painter().circle_filled(knob, 9.0, colors().on);
    let place = rect.left_center() + vec2(60.0, -galley.size().y / 2.0);
    ui.painter().galley(place, galley, colors().ink);
    focus(ui, &response, 8);
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *on = !*on;
    }
}

/// Nom d'un dossier pour une phrase, coupé s'il est long.
pub fn quoted(path: &Path) -> String {
    let name = name(path);
    if name.chars().count() <= 24 {
        return format!("«\u{a0}{name}\u{a0}»");
    }
    format!(
        "«\u{a0}{}…\u{a0}»",
        name.chars().take(23).collect::<String>()
    )
}

/// Un des deux dossiers du schéma.
pub struct Spot {
    pub shape: &'static str,
    pub color: Color32,
    /// Ce qu'on y met, tant qu'il n'est pas choisi.
    pub title: &'static str,
    pub detail: &'static str,
}

const CARD: f32 = 176.0;

/// Panneau « dossier, action, dossier » ; renvoie le dossier à changer.
pub fn scheme(
    ui: &mut Ui,
    spots: [Spot; 2],
    paths: &[Option<PathBuf>; 2],
    middle: impl FnOnce(&mut Ui),
) -> Option<usize> {
    let size = vec2(ui.available_width(), CARD + 40.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 16, colors().panel);
    let inside = rect.shrink(20.0);
    let width = ((inside.width() - 190.0) / 2.0).min(240.0);
    let mut picked = None;
    let left = Rect::from_min_size(inside.min, vec2(width, CARD));
    let right = Rect::from_min_size(pos2(inside.right() - width, inside.top()), left.size());
    let [first, second] = spots;
    if place(ui, &first, paths[0].as_deref(), left) {
        picked = Some(0);
    }
    let center = Rect::from_min_max(
        pos2(left.right() + 6.0, left.top()),
        pos2(right.left() - 6.0, left.bottom()),
    );
    let layout = Layout::top_down(Align::Center);
    // Un enfant libre : le schéma a déjà réservé sa place.
    middle(&mut ui.new_child(UiBuilder::new().max_rect(center).layout(layout)));
    if place(ui, &second, paths[1].as_deref(), right) {
        picked = Some(1);
    }
    picked
}

fn place(ui: &mut Ui, spot: &Spot, path: Option<&Path>, rect: Rect) -> bool {
    let hovered = theme::is_dropping(ui) && path.is_none();
    let edge = match (hovered, path) {
        (true, _) => Stroke::new(2.0, colors().sea),
        (_, None) => Stroke::new(1.0, colors().edge),
        _ => Stroke::new(1.0, colors().faint),
    };
    ui.painter()
        .rect(rect, 14, colors().surface, edge, StrokeKind::Inside);
    let layout = Layout::top_down(Align::Center);
    let builder = UiBuilder::new().max_rect(rect.shrink(14.0)).layout(layout);
    let ui = &mut ui.new_child(builder);
    ui.spacing_mut().item_spacing.y = 2.0;
    let color = if path.is_some() {
        spot.color
    } else {
        colors().edge
    };
    icon(ui, spot.shape, 58.0, color);
    let title = path.map_or_else(|| spot.title.into(), name);
    ui.add(egui::Label::new(strong(title, 17.0)).truncate());
    let detail = path.map_or_else(|| spot.detail.into(), |path| path.display().to_string());
    let detail = RichText::new(detail).size(13.0).color(colors().grey);
    ui.add(egui::Label::new(detail).truncate());
    ui.add_space(4.0);
    match path {
        None => {
            let label = format!("Choisir : {}", spot.title);
            let clicked = button(ui, "Choisir", true, vec2(110.0, 36.0));
            clicked.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            clicked.clicked()
        }
        Some(path) => {
            ui.add_space(6.0);
            let label = format!("Changer : {}", name(path));
            link(ui, "Changer", &label).clicked()
        }
    }
}

/// Dossiers déposés : ils remplissent les places libres, dans l'ordre.
pub fn receive(paths: &mut [Option<PathBuf>; 2], dropped: Vec<PathBuf>) -> Result<(), String> {
    for path in dropped {
        if !path.is_dir() {
            return Err("Déposez un dossier, pas un fichier.".into());
        }
        let Some(free) = paths.iter_mut().find(|path| path.is_none()) else {
            return Err("Les deux dossiers sont choisis. « Changer » en remplace un.".into());
        };
        *free = Some(path);
    }
    Ok(())
}

pub struct Fact {
    pub shape: &'static str,
    pub title: &'static str,
    pub text: String,
    /// À ne pas manquer.
    pub serious: bool,
}

/// Ce qui va arriver aux fichiers, en trois colonnes.
pub fn facts(ui: &mut Ui, facts: [Fact; 3]) {
    ui.spacing_mut().item_spacing.x = 20.0;
    ui.columns(3, |columns| {
        for (ui, fact) in columns.iter_mut().zip(facts) {
            let color = if fact.serious {
                colors().alert
            } else {
                colors().sea
            };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                icon(ui, fact.shape, 24.0, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let title = strong(fact.title, 15.0);
                    ui.label(if fact.serious {
                        title.color(colors().alert)
                    } else {
                        title
                    });
                    ui.label(RichText::new(fact.text).size(14.0).color(colors().grey));
                });
            });
        }
    });
}

/// Bandeau du bas : ce qui va se passer, puis l'action. Vrai si elle est lancée.
pub fn foot(ui: &mut Ui, summary: Result<String, String>, action: &str) -> bool {
    let ready = summary.is_ok();
    let mut clicked = false;
    Panel::bottom("action")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            top: 12,
            ..Margin::ZERO
        }))
        .show(ui, |ui| {
            Frame::new()
                .fill(colors().panel)
                .corner_radius(12)
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let heading = if ready {
                        "Ce qui va se passer"
                    } else {
                        "Avant de commencer"
                    };
                    let (Ok(text) | Err(text)) = summary;
                    // La hauteur dépend du texte, donc de la place laissée par le bouton.
                    let measure = |text: &str, width: f32| {
                        let font = theme::strong_font(15.0);
                        ui.painter()
                            .layout(text.into(), font, colors().ink, width)
                            .size()
                    };
                    let space = (measure(action, f32::INFINITY).x + 36.0).max(150.0) + 24.0;
                    let content = 20.0 + measure(&text, ui.available_width() - space).y;
                    let size = vec2(ui.available_width(), content.max(46.0));
                    let layout = Layout::right_to_left(Align::Center);
                    ui.allocate_ui_with_layout(size, layout, |ui| {
                        ui.add_enabled_ui(ready, |ui| {
                            clicked = button(ui, action, true, vec2(150.0, 46.0)).clicked();
                        });
                        ui.add_space(16.0);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add_space((size.y - content) / 2.0);
                            ui.label(RichText::new(heading).size(14.0).color(colors().grey));
                            ui.label(strong(text, 15.0));
                        });
                    });
                });
        });
    clicked && ready
}

/// Chiffre et sa légende, sur un fond discret.
pub fn figure(ui: &mut Ui, value: usize, text: &str, serious: bool) {
    let (fill, color, faded) = if serious {
        (colors().alert_ground, colors().alert, colors().alert)
    } else {
        (colors().ground, colors().ink, colors().grey)
    };
    Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(strong(grouped(value), 26.0).color(color));
            let text = RichText::new(text).size(14.0).color(faded);
            ui.add(egui::Label::new(text).truncate());
        });
}

/// `12345` devient `12 345`.
pub fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{a0}');
        }
        text.push(digit);
    }
    text
}

/// `1 fichier`, `12 345 fichiers`.
pub fn files(count: usize) -> String {
    let plural = if count > 1 { "s" } else { "" };
    format!("{} fichier{plural}", grouped(count))
}

/// Cellule d'une ligne de tableau ; le texte entier s'affiche au survol.
pub fn cell(ui: &mut Ui, rect: Rect, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    let place = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(place, galley, color);
    let id = ui.scope_id().with((rect.left() as i32, rect.top() as i32));
    let response: Response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if cut {
        response.on_hover_text(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_et_dossiers_deposes() {
        assert_eq!(files(1), "1 fichier");
        assert_eq!(files(12_345), "12\u{a0}345 fichiers");
        assert_eq!(grouped(100), "100");
        assert_eq!(quoted(Path::new("a/Photos")), "«\u{a0}Photos\u{a0}»");
        let long = "x".repeat(40);
        assert_eq!(quoted(Path::new(&long)).chars().count(), 28);

        let folder = std::env::temp_dir();
        let mut paths = [None, None];
        assert!(receive(&mut paths, vec![folder.join("sudsuite_absent")]).is_err());
        receive(&mut paths, vec![folder.clone()]).unwrap();
        assert!(paths[0].is_some() && paths[1].is_none());
        receive(&mut paths, vec![folder.clone()]).unwrap();
        assert!(receive(&mut paths, vec![folder]).is_err());
    }
}

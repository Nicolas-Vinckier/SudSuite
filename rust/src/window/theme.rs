//! Couleurs, polices et éléments communs aux écrans de la fenêtre.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Context, CornerRadius, CursorIcon, FontData,
    FontDefinitions, FontFamily, FontId, Pos2, Rect, Response, RichText, Role, Sense, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
};

pub const INK: Color32 = Color32::from_rgb(22, 38, 43);
pub const GREY: Color32 = Color32::from_rgb(86, 103, 109);
pub const FAINT: Color32 = Color32::from_rgb(213, 222, 224);
pub const EDGE: Color32 = Color32::from_rgb(127, 166, 171);
pub const SEA: Color32 = Color32::from_rgb(11, 100, 112);
const SEA_DARK: Color32 = Color32::from_rgb(8, 78, 88);
pub const GROUND: Color32 = Color32::from_rgb(238, 243, 243);
pub const SELECTED: Color32 = Color32::from_rgb(211, 227, 228);
pub const PANEL: Color32 = Color32::from_rgb(221, 237, 236);
pub const TRACK: Color32 = Color32::from_rgb(196, 218, 217);
pub const WHITE: Color32 = Color32::WHITE;
pub const AMBER: Color32 = Color32::from_rgb(154, 91, 0);
pub const ALERT: Color32 = Color32::from_rgb(176, 58, 30);

const STRONG: &str = "semibold";

/// Segoe UI, la police de Windows ; à défaut, celle d'egui.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let folder = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let strong = FontFamily::Name(STRONG.into());
    fonts.families.insert(strong.clone(), fallback);
    for (file, family) in [
        ("segoeui.ttf", FontFamily::Proportional),
        ("seguisb.ttf", strong),
    ] {
        if let Ok(data) = std::fs::read(folder.join(file)) {
            fonts
                .font_data
                .insert(file.into(), Arc::new(FontData::from_owned(data)));
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, file.into());
        }
    }
    // Segoe UI n'a pas tous les symboles, comme ✓.
    let symbols = "seguisym.ttf";
    if let Ok(data) = std::fs::read(folder.join(symbols)) {
        fonts
            .font_data
            .insert(symbols.into(), Arc::new(FontData::from_owned(data)));
        for family in fonts.families.values_mut() {
            family.insert(1.min(family.len()), symbols.into());
        }
    }
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, strong_font(28.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.icon_width = 20.0;
        style.spacing.icon_width_inner = 10.0;
        style.spacing.icon_spacing = 10.0;
        style.spacing.interact_size.y = 40.0;
        style.spacing.slider_rail_height = 6.0;
        style.interaction.selectable_labels = false;
        let visuals = &mut style.visuals;
        visuals.override_text_color = Some(INK);
        visuals.panel_fill = GROUND;
        visuals.selection.bg_fill = SEA;
        visuals.selection.stroke = Stroke::new(1.0, WHITE);
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            widget.corner_radius = CornerRadius::same(4);
            widget.bg_fill = TRACK;
            widget.bg_stroke = Stroke::new(1.0, EDGE);
            widget.fg_stroke = Stroke::new(2.0, SEA);
            widget.expansion = 0.0;
        }
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.5, SEA);
        visuals.widgets.active.bg_stroke = Stroke::new(2.0, SEA_DARK);
    });
}

pub fn strong_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(strong_font(size))
}

pub fn title(ui: &mut Ui, text: &str, detail: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(strong(text, 28.0));
        ui.label(RichText::new(detail).color(GREY));
    });
}

/// Bouton plein (action principale) ou au trait.
pub fn button(ui: &mut Ui, text: &str, primary: bool, size: Vec2) -> Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (widget, fill, border) in [
            (&mut widgets.inactive, SEA, EDGE),
            (&mut widgets.hovered, SEA_DARK, SEA),
            (&mut widgets.active, SEA_DARK, SEA_DARK),
        ] {
            widget.weak_bg_fill = if primary { fill } else { WHITE };
            widget.bg_stroke = Stroke::new(1.0, if primary { fill } else { border });
            widget.corner_radius = CornerRadius::same(8);
        }
        ui.spacing_mut().button_padding.x = 18.0;
        let color = if primary { WHITE } else { SEA };
        ui.add(egui::Button::new(strong(text, 15.0).color(color)).min_size(size))
    })
    .inner
}

/// Contour de l'élément choisi au clavier.
pub fn focus(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, SEA);
        ui.painter()
            .rect_stroke(response.rect, radius, stroke, StrokeKind::Inside);
    }
}

/// Texte cliquable ; `name` le décrit aux lecteurs d'écran.
pub fn link(ui: &mut Ui, text: &str, name: &str) -> Response {
    let font = strong_font(14.0);
    let color = if ui.is_enabled() { SEA } else { EDGE };
    let galley = ui.painter().layout_no_wrap(text.into(), font, color);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    ui.painter().galley(rect.min, galley, color);
    if response.hovered() {
        let line = Stroke::new(1.0, color);
        ui.painter().hline(rect.x_range(), rect.bottom(), line);
    }
    focus(ui, &response, 2);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Retour à la rubrique, au-dessus du titre d'un outil.
pub fn back(ui: &mut Ui, place: &str) -> Response {
    link(ui, &format!("← {place}"), &format!("Retour : {place}"))
}

/// Grand choix cliquable : un nom et son explication.
pub fn card(ui: &mut Ui, name: &str, detail: &str, proposed: bool) -> Response {
    let height = if detail.is_empty() { 44.0 } else { 60.0 };
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let hovered = response.hovered();
    let fill = if hovered { GROUND } else { WHITE };
    let edge = if hovered || proposed { SEA } else { FAINT };
    let width = if proposed { 2.0 } else { 1.0 };
    ui.painter()
        .rect(rect, 10, fill, Stroke::new(width, edge), StrokeKind::Inside);
    let left = rect.left_center() + vec2(18.0, 0.0);
    let shift = if detail.is_empty() { 0.0 } else { 11.0 };
    ui.painter().text(
        left - vec2(0.0, shift),
        Align2::LEFT_CENTER,
        name,
        strong_font(16.0),
        INK,
    );
    let detail = ui.painter().layout(
        detail.into(),
        FontId::proportional(14.0),
        GREY,
        f32::INFINITY,
    );
    ui.painter()
        .with_clip_rect(rect.shrink(8.0).intersect(ui.clip_rect()))
        .galley(left + vec2(0.0, 1.0), detail, GREY);
    focus(ui, &response, 10);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Fichiers qui viennent d'être déposés sur la fenêtre.
pub fn dropped(ctx: &Context) -> Vec<PathBuf> {
    ctx.input(|input| {
        let files = input.raw.dropped_files.iter();
        files.map(|file| file.path().to_path_buf()).collect()
    })
}

pub fn is_dropping(ui: &Ui) -> bool {
    ui.input(|input| !input.raw.hovered_files.is_empty())
}

pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Case ou bouton rond sur fond blanc : vide, il ne paraît pas coché.
pub fn choices<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            widget.bg_fill = WHITE;
        }
        add(ui)
    })
    .inner
}

pub fn bar(ui: &mut Ui, ratio: f32, size: Vec2, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut filled = rect;
    filled.set_width(rect.width() * ratio.clamp(0.0, 1.0));
    ui.painter().rect_filled(rect, 3, TRACK);
    ui.painter().rect_filled(filled, 3, color);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Images,
    Documents,
    Folders,
    Sync,
    Security,
}

impl Icon {
    pub const ALL: [(Icon, &'static str, Color32); 5] = [
        (Icon::Images, "Images", AMBER),
        (Icon::Documents, "Documents", Color32::from_rgb(36, 87, 168)),
        (
            Icon::Folders,
            "Fichiers et dossiers",
            Color32::from_rgb(122, 62, 157),
        ),
        (
            Icon::Sync,
            "Synchronisation",
            Color32::from_rgb(11, 107, 82),
        ),
        (Icon::Security, "Sécurité", ALERT),
    ];

    /// Tracés dans un carré de 24 unités.
    fn lines(self) -> &'static [&'static [(f32, f32)]] {
        match self {
            Icon::Images => &[
                &[(4., 5.), (20., 5.), (20., 19.), (4., 19.), (4., 5.)],
                &[(4., 16.), (9., 11.), (13., 15.), (16., 12.), (20., 16.)],
            ],
            Icon::Documents => &[
                &[
                    (6., 3.),
                    (14., 3.),
                    (18., 7.),
                    (18., 21.),
                    (6., 21.),
                    (6., 3.),
                ],
                &[(9., 12.), (15., 12.)],
                &[(9., 16.), (15., 16.)],
            ],
            Icon::Folders => &[&[
                (3., 6.),
                (9., 6.),
                (11., 8.),
                (21., 8.),
                (21., 19.),
                (3., 19.),
                (3., 6.),
            ]],
            Icon::Sync => &[
                &[(4., 9.), (20., 9.), (16., 5.)],
                &[(20., 15.), (4., 15.), (8., 19.)],
            ],
            Icon::Security => &[
                &[
                    (12., 3.),
                    (20., 6.),
                    (20., 12.),
                    (17., 18.),
                    (12., 21.),
                    (7., 18.),
                    (4., 12.),
                    (4., 6.),
                    (12., 3.),
                ],
                &[(9., 12.), (11., 14.), (15., 10.)],
            ],
        }
    }

    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        let scale = size / 24.0;
        let origin = center - Vec2::splat(size / 2.0);
        for line in self.lines() {
            let points = line
                .iter()
                .map(|(x, y)| origin + vec2(*x, *y) * scale)
                .collect();
            ui.painter().line(points, Stroke::new(1.6, color));
        }
    }
}

/// Icône de la fenêtre : un soleil sur la mer.
pub fn app_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    let rgba = (0..SIZE * SIZE)
        .flat_map(|index| {
            let point = pos2((index % SIZE) as f32 + 0.5, (index / SIZE) as f32 + 0.5);
            let frame = Rect::from_min_max(pos2(12.0, 12.0), pos2(52.0, 52.0));
            if frame.distance_to_pos(point) > 12.0 {
                Color32::TRANSPARENT
            } else if point.y > 38.0 {
                SEA
            } else if point.distance(pos2(32.0, 36.0)) < 15.0 {
                Color32::from_rgb(255, 243, 209)
            } else {
                Color32::from_rgb(244, 193, 82)
            }
            .to_array()
        })
        .collect();
    egui::IconData {
        rgba,
        width: SIZE,
        height: SIZE,
    }
}

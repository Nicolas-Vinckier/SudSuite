//! Liste des outils : un tracé, un exemple et une aide pour chacun.

use eframe::egui::{
    vec2, Align, Color32, CursorIcon, Label, Layout, Rect, RichText, Role, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, WidgetInfo,
};

use super::parts::{help, paint, shape};
use super::theme::{colors, focus, strong};
use crate::core::launcher::Entry;

const HEIGHT: f32 = 178.0;
const GAP: f32 = 14.0;

/// Tracé, exemple et aide d'un outil.
pub fn about(key: &str) -> (&'static str, &'static str, &'static str) {
    match key {
        "compressor" => (
            shape::SHRINK,
            "des photos trop lourdes pour un e-mail.",
            "Compare l'image avant et après, puis enregistre une copie plus légère.",
        ),
        "sorting" => (
            shape::CALENDAR,
            "vider un téléphone et tout ranger par mois.",
            "Déplace les photos et les vidéos dans des dossiers par année et par mois. Vous \
             pouvez ensuite tout remettre en place.",
        ),
        "rename" => (
            shape::PEN,
            "IMG_4821 devient 20260714_153000.",
            "Copie les photos sous un nom qui commence par leur date de prise de vue. Les \
             originaux restent.",
        ),
        "convert" => (
            shape::IMAGE,
            "une image WebP qu'un site refuse.",
            "Change le format d'une image ou de tout un dossier, dans une copie.",
        ),
        "resize" => (
            shape::RESIZE,
            "des photos en 1920 pixels pour un site.",
            "Donne la même largeur ou la même hauteur à vos images, dans une copie en PNG.",
        ),
        "master" => (
            shape::WAND,
            "préparer un lot d'images pour le web.",
            "Réunit les outils Redimensionner, Convertir et Alléger dans un seul passage.",
        ),
        "cutout" => (
            shape::CUTOUT,
            "un objet à vendre, sur un fond blanc.",
            "Garde le sujet d'une photo et retire tout le reste. Le modèle se télécharge une \
             fois ; vos images ne quittent pas ce PC.",
        ),
        "qr" => (
            shape::QR,
            "partager le Wi-Fi avec ses invités.",
            "Crée un code à scanner, avec vos couleurs et un logo, et un aperçu immédiat.",
        ),
        "pdf2img" => (
            shape::PAGES,
            "publier une affiche reçue en PDF.",
            "Enregistre chaque page d'un PDF comme une image PNG ou JPEG.",
        ),
        "excel2pdf" => (
            shape::GRID,
            "envoyer un devis sans qu'il soit modifié.",
            "Convertit un tableur en PDF, avec une page par feuille. Excel ou LibreOffice doit \
             être installé.",
        ),
        "ocr" => (
            shape::TEXT,
            "copier le texte d'un courrier scanné.",
            "Lit le texte d'un PDF ou d'une image. Tesseract doit être installé pour les scans.",
        ),
        "docx" => (
            shape::DOCUMENT,
            "un rapport plein de photos, à envoyer.",
            "Réduit les images contenues dans un document Word. Le texte ne change pas.",
        ),
        "archive" => (
            shape::ARCHIVE,
            "envoyer un dossier entier par e-mail.",
            "Réunit un dossier dans un seul fichier ZIP ou TAR.XZ, ou en ressort le contenu.",
        ),
        "weight" => (
            shape::CHART,
            "comprendre pourquoi le disque est plein.",
            "Montre le poids de chaque dossier et les plus gros fichiers. Rien n'est modifié.",
        ),
        "duplicate" => (
            shape::COPIES,
            "des photos copiées deux fois.",
            "Trouve les fichiers au contenu identique. Les copies sont mises de côté, jamais \
             supprimées.",
        ),
        "git" => (
            shape::BRANCH,
            "mettre à jour dix projets d'un coup.",
            "Pour les développeurs : récupère et envoie les changements de tous vos dépôts Git.",
        ),
        "folder" => (
            shape::BOTH,
            "sauvegarder ses photos sur un disque.",
            "Copie les nouveautés d'un dossier vers un autre, dans un sens ou dans les deux.",
        ),
        "vault" => (
            shape::LOCK,
            "ses papiers dans OneDrive, illisibles.",
            "Rend vos fichiers illisibles avant de les envoyer dans le cloud. Une clé, gardée \
             sur votre PC, permet de les relire.",
        ),
        "integrity" => (
            shape::SHIELD,
            "vérifier une sauvegarde après un an.",
            "Note l'état d'un dossier, puis montre plus tard les fichiers changés, disparus ou \
             ajoutés.",
        ),
        "video" => (
            shape::FILM,
            "une vidéo de téléphone trop lourde à envoyer.",
            "Enregistre une copie plus légère, qui s'ouvre partout. FFmpeg doit être installé.",
        ),
        "transcode" => (
            shape::PLAYER,
            "un film MKV que la télévision refuse.",
            "Change le format d'une vidéo ou d'un son, dans une copie. FFmpeg doit être installé.",
        ),
        "sound" => (
            shape::NOTE,
            "écouter un concert filmé, sans l'image.",
            "Enregistre la bande sonore d'une vidéo dans un fichier à part. FFmpeg doit être \
             installé.",
        ),
        _ => (shape::FILE, "", ""),
    }
}

/// Grille d'outils, chacun avec sa couleur ; renvoie celui qui est choisi.
pub fn grid(ui: &mut Ui, tools: &[(&'static Entry, Color32)]) -> Option<&'static Entry> {
    let mut chosen = None;
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    // La place de la barre de défilement est gardée.
    let space = ui.available_width() - 12.0;
    let columns = ((space + GAP) / (210.0 + GAP)).floor().max(1.0);
    let width = ((space + GAP) / columns - GAP).min(300.0);
    for line in tools.chunks(columns as usize) {
        ui.horizontal(|ui| {
            for (entry, color) in line {
                let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, entry.label));
                let hovered = response.hovered();
                let edge = Stroke::new(
                    1.0,
                    if hovered {
                        colors().sea
                    } else {
                        colors().faint
                    },
                );
                let fill = if hovered {
                    colors().ground
                } else {
                    colors().surface
                };
                ui.painter().rect(rect, 12, fill, edge, StrokeKind::Inside);
                focus(ui, &response, 12);
                let clicked = response.on_hover_cursor(CursorIcon::PointingHand).clicked();
                if clicked {
                    chosen = Some(*entry);
                }
                tile(ui, entry, *color, rect);
            }
        });
    }
    chosen
}

fn tile(ui: &mut Ui, entry: &Entry, color: Color32, rect: Rect) {
    let (mark, example, text) = about(entry.key);
    let inside = rect.shrink(16.0);
    let square = Rect::from_min_size(inside.min, vec2(42.0, 42.0));
    ui.painter()
        .rect_filled(square, 10, color.gamma_multiply(0.12));
    paint(ui, mark, square.center(), 26.0, color);
    let corner = Rect::from_min_size(inside.right_top() - vec2(24.0, 0.0), vec2(24.0, 24.0));
    help(&mut ui.new_child(UiBuilder::new().max_rect(corner)), text);
    let below = inside.with_min_y(square.bottom() + 8.0);
    let layout = Layout::top_down(Align::Min);
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(below).layout(layout));
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.add(Label::new(strong(entry.label, 15.5)).truncate());
    let detail = RichText::new(entry.detail).size(13.0).color(colors().grey);
    ui.add(Label::new(detail).wrap());
    ui.add_space(4.0);
    let example = RichText::new(format!("Exemple : {example}")).size(13.0);
    ui.add(Label::new(example).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_outil_est_presente() {
        for entry in crate::MEDIA.iter().chain(crate::GIT).chain(crate::SECURITY) {
            let (_, example, text) = about(entry.key);
            assert!(!example.is_empty() && !text.is_empty(), "{}", entry.key);
            let own = ["compressor", "git", "folder", "vault"].contains(&entry.key);
            assert!(own || super::super::sheets::find(entry.key).is_some());
        }
    }
}

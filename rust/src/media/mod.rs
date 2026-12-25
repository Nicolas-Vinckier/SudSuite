//! Outils de SudMedia.

pub mod archive;
pub mod docx;
pub mod duplicate;
pub mod excel;
pub mod image;
pub mod ocr;
mod pdf;
pub mod qr;
pub mod rename;
pub mod sorting;
mod taken;
pub mod transform;
pub mod weight;

use std::path::Path;

const VIDEO_EXTENSIONS: [&str; 6] = ["mp4", "avi", "mov", "mkv", "flv", "wmv"];

pub const MEDIA_EXTENSIONS: [&str; 16] = join(&image::IMAGE_EXTENSIONS, &VIDEO_EXTENSIONS);

/// Réunit deux listes d'extensions.
const fn join<const ALL: usize>(
    first: &[&'static str],
    last: &[&'static str],
) -> [&'static str; ALL] {
    let mut all = [""; ALL];
    let mut index = 0;
    while index < ALL {
        all[index] = if index < first.len() {
            first[index]
        } else {
            last[index - first.len()]
        };
        index += 1;
    }
    all
}

/// Indique si l'extension est celle d'une image ou d'une vidéo.
fn is_media(path: &Path) -> bool {
    MEDIA_EXTENSIONS.contains(&&*image::extension(path))
}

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
pub mod transform;
pub mod weight;

use std::path::Path;

const VIDEO_EXTENSIONS: [&str; 6] = ["mp4", "avi", "mov", "mkv", "flv", "wmv"];

/// Indique si l'extension est celle d'une image ou d'une vidéo.
fn is_media(path: &Path) -> bool {
    let extension = image::extension(path);
    image::IMAGE_EXTENSIONS.contains(&&*extension) || VIDEO_EXTENSIONS.contains(&&*extension)
}

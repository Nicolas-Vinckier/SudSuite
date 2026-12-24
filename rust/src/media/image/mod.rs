//! Lecture des images, SVG compris, et empreinte visuelle.

pub mod hash;

use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::thread;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};

pub const IMAGE_EXTENSIONS: [&str; 10] = [
    "png", "jpeg", "jpg", "webp", "bmp", "tiff", "gif", "heic", "mpo", "svg",
];

const MAX_WORKERS: usize = 8;
const MEMORY_BUDGET: u64 = 2 * 1024 * 1024 * 1024;
/// 4 octets par pixel (RGBA) et environ trois copies simultanées par image.
const BYTES_PER_PIXEL: u64 = 12;

pub fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Ouvre une image et applique son orientation EXIF. Le format est déduit du
/// contenu : une extension trompeuse n'empêche pas la lecture.
pub fn open(path: &Path) -> io::Result<DynamicImage> {
    if extension(path) == "svg" {
        return open_svg(path);
    }
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    // Pas de limite ici : `workers` réduit déjà le nombre d'images simultanées.
    reader.limits(Limits::no_limits());
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let orientation = decoder.orientation().map_err(invalid)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(invalid)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn open_svg(path: &Path) -> io::Result<DynamicImage> {
    // Les polices du système ne sont chargées qu'au premier SVG contenant du texte.
    static FONTS: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    let fonts = FONTS.get_or_init(usvg::FontdbResolver::system);
    let options = usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..Default::default()
    };
    let resolvers = usvg::Resolvers {
        font: fonts,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&std::fs::read(path)?, &options, &resolvers)
        .map_err(|error| invalid(format!("SVG invalide : {error}")))?;
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| invalid("SVG trop grand"))?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    let pixels = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    RgbaImage::from_raw(size.width(), size.height(), pixels)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| invalid("SVG invalide"))
}

/// Nombre de threads adapté au processeur et à la plus grande image du lot.
pub fn workers<P: AsRef<Path>>(files: &[P]) -> usize {
    let cpus = thread::available_parallelism().map_or(1, |count| count.get());
    let limit = MAX_WORKERS.min(cpus).min(files.len());
    if limit <= 1 {
        return 1;
    }
    let largest = files
        .iter()
        .filter_map(|path| {
            // Lit seulement l'en-tête ; une image illisible sera signalée ensuite.
            let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
            reader.into_dimensions().ok()
        })
        .map(|(width, height)| u64::from(width) * u64::from(height))
        .max()
        .unwrap_or(0);
    limit_by_memory(limit, largest)
}

fn limit_by_memory(limit: usize, largest_pixels: u64) -> usize {
    let affordable = MEMORY_BUDGET / largest_pixels.saturating_mul(BYTES_PER_PIXEL).max(1);
    limit
        .min(usize::try_from(affordable).unwrap_or(limit))
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_limites_par_la_memoire() {
        assert_eq!(limit_by_memory(8, 12_000_000), 8);
        assert_eq!(limit_by_memory(8, 50_000_000), 3);
        assert_eq!(limit_by_memory(8, 1_000_000_000), 1);
        assert_eq!(limit_by_memory(8, 0), 8);
    }
}

//! Lecture des images, SVG compris, et empreinte visuelle.

pub mod hash;
pub mod resize;
pub mod save;

use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;
use std::sync::OnceLock;
use std::thread;

use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, ImageResult, Limits,
    RgbaImage,
};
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

/// Image décodée et ce qu'il faut savoir de sa source pour la réenregistrer.
pub struct Picture {
    pub image: DynamicImage,
    /// Profil de couleurs, s'il correspond aux pixels décodés.
    pub icc: Option<Vec<u8>>,
    /// `None` pour un SVG.
    pub format: Option<ImageFormat>,
    /// Seule la première image d'une animation est décodée.
    pub animated: bool,
}

/// Ouvre une image et applique son orientation EXIF.
pub fn open(path: &Path) -> io::Result<DynamicImage> {
    Ok(read(path, (None, None))?.image)
}

/// Lit une image. Le format est déduit du contenu : une extension trompeuse
/// n'empêche pas la lecture. Un SVG est rendu à sa taille, ou assez grand pour
/// rester net aux dimensions `target`.
pub fn read(path: &Path, target: (Option<u32>, Option<u32>)) -> io::Result<Picture> {
    if extension(path) == "svg" {
        return Ok(Picture {
            image: render_svg(path, target)?,
            icc: None,
            format: None,
            animated: false,
        });
    }
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    // Pas de limite ici : `workers` réduit déjà le nombre d'images simultanées.
    reader.limits(Limits::no_limits());
    let format = reader.format();
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let orientation = decoder.orientation().map_err(invalid)?;
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(invalid)?;
    image.apply_orientation(orientation);
    // Le profil d'un JPEG CMJN ne vaut plus rien une fois les pixels en RVB.
    let space: &[u8] = if image.color().has_color() {
        b"RGB "
    } else {
        b"GRAY"
    };
    Ok(Picture {
        icc: icc.filter(|icc| icc.get(16..20) == Some(space)),
        format,
        animated: is_animated(path, format).unwrap_or(false),
        image,
    })
}

fn is_animated(path: &Path, format: Option<ImageFormat>) -> ImageResult<bool> {
    let file = || File::open(path).map(BufReader::new);
    Ok(match format {
        Some(ImageFormat::Gif) => GifDecoder::new(file()?)?.into_frames().take(2).count() > 1,
        Some(ImageFormat::WebP) => WebPDecoder::new(file()?)?.has_animation(),
        _ => false,
    })
}

fn render_svg(path: &Path, target: (Option<u32>, Option<u32>)) -> io::Result<DynamicImage> {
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
    let size = tree.size();
    let scale = |target: Option<u32>, size: f32| target.map_or(1.0, |target| target as f32 / size);
    let scale = scale(target.0, size.width())
        .max(scale(target.1, size.height()))
        .max(1.0);
    let natural = size.to_int_size();
    let pixels = |size: u32| (size as f32 * scale).ceil() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pixels(natural.width()), pixels(natural.height()))
        .ok_or_else(|| invalid("SVG trop grand"))?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let (width, height) = (pixmap.width(), pixmap.height());
    let pixels = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    RgbaImage::from_raw(width, height, pixels)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| invalid("SVG invalide"))
}

/// Format réel d'une image, d'après son contenu.
pub fn format_of(path: &Path) -> Option<ImageFormat> {
    ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .format()
}

/// Dimensions affichées, orientation EXIF comprise, sans décoder les pixels.
pub fn dimensions(path: &Path) -> io::Result<(u32, u32)> {
    if extension(path) == "svg" {
        let image = open(path)?;
        return Ok((image.width(), image.height()));
    }
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let (width, height) = decoder.dimensions();
    let turned = matches!(
        decoder.orientation().map_err(invalid)?,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(if turned {
        (height, width)
    } else {
        (width, height)
    })
}

/// Nombre de threads adapté au processeur et à la plus grande image du lot.
pub fn workers<P: AsRef<Path>>(files: &[P]) -> usize {
    workers_for(files, 0)
}

/// Comme `workers`, quand la taille de sortie est connue.
pub fn workers_for<P: AsRef<Path>>(files: &[P], target_pixels: u64) -> usize {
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
        .chain([target_pixels])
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

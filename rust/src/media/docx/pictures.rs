//! Choix de la meilleure version de chaque image d'un document.

use std::collections::HashSet;
use std::io;

use image::DynamicImage;

use super::Mode;
use crate::core::parallel;
use crate::media::image::resize::shrink;
use crate::media::image::save::{encode, optimize_png, Format, Mode as Compression};
use crate::media::image::{data_dimensions, read_data, workers_for_pixels};

pub struct Settings {
    pub mode: Mode,
    pub quality: u8,
    /// Gain minimum en % pour accepter une perte de qualité.
    pub min_gain: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Png,
    PngToJpeg,
    Jpeg,
}

pub struct Change {
    pub name: String,
    pub action: Action,
    pub data: Vec<u8>,
}

pub fn optimize(media: &[(String, Vec<u8>)], settings: &Settings) -> io::Result<Vec<Change>> {
    let largest = media
        .iter()
        .filter_map(|(_, data)| data_dimensions(data).ok());
    let largest = largest
        .map(|(width, height)| u64::from(width) * u64::from(height))
        .max();
    let workers = workers_for_pixels(largest.unwrap_or(0));
    let changes = parallel::map(media, workers, |(name, data)| {
        let extension = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        let change = match extension.as_str() {
            "png" => optimize_from_png(data, settings),
            "jpg" | "jpeg" if settings.mode == Mode::Aggressive => {
                to_jpeg(data, settings).map(|data| Some((Action::Jpeg, data)))
            }
            _ => Ok(None),
        };
        match change {
            // Une image illisible est laissée telle quelle.
            Err(error) => {
                println!("   ⚠️  {name} gardé tel quel : {error}");
                None
            }
            Ok(change) => change
                .filter(|(action, result)| {
                    let gain = 100.0 * (1.0 - result.len() as f64 / data.len() as f64);
                    gain > 0.0 && (*action == Action::Png || gain >= settings.min_gain)
                })
                .map(|(action, data)| Change {
                    name: name.clone(),
                    action,
                    data,
                }),
        }
    });
    Ok(changes.into_iter().flatten().collect())
}

/// PNG recompressé sans perte, ou JPEG si l'image s'y prête et y gagne.
fn optimize_from_png(data: &[u8], settings: &Settings) -> io::Result<Option<(Action, Vec<u8>)>> {
    let lossless = optimize_png(data)?;
    if settings.mode != Mode::Lossless {
        let (image, _) = read_data(data)?;
        let suitable = settings.mode == Mode::Aggressive || is_photographic(&image.image)?;
        if suitable && !is_transparent(&image.image) {
            let jpeg = to_jpeg(data, settings)?;
            let gain = 100.0 * (1.0 - jpeg.len() as f64 / data.len() as f64);
            if jpeg.len() < lossless.len() && gain >= settings.min_gain {
                return Ok(Some((Action::PngToJpeg, jpeg)));
            }
        }
    }
    Ok(Some((Action::Png, lossless)))
}

fn to_jpeg(data: &[u8], settings: &Settings) -> io::Result<Vec<u8>> {
    let (picture, exif) = read_data(data)?;
    let mode = Compression::Lossy(settings.quality);
    let mut jpeg = encode(&picture.image, picture.icc.as_deref(), Format::Jpeg, mode)?;
    // Word tient compte de l'orientation EXIF : la garder, sans tourner l'image.
    if let Some(exif) = exif.filter(|exif| exif.len() < 65_000) {
        let length = (exif.len() + 8) as u16;
        let segment = [&[0xff, 0xe1][..], &length.to_be_bytes(), b"Exif\0\0", &exif].concat();
        jpeg.splice(2..2, segment);
    }
    Ok(jpeg)
}

fn is_transparent(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255)
}

/// Beaucoup de couleurs : une photo ou une illustration riche, pas un schéma.
fn is_photographic(image: &DynamicImage) -> io::Result<bool> {
    if image.width() < 96 || image.height() < 96 {
        return Ok(false);
    }
    let sample = shrink(image.clone(), 256, 256)?.to_rgb8();
    let colors: HashSet<_> = sample.pixels().collect();
    Ok(colors.len() > 2048)
}

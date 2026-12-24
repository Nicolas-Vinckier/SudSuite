//! Empreinte visuelle dHash, calculée comme Pillow pour donner les mêmes groupes.

use std::f64::consts::PI;

use image::DynamicImage;

const HASH_SIZE: usize = 8;
const LANCZOS_SUPPORT: f64 = 3.0;
/// Précision des coefficients entiers de Pillow (32 - 8 - 2 bits).
const PRECISION_BITS: u32 = 22;

/// Niveaux de gris avec les coefficients de Pillow ; la transparence est ignorée.
fn to_gray(image: DynamicImage) -> Vec<u8> {
    match image {
        DynamicImage::ImageLuma8(gray) => gray.into_raw(),
        DynamicImage::ImageLumaA8(gray) => gray.pixels().map(|pixel| pixel[0]).collect(),
        DynamicImage::ImageLuma16(gray) => {
            gray.pixels().map(|pixel| (pixel[0] >> 8) as u8).collect()
        }
        DynamicImage::ImageLumaA16(gray) => {
            gray.pixels().map(|pixel| (pixel[0] >> 8) as u8).collect()
        }
        other => other
            .into_rgb8()
            .pixels()
            .map(|pixel| {
                let [red, green, blue] = pixel.0.map(u32::from);
                ((red * 19595 + green * 38470 + blue * 7471 + 0x8000) >> 16) as u8
            })
            .collect(),
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (x * PI).sin() / (x * PI)
    }
}

fn lanczos(x: f64) -> f64 {
    if (-LANCZOS_SUPPORT..LANCZOS_SUPPORT).contains(&x) {
        sinc(x) * sinc(x / LANCZOS_SUPPORT)
    } else {
        0.0
    }
}

/// Pour chaque pixel de sortie : premier pixel source et poids entiers.
fn weights(input: usize, output: usize) -> Vec<(usize, Vec<i64>)> {
    let scale = input as f64 / output as f64;
    let filter_scale = scale.max(1.0);
    let support = LANCZOS_SUPPORT * filter_scale;
    (0..output)
        .map(|index| {
            let center = (index as f64 + 0.5) * scale;
            let start = (center - support + 0.5).max(0.0) as usize;
            let end = ((center + support + 0.5) as usize).min(input);
            let raw: Vec<f64> = (start..end)
                .map(|x| lanczos((x as f64 - center + 0.5) * (1.0 / filter_scale)))
                .collect();
            let total: f64 = raw.iter().sum();
            let fixed = raw
                .iter()
                .map(|weight| {
                    let value = weight / total * f64::from(1u32 << PRECISION_BITS);
                    // Arrondi au plus proche, comme Pillow (troncature après ±0,5)
                    (value + 0.5_f64.copysign(value)) as i64
                })
                .collect();
            (start, fixed)
        })
        .collect()
}

fn weighted(values: impl Iterator<Item = u8>, weights: &[i64]) -> u8 {
    let sum: i64 = values
        .zip(weights)
        .map(|(value, weight)| i64::from(value) * weight)
        .sum();
    ((sum + (1 << (PRECISION_BITS - 1))) >> PRECISION_BITS).clamp(0, 255) as u8
}

/// Redimensionnement Lanczos en deux passes (lignes puis colonnes).
fn resize(pixels: &[u8], size: (usize, usize), target: (usize, usize)) -> Vec<u8> {
    let columns = weights(size.0, target.0);
    let narrow: Vec<u8> = pixels
        .chunks_exact(size.0)
        .flat_map(|row| {
            columns
                .iter()
                .map(|(start, weights)| weighted(row[*start..].iter().copied(), weights))
        })
        .collect();
    weights(size.1, target.1)
        .iter()
        .flat_map(|(start, weights)| {
            let narrow = &narrow;
            (0..target.0).map(move |x| {
                let column = narrow[start * target.0 + x..].iter().step_by(target.0);
                weighted(column.copied(), weights)
            })
        })
        .collect()
}

/// Empreinte robuste aux changements légers de taille ou d'encodage.
pub fn difference_hash(image: DynamicImage) -> u64 {
    let size = (image.width() as usize, image.height() as usize);
    let small = resize(&to_gray(image), size, (HASH_SIZE + 1, HASH_SIZE));
    small
        .as_chunks::<{ HASH_SIZE + 1 }>()
        .0
        .iter()
        .flat_map(|row| row.windows(2))
        .fold(0, |hash, pair| (hash << 1) | u64::from(pair[0] > pair[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn empreintes_identiques_a_pillow() {
        // Valeurs calculées par SudMedia/utils/hashing/visual.py (Pillow 13).
        for (width, height, expected) in [
            (97, 61, 0x0ad2_4590_2641_d194),
            (5, 4, 0x0010_3838_c7c7_0700),
            (9, 8, 0x0246_b902_ef54_abef),
            (400, 3, 0x734d_0c0c_0c6d_6d6d),
        ] {
            let image = RgbImage::from_fn(width, height, |x, y| {
                Rgb([
                    ((x * 37) ^ (y * 91)) as u8,
                    (x * y + y * 13) as u8,
                    (x * x + y * 7) as u8,
                ])
            });
            let hash = difference_hash(DynamicImage::ImageRgb8(image));
            assert_eq!(hash, expected, "{width}x{height} : {hash:x}");
        }
    }
}

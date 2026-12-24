//! Redimensionnement Lanczos, transparence comprise.

use std::io;

use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, GenericImageView, RgbaImage};

use super::invalid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Remplit la cible, puis recadre au centre.
    Fill,
    /// Tient dans la cible, sur un fond transparent.
    Fit,
    /// Déforme l'image pour atteindre exactement la cible.
    Stretch,
}

pub fn scale(image: &DynamicImage, width: u32, height: u32) -> io::Result<DynamicImage> {
    let (width, height) = (width.max(1), height.max(1));
    if image.dimensions() == (width, height) {
        return Ok(image.clone());
    }
    let mut result = DynamicImage::new(width, height, image.color());
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    Resizer::new()
        .resize(image, &mut result, &options)
        .map_err(invalid)?;
    Ok(result)
}

/// Plus grande taille de mêmes proportions contenue dans `width` × `height`.
fn fitting(size: (u32, u32), width: u32, height: u32) -> (u32, u32) {
    let ratio = (f64::from(width) / f64::from(size.0)).min(f64::from(height) / f64::from(size.1));
    let side = |length: u32| (f64::from(length) * ratio).round().max(1.0) as u32;
    (side(size.0).min(width), side(size.1).min(height))
}

/// Réduit l'image si elle dépasse la taille donnée, sans jamais l'agrandir.
pub fn shrink(image: DynamicImage, width: u32, height: u32) -> io::Result<DynamicImage> {
    let size = image.dimensions();
    if size.0 <= width && size.1 <= height {
        return Ok(image);
    }
    let (width, height) = fitting(size, width, height);
    scale(&image, width, height)
}

/// Redimensionne ; une dimension absente est calculée d'après les proportions.
pub fn resize(
    image: DynamicImage,
    target: (Option<u32>, Option<u32>),
    method: Method,
) -> io::Result<DynamicImage> {
    let size = image.dimensions();
    let proportional = |length: u32, target: u32, reference: u32| {
        (f64::from(length) * f64::from(target) / f64::from(reference)).round() as u32
    };
    let (width, height) = match target {
        (None, None) => return Ok(image),
        (Some(width), None) => return scale(&image, width, proportional(size.1, width, size.0)),
        (None, Some(height)) => return scale(&image, proportional(size.0, height, size.1), height),
        (Some(width), Some(height)) => (width, height),
    };
    match method {
        Method::Stretch => scale(&image, width, height),
        Method::Fill => {
            let ratio =
                (f64::from(width) / f64::from(size.0)).max(f64::from(height) / f64::from(size.1));
            let side = |length: u32, target: u32| ((f64::from(length) * ratio) as u32).max(target);
            let scaled = scale(&image, side(size.0, width), side(size.1, height))?;
            let (left, top) = ((scaled.width() - width) / 2, (scaled.height() - height) / 2);
            Ok(scaled.crop_imm(left, top, width, height))
        }
        Method::Fit => {
            let content = shrink(image, width, height)?.to_rgba8();
            let mut canvas = RgbaImage::new(width, height);
            let left = (width - content.width()) / 2;
            let top = (height - content.height()) / 2;
            image::imageops::replace(&mut canvas, &content, left.into(), top.into());
            Ok(DynamicImage::ImageRgba8(canvas))
        }
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage, Rgba};

    use super::*;

    #[test]
    fn dimensions_selon_la_methode() {
        let image = || DynamicImage::ImageRgb8(RgbImage::from_pixel(200, 100, Rgb([10, 200, 30])));
        let size = |target, method| resize(image(), target, method).unwrap().dimensions();
        assert_eq!(size((Some(50), None), Method::Fill), (50, 25));
        assert_eq!(size((None, Some(300)), Method::Fill), (600, 300));
        assert_eq!(size((None, None), Method::Fill), (200, 100));
        assert_eq!(size((Some(1), None), Method::Fill), (1, 1));
        for method in [Method::Fill, Method::Fit, Method::Stretch] {
            for target in [(50, 50), (333, 77), (1, 400)] {
                assert_eq!(size((Some(target.0), Some(target.1)), method), target);
            }
        }
        let fitted = resize(image(), (Some(100), Some(100)), Method::Fit)
            .unwrap()
            .to_rgba8();
        assert_eq!(fitted.get_pixel(50, 10).0[3], 0);
        assert_eq!(fitted.get_pixel(50, 50).0, [10, 200, 30, 255]);
    }

    #[test]
    fn pas_de_lisere_sombre_au_bord_de_la_transparence() {
        let image = RgbaImage::from_fn(100, 100, |x, _| {
            if x < 50 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let scaled = scale(&DynamicImage::ImageRgba8(image), 33, 33)
            .unwrap()
            .to_rgba8();
        assert!(scaled
            .pixels()
            .all(|pixel| pixel.0[3] < 8 || pixel.0[0] > 240));
        assert!(scaled.pixels().any(|pixel| (8..248).contains(&pixel.0[3])));
    }
}

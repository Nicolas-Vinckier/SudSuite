//! Calcul et dessin de la matrice du QR code.

use std::io;
use std::path::PathBuf;

use image::{imageops, DynamicImage, Rgba, RgbaImage};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use svgtypes::Color;

use crate::media::image::resize::shrink;

/// Côté de la grille de points qui lisse les arrondis d'un pixel.
const SAMPLES: u32 = 4;

pub struct Style {
    pub box_size: u32,
    pub border: u32,
    pub fill: String,
    pub background: String,
    pub transparent: bool,
    pub rounded: bool,
    pub logo: Option<PathBuf>,
    pub logo_ratio: f64,
}

pub fn parse_color(value: &str) -> io::Result<[u8; 3]> {
    value
        .trim()
        .parse::<Color>()
        .map(|color| [color.red, color.green, color.blue])
        .map_err(|_| io::Error::other(format!("Couleur inconnue : {value}")))
}

/// Encode le texte dans la plus petite version possible, ou dans celle imposée.
pub fn matrix(data: &str, level: QrCodeEcc, version: Option<u8>) -> io::Result<QrCode> {
    let segments = QrSegment::make_segments(data);
    let encode = |minimum, maximum| {
        QrCode::encode_segments_advanced(&segments, level, minimum, maximum, None, false)
    };
    let smallest = encode(Version::MIN, Version::MAX)
        .map_err(|_| io::Error::other("Le contenu est trop long pour un QR code."))?;
    let Some(version) = version.map(Version::new) else {
        return Ok(smallest);
    };
    encode(version, version).map_err(|_| {
        io::Error::other(format!(
            "La version QR choisie est trop petite pour ce contenu. \
             Utilisez la version {} minimum, ou ne forcez pas la version.",
            smallest.version().value()
        ))
    })
}

/// Part du pixel couverte par un module, dont les coins isolés sont arrondis.
fn coverage(
    matrix: &QrCode,
    module: (i32, i32),
    pixel: (u32, u32),
    box_size: u32,
    rounded: bool,
) -> f64 {
    let filled = |dx: i32, dy: i32| matrix.get_module(module.0 + dx, module.1 + dy);
    if !filled(0, 0) {
        return 0.0;
    }
    let radius = f64::from(box_size) / 2.0;
    let side = |position: u32| if position * 2 < box_size { -1 } else { 1 };
    let (dx, dy) = (side(pixel.0), side(pixel.1));
    if !rounded || filled(dx, 0) || filled(0, dy) {
        return 1.0;
    }
    let distance = |position: u32, sample: u32| {
        f64::from(position) + (f64::from(sample) + 0.5) / f64::from(SAMPLES) - radius
    };
    let inside = (0..SAMPLES * SAMPLES)
        .filter(|sample| {
            let x = distance(pixel.0, sample % SAMPLES);
            let y = distance(pixel.1, sample / SAMPLES);
            x * x + y * y <= radius * radius
        })
        .count();
    inside as f64 / f64::from(SAMPLES * SAMPLES)
}

pub fn draw(matrix: &QrCode, style: &Style) -> io::Result<DynamicImage> {
    let (fill, background) = (parse_color(&style.fill)?, parse_color(&style.background)?);
    if fill == background {
        return Err(io::Error::other(
            "Les modules et le fond ont la même couleur.",
        ));
    }
    let side = (matrix.size() as u32 + 2 * style.border) * style.box_size;
    let module = |position: u32| (position / style.box_size) as i32 - style.border as i32;
    let mut image = RgbaImage::from_fn(side, side, |x, y| {
        let pixel = (x % style.box_size, y % style.box_size);
        let part = coverage(
            matrix,
            (module(x), module(y)),
            pixel,
            style.box_size,
            style.rounded,
        );
        if style.transparent {
            let color = if part > 0.0 { fill } else { background };
            Rgba([color[0], color[1], color[2], (part * 255.0).round() as u8])
        } else {
            let mix = |channel: usize| {
                let (from, to) = (f64::from(background[channel]), f64::from(fill[channel]));
                (from + (to - from) * part).round() as u8
            };
            Rgba([mix(0), mix(1), mix(2), 255])
        }
    });
    if let Some(logo) = &style.logo {
        if !logo.is_file() {
            return Err(io::Error::other(format!(
                "Logo introuvable : {}",
                logo.display()
            )));
        }
        let limit = ((f64::from(side) * style.logo_ratio) as u32).max(1);
        let logo = shrink(crate::media::image::open(logo)?, limit, limit)?.to_rgba8();
        let (left, top) = ((side - logo.width()) / 2, (side - logo.height()) / 2);
        imageops::overlay(&mut image, &logo, left.into(), top.into());
    }
    let image = DynamicImage::ImageRgba8(image);
    Ok(if style.transparent {
        image
    } else {
        image.to_rgb8().into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        Style {
            box_size: 8,
            border: 4,
            fill: "navy".into(),
            background: "#ff0".into(),
            transparent: false,
            rounded: false,
            logo: None,
            logo_ratio: 0.2,
        }
    }

    /// Contenu relu par un décodeur indépendant.
    fn read(image: &DynamicImage) -> String {
        let gray = DynamicImage::from(crate::media::image::save::flatten(image)).to_luma8();
        let (width, height) = (gray.width() as usize, gray.height() as usize);
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            gray.get_pixel(x as u32, y as u32).0[0]
        });
        prepared.detect_grids()[0].decode().unwrap().1
    }

    #[test]
    fn versions_et_couleurs() {
        assert_eq!(
            matrix("abc", QrCodeEcc::High, None)
                .unwrap()
                .version()
                .value(),
            1
        );
        assert_eq!(
            matrix("abc", QrCodeEcc::High, Some(5))
                .unwrap()
                .version()
                .value(),
            5
        );
        let error = matrix(&"é".repeat(100), QrCodeEcc::High, Some(5))
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("Utilisez la version 15"),
            "{error}"
        );
        assert!(matrix(&"é".repeat(5000), QrCodeEcc::Low, None).is_err());
        assert_eq!(parse_color("#FF8000").unwrap(), [255, 128, 0]);
        assert_eq!(parse_color("Navy").unwrap(), [0, 0, 128]);
        assert!(parse_color("bleuté").is_err());
    }

    #[test]
    fn dessin_relisible() {
        let text = "WIFI:S:Café;T:WPA;P:à@b;;";
        let matrix = matrix(text, QrCodeEcc::High, None).unwrap();
        for rounded in [false, true] {
            let style = Style {
                rounded,
                fill: "black".into(),
                background: "white".into(),
                ..style()
            };
            let image = draw(&matrix, &style).unwrap();
            assert_eq!(image.width(), (matrix.size() as u32 + 8) * 8);
            assert_eq!(read(&image), text);
            // Un coin isolé n'est rempli que si les modules sont carrés.
            assert_eq!(image.to_rgb8().get_pixel(32, 32).0[0] == 255, rounded);
            let clear = draw(
                &matrix,
                &Style {
                    transparent: true,
                    ..style
                },
            )
            .unwrap();
            assert_eq!(clear.to_rgba8().get_pixel(0, 0).0, [255, 255, 255, 0]);
            assert_eq!(read(&clear), text);
        }
        assert!(draw(
            &matrix,
            &Style {
                fill: "yellow".into(),
                ..style()
            }
        )
        .is_err());
        assert_eq!(
            draw(&matrix, &style())
                .unwrap()
                .to_rgb8()
                .get_pixel(33, 33)
                .0,
            [0, 0, 128]
        );
    }
}

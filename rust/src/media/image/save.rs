//! Enregistrement des images, profil de couleurs compris.

mod palette;

use std::io::{self, Cursor};

use image::codecs::{gif::GifEncoder, tiff::TiffEncoder};
use image::{DynamicImage, ImageEncoder, ImageFormat, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use oxipng::{BitDepth, Options, RawImage};
use webp::WebPConfig;

use super::invalid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    Bmp,
    Tiff,
    Gif,
}

impl Format {
    pub const ALL: [Format; 6] = [
        Format::Png,
        Format::Jpeg,
        Format::WebP,
        Format::Bmp,
        Format::Tiff,
        Format::Gif,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WEBP",
            Format::Bmp => "BMP",
            Format::Tiff => "TIFF",
            Format::Gif => "GIF",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::WebP => "webp",
            Format::Bmp => "bmp",
            Format::Tiff => "tiff",
            Format::Gif => "gif",
        }
    }

    /// Format d'une image lue ; PNG pour ceux qu'on ne sait pas réécrire.
    pub fn of(format: Option<ImageFormat>) -> Format {
        match format {
            Some(ImageFormat::Jpeg) => Format::Jpeg,
            Some(ImageFormat::WebP) => Format::WebP,
            Some(ImageFormat::Bmp) => Format::Bmp,
            Some(ImageFormat::Tiff) => Format::Tiff,
            Some(ImageFormat::Gif) => Format::Gif,
            _ => Format::Png,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Aucune perte si le format le permet, sinon qualité JPEG donnée.
    Best(u8),
    /// Réduit le poids en dégradant l'image, avec une qualité de 1 à 100.
    Lossy(u8),
}

pub fn encode(
    image: &DynamicImage,
    icc: Option<&[u8]>,
    format: Format,
    mode: Mode,
) -> io::Result<Vec<u8>> {
    match format {
        Format::Png => encode_png(image, icc, mode),
        Format::Jpeg => encode_jpeg(image, icc, mode),
        Format::WebP => encode_webp(image, icc, mode),
        Format::Bmp => {
            let mut output = Cursor::new(Vec::new());
            to_8_bits(image)
                .write_to(&mut output, ImageFormat::Bmp)
                .map_err(invalid)?;
            Ok(output.into_inner())
        }
        Format::Tiff => {
            let mut output = Cursor::new(Vec::new());
            let mut encoder = TiffEncoder::new(&mut output);
            if let Some(icc) = icc {
                encoder.set_icc_profile(icc.to_vec()).map_err(invalid)?;
            }
            image.write_with_encoder(encoder).map_err(invalid)?;
            Ok(output.into_inner())
        }
        Format::Gif => {
            let mut output = Vec::new();
            let pixels = image.to_rgba8();
            GifEncoder::new(&mut output)
                .encode(
                    &pixels,
                    pixels.width(),
                    pixels.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(invalid)?;
            Ok(output)
        }
    }
}

fn to_8_bits(image: &DynamicImage) -> DynamicImage {
    if image.color().has_alpha() {
        image.to_rgba8().into()
    } else {
        image.to_rgb8().into()
    }
}

/// Aplatit la transparence sur un fond blanc.
pub fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let source = image.to_rgba8();
    let mut result = RgbImage::new(source.width(), source.height());
    for (pixel, target) in source.pixels().zip(result.pixels_mut()) {
        let [red, green, blue, alpha] = pixel.0.map(u32::from);
        target.0 = [red, green, blue]
            .map(|value| ((value * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
    }
    result
}

/// Recompresse un PNG sans perte, en gardant ses métadonnées.
pub fn optimize_png(data: &[u8]) -> io::Result<Vec<u8>> {
    oxipng::optimize_from_memory(data, &Options::from_preset(2)).map_err(invalid)
}

fn encode_png(image: &DynamicImage, icc: Option<&[u8]>, mode: Mode) -> io::Result<Vec<u8>> {
    use oxipng::ColorType::{Grayscale, GrayscaleAlpha, RGB, RGBA};

    let (width, height) = (image.width(), image.height());
    let deep = |samples: &[u16]| {
        samples
            .iter()
            .flat_map(|sample| sample.to_be_bytes())
            .collect()
    };
    let gray = Grayscale {
        transparent_shade: None,
    };
    let rgb = RGB {
        transparent_color: None,
    };
    let (color, depth, data) = match (mode, image) {
        (Mode::Lossy(quality), _) => {
            let colors = (usize::from(quality) * 256 / 100).max(2);
            let (palette, indices) = palette::reduce(&image.to_rgba8(), colors);
            let palette = palette
                .into_iter()
                .map(|[r, g, b, a]| oxipng::RGBA8::new(r, g, b, a));
            let color = oxipng::ColorType::Indexed {
                palette: palette.collect(),
            };
            (color, BitDepth::Eight, indices)
        }
        (_, DynamicImage::ImageLuma8(pixels)) => (gray, BitDepth::Eight, pixels.to_vec()),
        (_, DynamicImage::ImageLumaA8(pixels)) => {
            (GrayscaleAlpha, BitDepth::Eight, pixels.to_vec())
        }
        (_, DynamicImage::ImageLuma16(pixels)) => (gray, BitDepth::Sixteen, deep(pixels)),
        (_, DynamicImage::ImageLumaA16(pixels)) => {
            (GrayscaleAlpha, BitDepth::Sixteen, deep(pixels))
        }
        (_, DynamicImage::ImageRgb16(pixels)) => (rgb, BitDepth::Sixteen, deep(pixels)),
        (_, DynamicImage::ImageRgba16(pixels)) => (RGBA, BitDepth::Sixteen, deep(pixels)),
        _ if image.color().has_alpha() => (RGBA, BitDepth::Eight, image.to_rgba8().into_raw()),
        _ => (rgb, BitDepth::Eight, image.to_rgb8().into_raw()),
    };
    let mut raw = RawImage::new(width, height, color, depth, data).map_err(invalid)?;
    if let Some(icc) = icc {
        raw.add_icc_profile(icc);
    }
    raw.create_optimized_png(&Options::from_preset(1))
        .map_err(invalid)
}

fn encode_jpeg(image: &DynamicImage, icc: Option<&[u8]>, mode: Mode) -> io::Result<Vec<u8>> {
    let size = |length: u32| {
        u16::try_from(length)
            .map_err(|_| invalid("Image trop grande pour le JPEG (65535 pixels au plus)."))
    };
    let (width, height) = (size(image.width())?, size(image.height())?);
    let mut output = Vec::new();
    let quality = match mode {
        Mode::Best(quality) | Mode::Lossy(quality) => quality,
    };
    let mut encoder = Encoder::new(&mut output, quality);
    encoder.set_optimized_huffman_tables(true);
    encoder.set_sampling_factor(match mode {
        Mode::Best(_) => SamplingFactor::F_1_1,
        Mode::Lossy(_) => SamplingFactor::F_2_2,
    });
    if let Some(icc) = icc {
        encoder.add_icc_profile(icc).map_err(invalid)?;
    }
    if image.color().has_color() || image.color().has_alpha() {
        encoder.encode(&flatten(image), width, height, ColorType::Rgb)
    } else {
        encoder.encode(&image.to_luma8(), width, height, ColorType::Luma)
    }
    .map_err(invalid)?;
    Ok(output)
}

fn encode_webp(image: &DynamicImage, icc: Option<&[u8]>, mode: Mode) -> io::Result<Vec<u8>> {
    if image.width().max(image.height()) > 16383 {
        return Err(invalid(
            "Image trop grande pour le WebP (16383 pixels au plus).",
        ));
    }
    let mut config = WebPConfig::new().map_err(|()| invalid("Encodeur WebP indisponible."))?;
    match mode {
        Mode::Best(_) => {
            config.lossless = 1;
            config.quality = 75.0;
        }
        Mode::Lossy(quality) => config.quality = f32::from(quality),
    }
    let (width, height) = (image.width(), image.height());
    let alpha = image.color().has_alpha();
    let data = if alpha {
        let pixels = image.to_rgba8();
        webp::Encoder::from_rgba(&pixels, width, height).encode_advanced(&config)
    } else {
        let pixels = image.to_rgb8();
        webp::Encoder::from_rgb(&pixels, width, height).encode_advanced(&config)
    }
    .map_err(|error| invalid(format!("Échec de l'encodage WebP : {error:?}")))?;
    Ok(match icc {
        Some(icc) => webp_with_profile(&data, icc, width, height, alpha),
        None => data.to_vec(),
    })
}

/// Ajoute un profil de couleurs, ce qui demande le conteneur WebP étendu.
fn webp_with_profile(data: &[u8], icc: &[u8], width: u32, height: u32, alpha: bool) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    let mut chunk = |name: &[u8; 4], content: &[u8]| {
        body.extend(name);
        body.extend((content.len() as u32).to_le_bytes());
        body.extend(content);
        if content.len() % 2 == 1 {
            body.push(0);
        }
    };
    const PROFILE: u8 = 0x20;
    const ALPHA: u8 = 0x10;
    let mut header = vec![PROFILE | if alpha { ALPHA } else { 0 }, 0, 0, 0];
    header.extend(&(width - 1).to_le_bytes()[..3]);
    header.extend(&(height - 1).to_le_bytes()[..3]);
    chunk(b"VP8X", &header);
    chunk(b"ICCP", icc);
    // Après « RIFF », la taille et « WEBP » ; un en-tête étendu est remplacé.
    let mut rest = &data[12..];
    if rest.starts_with(b"VP8X") {
        rest = &rest[18..];
    }
    body.extend(rest);
    [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body].concat()
}

#[cfg(test)]
mod tests {
    use image::{ImageDecoder, ImageReader, Rgb, Rgba, RgbaImage};

    use super::*;

    fn decode(data: &[u8]) -> (DynamicImage, Option<Vec<u8>>, ImageFormat) {
        let reader = ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .unwrap();
        let format = reader.format().unwrap();
        let mut decoder = reader.into_decoder().unwrap();
        let icc = decoder.icc_profile().unwrap();
        (DynamicImage::from_decoder(decoder).unwrap(), icc, format)
    }

    fn sample() -> DynamicImage {
        RgbaImage::from_fn(41, 30, |x, y| {
            Rgba([x as u8 * 6, y as u8 * 8, 90, if x < 20 { 255 } else { 0 }])
        })
        .into()
    }

    #[test]
    fn formats_transparence_et_profil() {
        let icc: Vec<u8> = (0..201).collect();
        let source = sample();
        for format in Format::ALL {
            let data = encode(&source, Some(&icc), format, Mode::Best(95)).unwrap();
            let (image, profile, decoded) = decode(&data);
            assert_eq!(Format::of(Some(decoded)), format);
            assert_eq!((image.width(), image.height()), (41, 30));
            let pixel = image.to_rgba8().get_pixel(35, 5).0;
            match format {
                Format::Jpeg => assert!(pixel.iter().all(|value| *value > 245), "{pixel:?}"),
                _ => assert_eq!(pixel[3], 0, "{format:?}"),
            }
            if format == Format::Tiff {
                assert!(data.windows(icc.len()).any(|window| window == icc));
            } else if !matches!(format, Format::Bmp | Format::Gif) {
                assert_eq!(profile.as_deref(), Some(&*icc), "{format:?}");
            }
            if matches!(
                format,
                Format::Png | Format::WebP | Format::Tiff | Format::Bmp
            ) {
                let image = image.to_rgba8();
                assert_eq!(
                    image.get_pixel(7, 9),
                    source.to_rgba8().get_pixel(7, 9),
                    "{format:?}"
                );
            }
        }
    }

    #[test]
    fn mode_avec_perte_et_profondeur() {
        let source = sample();
        let png = encode(&source, None, Format::Png, Mode::Lossy(10)).unwrap();
        let (image, _, _) = decode(&png);
        let colors: std::collections::HashSet<_> = image.to_rgba8().pixels().copied().collect();
        assert!((2..=25).contains(&colors.len()));
        for format in [Format::Jpeg, Format::WebP] {
            let size = |quality| {
                encode(&source, None, format, Mode::Lossy(quality))
                    .unwrap()
                    .len()
            };
            assert!(size(10) < size(95));
        }
        let deep =
            DynamicImage::ImageRgb16(image::ImageBuffer::from_pixel(3, 3, Rgb([1, 300, 65000])));
        let png = encode(&deep, None, Format::Png, Mode::Best(95)).unwrap();
        assert_eq!(decode(&png).0.to_rgb16().get_pixel(1, 1).0, [1, 300, 65000]);
        assert!(encode(
            &DynamicImage::new_rgb8(20000, 1),
            None,
            Format::WebP,
            Mode::Best(90)
        )
        .is_err());
    }
}

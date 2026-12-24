//! Tests des outils d'images : conversion, taille, compression et Sud Master.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{run, Folder};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="20" height="20" fill="red"/></svg>"#;

fn save(folder: &Folder, name: &str, image: impl Into<DynamicImage>) -> PathBuf {
    let path = folder.path.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let image: DynamicImage = image.into();
    image.save(&path).unwrap();
    path
}

fn photo(width: u32, height: u32) -> RgbImage {
    let mut value = 7_u32;
    RgbImage::from_fn(width, height, |x, y| {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let noise = (value >> 28) as u8;
        Rgb([
            (x * 2) as u8 / 2 + noise,
            (y * 2) as u8 / 2 + noise,
            90 + noise,
        ])
    })
}

fn tool(name: &str, path: &Path, answers: &str) -> (Option<i32>, String) {
    run(&["media", name, path.to_str().unwrap()], answers)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Ajoute une orientation EXIF « tourner de 90° » à un JPEG.
fn rotate_in_exif(path: &Path) {
    let data = fs::read(path).unwrap();
    let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    fs::write(path, [&data[..2], exif, &data[2..]].concat()).unwrap();
}

#[test]
fn conversion_de_tous_les_formats_et_relance() {
    let folder = Folder::new("transform_convert");
    save(
        &folder,
        "photos/a/vue.png",
        RgbaImage::from_pixel(24, 12, Rgba([200, 30, 20, 0])),
    );
    save(
        &folder,
        "photos/b/VUE.bmp",
        RgbImage::from_pixel(24, 12, Rgb([0, 220, 0])),
    );
    folder.file("photos/dessin.svg", SVG);
    folder.file("photos/abîmée.png", b"PNG invalide");
    let photos = folder.path.join("photos");
    let output = folder.path.join("photos_convert");
    for (choice, extension, format) in [
        ("1", "png", ImageFormat::Png),
        ("2", "jpg", ImageFormat::Jpeg),
        ("3", "webp", ImageFormat::WebP),
        ("4", "bmp", ImageFormat::Bmp),
        ("5", "tiff", ImageFormat::Tiff),
        ("6", "gif", ImageFormat::Gif),
    ] {
        let (code, text) = tool("convert", &photos, &format!("{choice}\n\n"));
        assert_eq!(code, Some(1), "{text}");
        assert!(
            text.contains("Images converties : 3/4") && text.contains("abîmée.png"),
            "{text}"
        );
        let expected = [
            format!("VUE_2.{extension}"),
            format!("dessin.{extension}"),
            format!("vue.{extension}"),
        ];
        assert_eq!(names(&output), expected);
        let data = fs::read(output.join(&expected[2])).unwrap();
        assert_eq!(image::guess_format(&data).unwrap(), format);
        let image = image::load_from_memory(&data).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (24, 12));
        match format {
            ImageFormat::Jpeg => assert_eq!(image.get_pixel(0, 0).0, [255; 4]),
            _ => assert_eq!(image.get_pixel(0, 0).0[3], 0),
        }
        let before = fs::metadata(output.join(&expected[0]))
            .unwrap()
            .modified()
            .unwrap();
        let (_, text) = tool("convert", &photos, &format!("{choice}\n\n"));
        assert!(text.contains("Fichiers ignorés : 3"), "{text}");
        assert_eq!(
            fs::metadata(output.join(&expected[0]))
                .unwrap()
                .modified()
                .unwrap(),
            before
        );
        fs::remove_dir_all(&output).unwrap();
    }
    assert_eq!(tool("convert", &photos, "7\n").0, Some(1));
    assert_eq!(tool("convert", &photos, "1\nn\n").0, Some(0));
    assert_eq!(tool("convert", &folder.path.join("absent"), "").0, Some(1));
    assert!(!output.exists());
}

#[test]
fn redimensionnement_orientation_methodes_et_lot() {
    let folder = Folder::new("transform_resize");
    let portrait = save(&folder, "portrait.jpg", photo(24, 12));
    rotate_in_exif(&portrait);
    let (code, text) = tool("resize", &portrait, "6\n\n\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("12 × 24 px"), "{text}");
    let size = |name: &str| image::image_dimensions(folder.path.join(name)).unwrap();
    assert_eq!(size("portrait_resized.png"), (6, 12));
    // Une relance garde la sortie précédente.
    tool("resize", &portrait, "\n6\n\n");
    assert_eq!(size("portrait_resized_2.png"), (3, 6));

    let photo = save(
        &folder,
        "photo.png",
        RgbaImage::from_pixel(24, 12, Rgba([230, 15, 5, 96])),
    );
    for (index, (method, alpha)) in [("1", 96), ("2", 0), ("3", 96)].into_iter().enumerate() {
        tool("resize", &photo, &format!("8\n8\n{method}\n\n"));
        let name = if index == 0 {
            "photo_resized.png".into()
        } else {
            format!("photo_resized_{}.png", index + 1)
        };
        let image = image::open(folder.path.join(name)).unwrap().to_rgba8();
        assert_eq!(
            (image.dimensions(), image.get_pixel(0, 0).0[3]),
            ((8, 8), alpha)
        );
        let center = image.get_pixel(4, 4).0;
        // La transparence prémultipliée arrondit les couleurs à une unité près.
        assert!(
            center
                .iter()
                .zip([230_u8, 15, 5, 96])
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{center:?}"
        );
    }
    let svg = folder.file("dessin.svg", SVG);
    tool("resize", &svg, "400\n\n\n");
    let image = image::open(folder.path.join("dessin_resized.png"))
        .unwrap()
        .to_rgba8();
    // Rendu directement à la bonne taille : le bord reste net.
    assert_eq!(
        (image.get_pixel(199, 100).0, image.get_pixel(200, 100).0[3]),
        ([255, 0, 0, 255], 0)
    );

    for name in ["lot/a/x.png", "lot/b/x.png"] {
        save(&folder, name, RgbImage::new(10, 10));
    }
    let (_, text) = tool("resize", &folder.path.join("lot"), "5\n\n\n");
    assert!(text.contains("Images redimensionnées : 2/2"), "{text}");
    let results = names(&folder.path.join("lot_resized"));
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|name| name.starts_with("x_5x5_")));
    for invalid in ["\n\n", "0\n\n", "abc\n\n"] {
        assert_eq!(tool("resize", &photo, invalid).0, Some(1));
    }
}

#[test]
fn compression_individuelle_et_groupee() {
    let folder = Folder::new("transform_compress");
    let mut heavy = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut heavy, 100)
        .encode_image(&photo(200, 150))
        .unwrap();
    let path = folder.file("lot/a.jpg", &heavy);
    let (code, text) = tool("compressor", &path, "2\n60\nn\no\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("MODÉRÉ") && text.contains("Gain de"),
        "{text}"
    );
    let output = folder.path.join("lot/a_min.jpg");
    assert!(fs::metadata(&output).unwrap().len() < heavy.len() as u64 / 2);
    fs::remove_file(&output).unwrap();
    // Refus, puis sans perte : un JPEG n'y gagne rien.
    tool("compressor", &path, "2\n60\nn\nn\n");
    let light = save(&folder, "léger.jpg", photo(200, 150));
    let (_, text) = tool("compressor", &light, "1\n");
    assert!(text.contains("déjà optimale"), "{text}");
    assert!(!folder.path.join("léger_min.jpg").exists());
    assert_eq!(names(&folder.path.join("lot")), ["a.jpg"]);

    let raw = |name: &str, image: &DynamicImage| {
        let mut data = std::io::Cursor::new(Vec::new());
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            &mut data,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        );
        image.write_with_encoder(encoder).unwrap();
        folder.file(name, data.get_ref());
    };
    raw("lot/a.png", &photo(200, 150).into());
    raw(
        "lot/transparent.png",
        &RgbaImage::from_fn(90, 90, |x, y| Rgba([x as u8, y as u8, 9, (x * 2) as u8])).into(),
    );
    folder.file("lot/abîmée.png", b"invalide");
    // WebP pour tous : a.jpg et a.png ont chacun leur sortie.
    let (code, text) = tool("compressor", &folder.path.join("lot"), "o\n2\n\n\no\n");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("Autres images compressées : 2/3"), "{text}");
    let results = names(&folder.path.join("lot"));
    assert_eq!(
        results
            .iter()
            .filter(|name| name.ends_with(".webp"))
            .count(),
        3,
        "{results:?}"
    );
    let image = image::open(folder.path.join("lot/transparent_min.webp")).unwrap();
    assert!(image.color().has_alpha());

    let png = folder.path.join("lot/a.png");
    tool("compressor", &png, "1\n");
    let lossless = image::open(folder.path.join("lot/a_min.png"))
        .unwrap()
        .to_rgb8();
    assert_eq!(lossless, photo(200, 150));
    tool("compressor", &png, "2\n20\nn\no\n");
    let lossy = image::open(folder.path.join("lot/a_min.png"))
        .unwrap()
        .to_rgb8();
    let colors: std::collections::HashSet<_> = lossy.pixels().collect();
    assert!(colors.len() <= 51 && colors.len() > 20, "{}", colors.len());
}

#[test]
fn master_combine_les_operations() {
    let folder = Folder::new("transform_master");
    let source = save(&folder, "photo.png", photo(200, 100));
    let (code, text) = tool("master", &source, "o\no\no\n100\n\n3\n2\n80\n");
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        image::image_dimensions(folder.path.join("photo_100x50_min.webp")).unwrap(),
        (100, 50)
    );
    // Convertir vers le même format n'écrase pas la source.
    let original = fs::read(&source).unwrap();
    tool("master", &source, "n\no\nn\n1\n");
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(folder.path.join("photo_2.png").exists());
    assert!(tool("master", &source, "n\nn\nn\n")
        .1
        .contains("Aucune opération"));

    save(&folder, "lot/a.JPEG", photo(60, 60));
    folder.file("lot/dessin.svg", SVG);
    folder.file("lot/abîmée.gif", b"invalide");
    let (code, text) = tool("master", &folder.path.join("lot"), "o\nn\nn\n30\n30\n\n\n");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("Images traitées : 2/3"), "{text}");
    assert_eq!(
        names(&folder.path.join("lot_MASTER")),
        ["a.jpeg", "dessin.png"]
    );
}

#[test]
fn animation_signalee() {
    let folder = Folder::new("transform_animation");
    let mut data = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
    for color in [10, 200] {
        let frame = image::Frame::new(RgbaImage::from_pixel(8, 8, Rgba([color, 0, 0, 255])));
        encoder.encode_frame(frame).unwrap();
    }
    drop(encoder);
    let path = folder.file("animée.gif", &data);
    let (code, text) = tool("convert", &path, "1\n\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("réduites à leur première image : 1"),
        "{text}"
    );
}

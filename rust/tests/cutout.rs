//! Tests du détourage ; l'essai réel demande le modèle déjà téléchargé.

mod common;

use common::{run, run_with, Folder};
use image::{Rgb, RgbImage};

/// Une balle rouge sur un fond gris, et une image sans sujet.
fn photos(folder: &Folder) -> String {
    let path = folder.path.join("photos");
    std::fs::create_dir_all(&path).unwrap();
    let gray = Rgb([120, 130, 125]);
    let ball = RgbImage::from_fn(320, 240, |x, y| {
        let inside = x.abs_diff(160).pow(2) + y.abs_diff(120).pow(2) < 70 * 70;
        if inside {
            Rgb([200, 30, 40])
        } else {
            gray
        }
    });
    ball.save(path.join("balle.png")).unwrap();
    let empty = RgbImage::from_pixel(64, 64, gray);
    empty.save(path.join("vide.png")).unwrap();
    path.display().to_string()
}

#[test]
fn modele_refuse_ou_altere() {
    let folder = Folder::new("sans_modele");
    let photos = photos(&folder);
    let data = folder.path.join("données");
    let fake = folder.file("faux.onnx", b"autre chose");
    let address = format!("file:///{}", fake.to_string_lossy().replace('\\', "/"));
    let variables = [
        ("SUDSUITE_DATA_DIR", &*data.to_string_lossy()),
        ("SUDSUITE_TEST_MODEL", &*address),
    ];
    let cutout = |input| run_with(&["media", "cutout", &photos], input, &variables);

    let (code, text) = cutout("1\nn\n");
    assert_eq!(code, Some(0));
    assert!(
        text.contains("170 Mo") && text.contains("annulée"),
        "{text}"
    );
    assert!(!data.join("models").exists());

    let (code, text) = cutout("1\no\no\n");
    assert_eq!(code, Some(1));
    assert!(text.contains("empreinte"), "{text}");
    let left = std::fs::read_dir(data.join("models")).unwrap().count();
    assert_eq!(left, 0, "aucun reste");
    assert!(!folder.path.join("photos_cutout").exists());
}

#[test]
fn detourage() {
    let folder = Folder::new("detourage");
    let photos = photos(&folder);
    let (code, text) = run(&["media", "cutout", &photos], "1\no\n");
    if text.contains("Le télécharger ?") {
        return;
    }
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("vide.png : Aucun sujet trouvé"), "{text}");
    let results = folder.path.join("photos_cutout");
    let result = image::open(results.join("balle.png")).unwrap().to_rgba8();
    assert_eq!(result.dimensions(), (320, 240));
    assert_eq!(result.get_pixel(160, 120).0, [200, 30, 40, 255]);
    assert_eq!(result.get_pixel(310, 120).0[3], 0);
    assert!(!results.join("vide.png").exists());

    let (code, text) = run(&["media", "cutout", &photos], "2\no\n");
    assert_eq!(code, Some(0), "{text}");
    let result = image::open(results.join("balle.jpg")).unwrap().to_rgb8();
    assert_eq!(result.get_pixel(310, 120).0, [255, 255, 255]);
    let (_, text) = run(&["media", "cutout", &photos], "1\no\n");
    assert!(text.contains("Fichiers ignorés : 2"), "{text}");
}

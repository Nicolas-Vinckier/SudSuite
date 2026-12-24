//! Tests de la commande Sud QR Code.

mod common;

use common::{run, Folder};

fn read(path: &std::path::Path) -> (u32, String) {
    let image = image::open(path).unwrap();
    let mut prepared = rqrr::PreparedImage::prepare(image.to_luma8());
    (
        image.width(),
        prepared.detect_grids()[0].decode().unwrap().1,
    )
}

#[test]
fn options_logo_et_nom_libre() {
    let folder = Folder::new("qr_options");
    let logo = folder.path.join("logo.png");
    image::RgbImage::from_pixel(300, 200, image::Rgb([200, 30, 30]))
        .save(&logo)
        .unwrap();
    let output = folder.path.join("sous dossier/code");
    let (output, logo) = (output.to_str().unwrap(), logo.to_str().unwrap());
    let arguments = [
        "media",
        "qr",
        "https://example.com/é",
        "-o",
        output,
        "--preset",
        "advanced",
        "--logo",
        logo,
        "--rounded",
        "--format",
        "webp",
    ];
    let (code, text) = run(&arguments, "");
    assert_eq!(code, Some(0), "{text}");
    let path = folder.path.join("sous dossier/code.webp");
    assert_eq!(read(&path).1, "https://example.com/é");
    // Le premier fichier n'est jamais écrasé sans --overwrite.
    let (_, text) = run(&arguments, "");
    assert!(text.contains("code_2.webp"), "{text}");
    let (_, text) = run(&[&arguments[..], &["--overwrite"]].concat(), "");
    assert!(!text.contains("code_3.webp"), "{text}");

    let jpeg = folder.path.join("a.jpg");
    let jpeg = jpeg.to_str().unwrap();
    assert_eq!(
        run(&["media", "qr", "abc", "-o", jpeg, "--transparent"], "").0,
        Some(2)
    );
    assert_eq!(
        run(
            &["media", "qr", "abc", "-o", jpeg, "--logo", "absent.png"],
            ""
        )
        .0,
        Some(2)
    );
    for invalid in [
        ["--box-size", "1"],
        ["--version", "41"],
        ["--logo-ratio", "0.5"],
    ] {
        assert_eq!(
            run(&[&["media", "qr", "abc"], &invalid[..]].concat(), "").0,
            Some(2)
        );
    }
    assert!(!std::path::Path::new(jpeg).exists());
}

#[test]
fn questions_du_mode_interactif() {
    let folder = Folder::new("qr_questions");
    let path = folder.path.display();
    let answers = format!(
        "0612345678\n3\n9\n3\ninconnue\n#003366\n\n99\n5\n2\n2\no\n6\nn\n\n\"{path}\"\nmon code\nn\n"
    );
    let (code, text) = run(&["media", "qr"], &answers);
    assert_eq!(code, Some(0), "{text}");
    for message in [
        "nom CSS",
        "entre 2 et 40",
        "Version minimale pour ce contenu : 1",
        "M - Environ",
    ] {
        assert!(text.contains(message), "{message} : {text}");
    }
    // Version 6 : 41 modules et 2 de marge de chaque côté, 5 pixels chacun.
    assert_eq!(
        read(&folder.path.join("mon code.jpg")),
        (45 * 5, "0612345678".into())
    );
    assert_eq!(run(&["media", "qr"], "\n").0, Some(2));
}

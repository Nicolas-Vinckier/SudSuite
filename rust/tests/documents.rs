//! Tests des outils de documents : PDF, OCR, DOCX et tableurs.

mod common;

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use common::{run, Folder};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, RgbaImage};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// PDF minimal, une page A4 par contenu.
fn pdf(pages: &[&str]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len())
        .map(|index| format!("{} 0 R", 4 + 2 * index))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]>>",
            pages.len(),
            kids.join(" ")
        ),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
    ];
    for (index, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Resources<</Font<</F 3 0 R>>>>/Contents {} 0 R>>",
            5 + 2 * index
        ));
        objects.push(format!(
            "<</Length {}>>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut data = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(data.len());
        data.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
    }
    let start = data.len();
    data.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        data.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    let size = objects.len() + 1;
    data.extend(format!("trailer<</Size {size}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF").bytes());
    data
}

const TEXT: &str = "BT /F 20 Tf 50 700 Td (Bonjour) Tj 80 0 Td (tout) Tj -80 -30 Td (\\311t\\351 dernier, page une) Tj ET";
const HIDDEN: &str = "BT /F 12 Tf 3 Tr 50 700 Td (Texte invisible du scanner) Tj ET";
const SQUARE: &str = "1 0 0 rg 100 642 100 100 re f";

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn pdf_en_images() {
    let folder = Folder::new("documents_pdf");
    folder.file("lot/a/doc.pdf", &pdf(&[SQUARE, TEXT]));
    folder.file("lot/b/DOC.pdf", &pdf(&[SQUARE]));
    folder.file("lot/abîmé.pdf", b"pas un PDF");
    let lot = folder.path.join("lot");
    let (code, text) = run(
        &["media", "pdf2img", lot.to_str().unwrap()],
        "72\nn\n1\n\n\n",
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("PDF convertis : 2/3") && text.contains("abîmé.pdf"),
        "{text}"
    );
    let output = folder.path.join("lot_images");
    assert_eq!(
        names(&output),
        ["DOC_2.png", "doc_page_1.png", "doc_page_2.png"]
    );
    let page = image::open(output.join("doc_page_1.png"))
        .unwrap()
        .to_rgb8();
    assert_eq!(page.dimensions(), (595, 842));
    assert_eq!(
        (page.get_pixel(150, 150).0, page.get_pixel(50, 50).0),
        ([255, 0, 0], [255; 3])
    );

    let single = folder.path.join("lot/b/DOC.pdf");
    let (code, text) = run(
        &["media", "pdf2img", single.to_str().unwrap()],
        "144\no\n2\n\n\n",
    );
    assert_eq!(code, Some(0), "{text}");
    let page = image::open(folder.path.join("lot/b/DOC_images/DOC.jpg")).unwrap();
    assert_eq!((page.width(), page.height()), (220, 220));
    // Refus, puis relance sans rien écraser.
    run(
        &["media", "pdf2img", single.to_str().unwrap()],
        "72\nn\n1\n\nn\n",
    );
    run(
        &["media", "pdf2img", single.to_str().unwrap()],
        "72\nn\n2\n\n\n",
    );
    assert_eq!(
        names(&folder.path.join("lot/b/DOC_images")),
        ["DOC.jpg", "DOC_2.jpg"]
    );
}

#[test]
fn texte_des_pdf() {
    let folder = Folder::new("documents_texte");
    let source = folder.file("doc.pdf", &pdf(&[TEXT, HIDDEN]));
    let output = folder.path.join("sortie");
    let arguments = [
        "media",
        "ocr",
        source.to_str().unwrap(),
        "-o",
        output.to_str().unwrap(),
    ];
    let (code, text) = run(&arguments, "");
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        fs::read_to_string(output.join("doc_ocr.txt")).unwrap(),
        "--- Page 1 (texte PDF) ---\n\nBonjour tout\nÉté dernier, page une\n\n\
         --- Page 2 (texte PDF) ---\n\nTexte invisible du scanner\n"
    );
    run(&arguments, "");
    assert_eq!(names(&output), ["doc_ocr.txt", "doc_ocr_2.txt"]);
    assert_eq!(
        run(&["media", "ocr", "x.pdf", "--tesseract", "absent.exe"], "").0,
        Some(2)
    );
    assert_eq!(
        run(
            &["media", "ocr", folder.path.join("absent").to_str().unwrap()],
            ""
        )
        .0,
        Some(1)
    );
}

/// Faux Tesseract qui affiche ses arguments.
#[cfg(windows)]
#[test]
fn reconnaissance_par_tesseract() {
    let folder = Folder::new("documents_ocr");
    let engine = folder.file(
        "faux.cmd",
        b"@if \"%~4\"==\"xx\" (echo langue inconnue>&2& exit /b 1)\r\n@if not exist \"%~1\" exit /b 2\r\n@echo %~2 %~4 %~6 %~7 %~8\r\n",
    );
    folder.file("lot/scan.pdf", &pdf(&[TEXT, SQUARE]));
    folder.file(
        "lot/dessin.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#,
    );
    folder.file("lot/abîmé.pdf", b"rien");
    let (lot, output) = (folder.path.join("lot"), folder.path.join("sortie"));
    let ocr = |language: &str| {
        run(
            &[
                "media",
                "ocr",
                lot.to_str().unwrap(),
                "-o",
                output.to_str().unwrap(),
                "-l",
                language,
                "--dpi",
                "100",
                "--tesseract",
                engine.to_str().unwrap(),
            ],
            "",
        )
    };
    let (code, text) = ocr("fra");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("Documents traités : 2/3"), "{text}");
    let scan = fs::read_to_string(output.join("scan_ocr.txt")).unwrap();
    assert!(
        scan.ends_with("--- Page 2 (ocr) ---\n\nstdout fra 3 --dpi 100\n"),
        "{scan}"
    );
    let drawing = fs::read_to_string(output.join("dessin_ocr.txt")).unwrap();
    assert_eq!(drawing, "--- Page 1 (ocr) ---\n\nstdout fra 3\n");
    let (_, text) = ocr("xx");
    assert!(
        text.contains("page 2 : Échec de Tesseract : langue inconnue"),
        "{text}"
    );
}

fn png(image: impl Into<DynamicImage>) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    let image: DynamicImage = image.into();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut data,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::NoFilter,
    );
    image.write_with_encoder(encoder).unwrap();
    data.into_inner()
}

fn photo(size: u32) -> RgbImage {
    let mut value = 5_u32;
    RgbImage::from_fn(size, size, |x, y| {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        Rgb([x as u8, y as u8, (value >> 27) as u8 + 100])
    })
}

const RELATIONS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="a" Type="image" Target="media/photo%201.png"/><Relationship Id="b" Type="image" Target="/word/media/schema.png"/><Relationship Id="c" Type="link" Target="https://a.fr/media/photo%201.png" TargetMode="External"/><Relationship Id="d" Type="image" Target="NULL"/></Relationships>"#;
const TYPES: &str = r#"<?xml version="1.0"?><t:Types xmlns:t="http://schemas.openxmlformats.org/package/2006/content-types"><t:Default Extension="png" ContentType="image/png"/><t:Override PartName="/word/media/photo 1.png" ContentType="image/png"/></t:Types>"#;

fn docx(extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let photo = png(photo(200));
    let transparent = png(RgbaImage::from_fn(200, 200, |x, y| {
        image::Rgba([x as u8, y as u8, (x ^ y) as u8, 200])
    }));
    let schema = png(RgbImage::from_pixel(200, 200, Rgb([9, 9, 200])));
    let mut jpeg = Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100);
    DynamicImage::from(self::photo(120))
        .write_with_encoder(encoder)
        .unwrap();
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("word/_rels/document.xml.rels", RELATIONS.as_bytes()),
        ("word/document.xml", b"<d>texte</d>"),
        ("word/media/photo 1.png", &photo),
        ("word/media/photo 1.jpg", jpeg.get_ref()),
        ("word/media/schema.png", &schema),
        ("word/media/calque.png", &transparent),
        ("word/media/image.emf", b"EMF"),
    ];
    entries.extend(extra);
    for (name, data) in entries {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read(data: &[u8], name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(data)).unwrap();
    let mut content = Vec::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_end(&mut content)
        .unwrap();
    content
}

#[test]
fn docx_selon_le_mode() {
    let folder = Folder::new("documents_docx");
    let original = docx(&[]);
    let source = folder.file("doc.docx", &original);
    let optimize = |mode: &str| {
        let output = folder.path.join(format!("{mode}.docx"));
        let (code, text) = run(
            &[
                "media",
                "docx",
                source.to_str().unwrap(),
                "--mode",
                mode,
                "-o",
                output.to_str().unwrap(),
            ],
            "",
        );
        assert_eq!(code, Some(0), "{text}");
        (fs::read(output).unwrap(), text)
    };
    let (data, text) = optimize("lossless");
    assert!(
        text.contains("PNG → JPEG            : 0") && data.len() < original.len(),
        "{text}"
    );
    let image = image::load_from_memory(&read(&data, "word/media/photo 1.png")).unwrap();
    assert_eq!(image.to_rgb8(), photo(200));

    let (data, text) = optimize("smart");
    assert!(text.contains("PNG → JPEG            : 1"), "{text}");
    assert!(text.contains("JPEG recompressés     : 0"), "{text}");
    let new = "word/media/photo 1_optimized_2.jpg";
    assert_eq!(
        image::guess_format(&read(&data, new)).unwrap(),
        ImageFormat::Jpeg
    );
    let relations = String::from_utf8(read(&data, "word/_rels/document.xml.rels")).unwrap();
    // Seule la cible de l'image change, pas le lien externe.
    let expected = RELATIONS.replacen("media/photo%201.png", "media/photo%201_optimized_2.jpg", 1);
    assert_eq!(relations, expected);
    let types = String::from_utf8(read(&data, "[Content_Types].xml")).unwrap();
    assert!(
        types.contains(r#"<t:Default Extension="jpg" ContentType="image/jpeg"/>"#),
        "{types}"
    );
    assert!(
        types.contains(&format!(r#"PartName="/{new}" ContentType="image/jpeg""#)),
        "{types}"
    );
    assert_eq!(read(&data, "word/media/image.emf"), b"EMF");
    assert!(
        image::load_from_memory(&read(&data, "word/media/calque.png"))
            .unwrap()
            .color()
            .has_alpha()
    );

    let (_, text) = optimize("aggressive");
    assert!(text.contains("JPEG recompressés     : 1"), "{text}");
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn docx_refuses_et_lot() {
    let folder = Folder::new("documents_docx_lot");
    folder.file("lot/bon.docx", &docx(&[]));
    folder.file(
        "lot/signé.docx",
        &docx(&[("_xmlsignatures/sig1.xml", b"<s/>")]),
    );
    folder.file("lot/abîmé.docx", b"PK");
    folder.file("lot/~$bon.docx", b"verrou de Word");
    let lot = folder.path.join("lot");
    let output = folder.path.join("sortie");
    let (code, text) = run(
        &[
            "media",
            "docx",
            lot.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ],
        "",
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("réussis     : 1/3") && text.contains("Document signé"),
        "{text}"
    );
    assert_eq!(names(&output), ["bon_Optimized.docx"]);
    assert_eq!(
        run(&["media", "docx", "x.docx", "--quality", "0"], "").0,
        Some(2)
    );
    assert_eq!(
        run(&["media", "docx", "x.docx", "--min-gain", "101"], "").0,
        Some(2)
    );
}

/// Faux LibreOffice qui copie le tableur à la place du PDF attendu.
#[cfg(windows)]
#[test]
fn tableurs_par_libreoffice() {
    let folder = Folder::new("documents_excel");
    let engine = folder.file(
        "faux.cmd",
        b"@set \"out=%~9\"\r\n@shift\r\n@if \"%~n9\"==\"panne\" (echo erreur interne>&2& exit /b 3)\r\n@if \"%~n9\"==\"lent\" ping -n 30 127.0.0.1 >nul\r\n@md \"%out%\"\r\n@copy \"%~9\" \"%out%\\%~n9.pdf\" >nul\r\n",
    );
    folder.file("lot/bilan été.xlsx", b"contenu");
    folder.file("lot/panne.ods", b"x");
    folder.file("lot/lent.xls", b"x");
    folder.file("lot/~$bilan.xlsx", b"verrou");
    let (lot, output) = (folder.path.join("lot"), folder.path.join("sortie"));
    let convert = || {
        run(
            &[
                "media",
                "excel2pdf",
                lot.to_str().unwrap(),
                "-o",
                output.to_str().unwrap(),
                "--backend",
                "libreoffice",
                "--soffice",
                engine.to_str().unwrap(),
                "--timeout",
                "2",
            ],
            "",
        )
    };
    let (code, text) = convert();
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("PDF créés : 1/3") && text.contains("panne.ods : erreur interne"),
        "{text}"
    );
    assert!(
        text.contains("lent.xls : délai de 2 secondes dépassé"),
        "{text}"
    );
    convert();
    assert_eq!(names(&output), ["bilan été.pdf", "bilan été_2.pdf"]);
    assert_eq!(fs::read(output.join("bilan été.pdf")).unwrap(), b"contenu");
}

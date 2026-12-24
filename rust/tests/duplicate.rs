//! Tests de Sud Duplicate, repris de la suite Python.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use common::{run, Folder};
use image::{Rgb, RgbImage};
use serde_json::Value;

fn duplicate(arguments: &[&str], input: &str) -> (Option<i32>, String) {
    run(&[&["media", "duplicate"], arguments].concat(), input)
}

fn set_time(path: &Path, seconds: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// Un original plus ancien que sa copie, et un fichier unique de même taille.
fn duplicates(folder: &Folder) -> (PathBuf, PathBuf) {
    let keeper = folder.file("source/original.txt", b"texte");
    let copy = folder.file("source/copie.txt", b"texte");
    folder.file("source/unique.txt", b"autre");
    set_time(&keeper, 1_000_000_000);
    set_time(&copy, 1_000_000_010);
    (keeper, copy)
}

fn gradient(width: u32, height: u32, invert: bool) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        let level = ((x * 160 / width) + (y * 90 / height)) as u8;
        let level = if invert { 255 - level } else { level };
        Rgb([level, level / 2, 200])
    })
}

#[test]
fn refus_puis_quarantaine_avec_manifeste() {
    let folder = Folder::new("dup_quarantaine");
    let (keeper, copy) = duplicates(&folder);
    let root = folder.path.join("source");
    let root = root.to_str().unwrap();
    let (code, text) = duplicate(&[root], "non\n");
    assert_eq!(code, Some(0));
    assert!(text.contains("Fichiers analysés : 3") && text.contains("Groupes exacts : 1"));
    assert!(text.contains("Espace récupérable sûr : 5.00 O"));
    assert!(copy.is_file());

    let quarantine = folder.path.join("quarantaine");
    let options = [root, "--quarantine", quarantine.to_str().unwrap(), "--yes"];
    let (code, text) = duplicate(&options, "");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("1 fichier(s) déplacé(s)"));
    assert!(!copy.exists());
    assert_eq!(fs::read(&keeper).unwrap(), b"texte");
    let manifest: Value =
        serde_json::from_slice(&fs::read(quarantine.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["format"], "sudsuite-duplicate-quarantine-v1");
    let files = manifest["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    let path = |key: &str| PathBuf::from(files[0][key].as_str().unwrap());
    assert_eq!(path("origine").file_name(), copy.file_name());
    assert_eq!(
        path("conserve").canonicalize().unwrap(),
        keeper.canonicalize().unwrap()
    );
    assert_eq!(fs::read(path("quarantaine")).unwrap(), b"texte");
    assert_eq!(files[0]["taille"], 5);

    // Une quarantaine existante n'est jamais mélangée avec une nouvelle.
    folder.file("source/copie.txt", b"texte");
    duplicate(&options, "");
    assert!(folder.path.join("quarantaine_2/manifest.json").is_file());
}

#[test]
fn meme_dossier_donne_plusieurs_fois_ne_deplace_rien() {
    let folder = Folder::new("dup_chemins");
    let file = folder.file("photos/seul.txt", b"unique au monde");
    let root = folder.path.join("photos");
    let detour = root.join("..").join("photos");
    let mut paths = vec![
        root.to_str().unwrap(),
        detour.to_str().unwrap(),
        file.to_str().unwrap(),
    ];
    let upper = root.to_str().unwrap().to_uppercase();
    if cfg!(windows) {
        paths.push(&upper);
    }
    let quarantine = folder.path.join("quarantaine");
    paths.extend(["--yes", "--quarantine", quarantine.to_str().unwrap()]);
    let (code, text) = duplicate(&paths, "");
    assert_eq!(code, Some(0));
    assert!(text.contains("Fichiers analysés : 1"), "{text}");
    assert!(file.is_file() && !quarantine.exists());
}

#[test]
fn copies_de_meme_nom_toutes_conservees() {
    let folder = Folder::new("dup_noms");
    for name in ["a", "b", "c", "d"] {
        folder.file(&format!("source/{name}/photo.txt"), b"identique");
    }
    let root = folder.path.join("source");
    let quarantine = folder.path.join("q");
    duplicate(
        &[
            root.to_str().unwrap(),
            "--quarantine",
            quarantine.to_str().unwrap(),
        ],
        "",
    );
    let mut names: Vec<_> = fs::read_dir(quarantine.join("groupe_0001"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["photo.txt", "photo_2.txt", "photo_3.txt"]);
}

#[test]
fn images_similaires_signalees_jamais_deplacees() {
    let folder = Folder::new("dup_images");
    let root = folder.path.to_str().unwrap();
    let small = folder.path.join("a.png");
    gradient(300, 200, false).save(&small).unwrap();
    gradient(300, 200, false)
        .save(folder.path.join("b.bmp"))
        .unwrap();
    gradient(600, 400, false)
        .save(folder.path.join("c.jpg"))
        .unwrap();
    gradient(300, 200, true)
        .save(folder.path.join("different.png"))
        .unwrap();
    // Une extension trompeuse n'empêche pas la lecture, un contenu abîmé si.
    fs::copy(folder.path.join("c.jpg"), folder.path.join("d.mpo")).unwrap();
    folder.file("abime.png", b"image illisible");
    let quarantine = folder.path.join("q");
    let (code, text) = duplicate(&[root, "--similar"], "n\n");
    assert_eq!(code, Some(0));
    let similar = text.split("visuellement similaires").nth(1).unwrap();
    for name in ["a.png", "b.bmp", "c.jpg"] {
        assert!(similar.contains(name), "{text}");
    }
    // d.mpo est déjà un doublon exact de c.jpg.
    assert!(!similar.contains("d.mpo") && !similar.contains("different.png"));
    assert!(text.contains("Fichiers non analysés : 1"));

    fs::remove_file(folder.path.join("d.mpo")).unwrap();
    let options = [
        root,
        "--similar",
        "--threshold",
        "0",
        "--yes",
        "--quarantine",
    ];
    let (_, text) = duplicate(
        &[&options[..], &[quarantine.to_str().unwrap()]].concat(),
        "",
    );
    assert!(text.contains("distance max 0"));
    assert!(small.is_file() && !quarantine.exists());
}

#[test]
fn svg_compare_a_son_rendu() {
    let folder = Folder::new("dup_svg");
    folder.file(
        "dessin.svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="80">
        <rect width="90" height="80" fill="#fff"/><rect x="20" width="30" height="80" fill="#003"/></svg>"##,
    );
    RgbImage::from_fn(90, 80, |x, _| {
        if (20..50).contains(&x) {
            Rgb([0, 0, 0x33])
        } else {
            Rgb([255, 255, 255])
        }
    })
    .save(folder.path.join("dessin.png"))
    .unwrap();
    let options = [
        folder.path.to_str().unwrap(),
        "--similar",
        "--threshold",
        "0",
    ];
    let (_, text) = duplicate(&options, "");
    assert!(text.contains("distance max 0"), "{text}");
}

#[test]
fn annulation_et_arguments_invalides() {
    assert_eq!(duplicate(&[], "0\n").0, Some(0));
    let (code, text) = duplicate(&["dossier-absent"], "");
    assert_eq!(code, Some(2));
    assert!(text.contains("Aucun chemin valide"));
    for value in ["17", "-1", "x"] {
        assert_eq!(duplicate(&[".", "--threshold", value], "").0, Some(2));
    }
    let folder = Folder::new("dup_question");
    let (_, copy) = duplicates(&folder);
    // Fin de saisie à la question : rien n'est déplacé.
    assert_eq!(duplicate(&[folder.path.to_str().unwrap()], "").0, Some(130));
    assert!(copy.is_file());
}

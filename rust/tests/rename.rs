//! Tests de la commande Sud Rename.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use chrono::{Local, TimeZone};
use common::{run, Folder, DATED};

fn names(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn apercu_annulation_copie_et_collisions() {
    let folder = Folder::new("rename_copie");
    let date: SystemTime = Local
        .with_ymd_and_hms(2024, 2, 29, 12, 34, 56)
        .unwrap()
        .into();
    for index in 0..6 {
        let path = folder.file(
            &format!("source/{index}.PNG"),
            format!("photo {index}").as_bytes(),
        );
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(date).unwrap();
    }
    folder.file("source/notes.txt", b"x");
    folder.file("source/sous/photo.png", b"x");
    let source = folder.path.join("source");
    let source = source.to_str().unwrap();
    let target = folder.path.join("source_renamed");

    let (code, text) = run(
        &["media", "rename"],
        &format!("absent\n\n\"{source}\"\n\nn\n"),
    );
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(text.matches("Dossier invalide").count(), 2);
    assert_eq!(text.matches("  ->  ").count(), 5);
    assert!(text.contains("6 fichiers trouvés") && text.contains("Opération annulée"));
    assert!(!target.exists());

    let occupied = folder.file("source_renamed/20240229_123456_1.PNG", b"existant");
    let (code, text) = run(&["media", "rename"], &format!("{source}\n\n O \n"));
    assert_eq!(code, Some(0), "{text}");
    // L'aperçu montre les vrais noms, collisions comprises.
    assert!(text.contains("0.PNG  ->  20240229_123456_2.PNG"), "{text}");
    assert_eq!(fs::read(occupied).unwrap(), b"existant");
    let expected = (1..=7)
        .map(|index| format!("20240229_123456_{index}.PNG"))
        .collect();
    assert_eq!(names(&target), expected);
    let copy = target.join("20240229_123456_4.PNG");
    assert_eq!(fs::read(&copy).unwrap(), b"photo 2");
    assert_eq!(fs::metadata(&copy).unwrap().modified().unwrap(), date);
    assert_eq!(names(Path::new(source)).len(), 8);
}

#[test]
fn motif_sans_chemin_et_dossier_sans_media() {
    let folder = Folder::new("rename_motif");
    folder.file("source/a.mp4", b"video");
    let source = folder.path.join("source");
    let answers = format!("{}\n../hors-dossier\na:b\nfixe\noui\n", source.display());
    let (code, text) = run(&["media", "rename"], &answers);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(text.matches("❌ Le motif").count(), 2);
    assert_eq!(
        names(&folder.path),
        ["source", "source_renamed"].map(String::from).into()
    );
    assert!(folder.path.join("source_renamed/fixe.mp4").exists());

    // Un dossier nommé comme une image n'en est pas une.
    fs::create_dir_all(folder.path.join("vide/cache.png")).unwrap();
    let vide = folder.path.join("vide");
    let (code, text) = run(&["media", "rename"], &format!("{}\n", vide.display()));
    assert_eq!(code, Some(0));
    assert!(text.contains("Aucun fichier média"));
    assert_eq!(run(&["media", "rename"], "").0, Some(130));
}

#[test]
fn prise_de_vue_avant_la_date_de_modification() {
    let folder = Folder::new("rename_exif");
    folder.file("source/a.png", b"capture");
    folder.file("source/Capture 2018-05-06 070809_min.png", b"capture");
    // La plus ancienne passe en premier, même si elle vient d'être copiée.
    folder.file("source/z.jpg", DATED);
    let source = folder.path.join("source");
    let answers = format!("{}\nYYYY-MM-DD_HHmmSS\no\n", source.display());
    let (code, text) = run(&["media", "rename"], &answers);
    assert_eq!(code, Some(0), "{text}");
    let first = text.lines().find(|line| line.contains("  ->  ")).unwrap();
    assert!(
        first.ends_with("_min.png  ->  2018-05-06_070809.png"),
        "{text}"
    );
    assert!(text.contains("z.jpg  ->  2019-07-14_153005.jpg"), "{text}");
    assert!(text.contains("Sans date de prise de vue : 2"), "{text}");
    assert!(text.contains("1 : date lue dans leur nom"), "{text}");
    assert!(text.contains("1 : date de modification"), "{text}");
    let copy = folder.path.join("source_renamed/2019-07-14_153005.jpg");
    assert_eq!(fs::read(copy).unwrap(), DATED);
}

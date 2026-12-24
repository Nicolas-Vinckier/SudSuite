//! Tests du programme compilé sur de vrais dossiers.

mod common;

use common::Folder;

fn run(arguments: &[&str]) -> (Option<i32>, String) {
    common::run(&[&["media", "weight"], arguments].concat(), "")
}

#[test]
fn profondeur_exclusions_et_top() {
    let folder = Folder::new("options");
    folder.file("petit.txt", &[b'x'; 1]);
    folder.file("documents/profond/grand.txt", &[b'x'; 10]);
    folder.file(".git/cache.txt", &[b'x'; 20]);
    let root = folder.path.to_str().unwrap();

    let (code, text) = run(&[root, "--no-interactive", "-d", "1", "-t", "1", "--exclude"]);
    assert_eq!(code, Some(0));
    assert!(
        text.contains("└── documents/ [10.00 O | 1 fichier(s) | 1 dossier(s) | 90.9% du parent]")
    );
    assert!(!text.contains("profond/"));
    let top = text.split("TOP 1").nth(1).unwrap();
    assert!(top.contains("grand.txt") && !top.contains("petit.txt") && !top.contains("cache.txt"));
    assert!(text.contains("Nombre de fichiers  : 2"));
    assert!(text.contains("Erreurs rencontrées : 0"));

    let (_, text) = run(&[root, "--no-interactive"]);
    assert!(text.contains("Nombre de fichiers  : 3"));
    assert!(text.contains("Nombre de dossiers  : 3"));
}

#[test]
fn nombreux_dossiers_en_parallele() {
    let folder = Folder::new("parallele");
    for index in 0..60 {
        folder.file(&format!("d{index}/a/b/fichier.bin"), &vec![b'x'; index]);
        folder.file(&format!("d{index}/autre.bin"), &[b'x'; 1]);
    }
    let (_, text) = run(&[folder.path.to_str().unwrap(), "--no-interactive", "-t", "3"]);
    assert!(text.contains("Nombre de fichiers  : 120"));
    assert!(text.contains("Nombre de dossiers  : 180"));
    assert!(text.contains("Taille totale       : 1.79 Ko")); // 1770 + 60 octets
    let top: Vec<_> = text
        .lines()
        .filter(|line| line.contains("fichier.bin"))
        .collect();
    assert_eq!(top.len(), 3);
    assert!(top[0].contains("59.00 O") && top[2].contains("57.00 O"));
}

#[test]
fn erreurs_et_codes_de_sortie() {
    let folder = Folder::new("erreurs");
    folder.file("fichier.txt", &[b'x'; 1]);
    let missing = folder.path.join("absent");
    let file = folder.path.join("fichier.txt");
    assert!(run(&[missing.to_str().unwrap(), "--no-interactive"])
        .1
        .contains("n'existe pas"));
    assert!(run(&[file.to_str().unwrap(), "--no-interactive"])
        .1
        .contains("pas un dossier"));
    assert!(run(&["--no-interactive"])
        .1
        .contains("Aucun dossier indiqué"));
    assert_eq!(run(&["--top", "-1"]).0, Some(2));
    assert_eq!(run(&[]).0, Some(130)); // fin de saisie
    assert!(run(&["--help"]).1.contains("Usage"));
}

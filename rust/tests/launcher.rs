//! Tests du menu principal.

mod common;

use std::process::{Command, Stdio};

use common::run;

#[test]
fn catalogue_et_outil_inconnu() {
    let (code, text) = run(&["--list"], "");
    assert_eq!(code, Some(0));
    for package in ["media", "git", "security"] {
        assert!(text.contains(package));
    }
    let (_, media) = run(&["media", "--list"], "");
    assert_eq!(media.matches(" - ").count(), 18);
    let (code, text) = run(&["security", "inconnu"], "");
    assert_eq!(code, Some(2));
    assert!(text.contains("Outil inconnu : inconnu"));
}

#[test]
fn navigation_dans_les_menus() {
    // security > choix invalide > integrity > retour > menu > quitter deux fois
    let (code, text) = run(&[], "3\n9\n2\n0\n\n0\n0\n");
    assert_eq!(code, Some(0));
    assert!(text.contains("Choix invalide"));
    assert!(text.contains("Créer un manifeste"));
    assert_eq!(text.matches("À bientôt").count(), 2);
    assert_eq!(run(&[], "").0, Some(0));
}

#[test]
fn un_programme_par_categorie() {
    for (program, title, tools) in [
        (env!("CARGO_BIN_EXE_sudmedia"), "SudMedia", 18),
        (env!("CARGO_BIN_EXE_sudgit"), "SudGit", 2),
        (env!("CARGO_BIN_EXE_sudsecurity"), "SudSecurity", 2),
    ] {
        let run = |arguments: &[&str]| {
            let output = Command::new(program)
                .args(arguments)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            (
                output.status.code(),
                String::from_utf8(output.stdout).unwrap(),
            )
        };
        let (code, list) = run(&["--list"]);
        assert_eq!(code, Some(0));
        assert!(list.contains(&format!("=== {title} ===")));
        assert_eq!(list.matches(" - ").count(), tools);
        // Sans argument, le menu de la catégorie s'ouvre directement.
        let (code, menu) = run(&[]);
        assert_eq!(code, Some(0));
        assert!(menu.contains(&format!("=== {title} ===")));
        assert_eq!(run(&["inconnu"]).0, Some(2));
    }
}

#[test]
fn version_de_la_fenetre() {
    // La mise à jour vérifie ainsi que le programme téléchargé démarre.
    let output = Command::new(env!("CARGO_BIN_EXE_sudsuite-fenetre"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.trim(),
        concat!("sudsuite-fenetre ", env!("CARGO_PKG_VERSION"))
    );
}

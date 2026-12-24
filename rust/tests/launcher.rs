//! Tests du menu principal.

mod common;

use common::run;

#[test]
fn catalogue_et_outil_inconnu() {
    let (code, text) = run(&["--list"], "");
    assert_eq!(code, Some(0));
    for package in ["media", "git", "security"] {
        assert!(text.contains(package));
    }
    let (_, media) = run(&["media", "--list"], "");
    assert_eq!(media.matches(" - ").count(), 14);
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

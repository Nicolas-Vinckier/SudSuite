//! Tests de la commande SudFolder Sync.

mod common;

use std::fs;

use common::{run_with, Folder};

struct Case {
    folder: Folder,
    left: String,
    right: String,
}

impl Case {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        folder.file("gauche/a.txt", b"a");
        folder.file("droite/b.txt", b"b");
        let path = |name| folder.path.join(name).to_str().unwrap().to_string();
        let (left, right) = (path("gauche"), path("droite"));
        Case {
            folder,
            left,
            right,
        }
    }

    fn run(&self, arguments: &[&str], input: &str) -> (Option<i32>, String) {
        // Jamais l'état ni la configuration réels du projet.
        let data = self.folder.path.join("données");
        let variables = [("SUDSUITE_DATA_DIR", data.to_str().unwrap())];
        run_with(&[&["git", "folder"], arguments].concat(), input, &variables)
    }

    fn exists(&self, name: &str) -> bool {
        self.folder.path.join(name).exists()
    }
}

#[test]
fn test_puis_synchronisation_et_suppression() {
    let case = Case::new("folder_commande");
    let (code, text) = case.run(&[&case.left, &case.right, "--once", "--test"], "");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Mode test actif") && text.contains("🧪 Gauche -> Droite : a.txt"));
    assert!(!case.exists("droite/a.txt") && !case.exists("données"));

    let (code, text) = case.run(&[&case.left, &case.right, "--once"], "");
    assert_eq!(code, Some(0));
    assert!(text.contains("Gauche -> Droite : 1") && text.contains("Droite -> Gauche : 1"));
    assert!(case.exists("droite/a.txt") && case.exists("gauche/b.txt"));

    fs::remove_file(case.folder.path.join("gauche/a.txt")).unwrap();
    let (_, text) = case.run(&[&case.left, &case.right, "--once", "--delete"], "");
    assert!(text.contains("Supprimés Droite : 1"), "{text}");
    assert!(!case.exists("droite/a.txt"));
    assert!(case.exists("données/SudGit/.sud_folder_sync_state/trash"));

    // Le dernier fichier disparaît : blocage, code d'erreur.
    fs::remove_file(case.folder.path.join("gauche/b.txt")).unwrap();
    let (code, text) = case.run(&[&case.left, &case.right, "--once", "--delete"], "");
    assert_eq!(code, Some(1));
    assert!(text.contains("Suppression totale bloquée"));
    assert!(case.exists("droite/b.txt"));
}

#[test]
fn questions_avec_reprise_et_sens_unique() {
    let case = Case::new("folder_questions");
    case.folder.file("gauche/cache/x", b"x");
    let answers = format!("\n \"{}\" \n{}\nx\n2\n0\n1\n OUI \n", case.left, case.right);
    let (code, text) = case.run(&["--exclude-dir", "cache"], &answers);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(text.matches("Choix invalide").count(), 2);
    assert!(text.contains("Sens : Gauche -> Droite") && text.contains("Mode test actif"));
    assert!(text.contains(": a.txt") && !text.contains("b.txt") && !text.contains("cache"));
    let (code, text) = case.run(&[], "");
    assert_eq!(code, Some(130));
    assert!(text.contains("Interrompu"));
}

#[test]
fn configuration_des_libelles() {
    let case = Case::new("folder_config");
    let config = case.folder.path.join("config.json");
    let options = [
        &case.left,
        &case.right,
        "--once",
        "--test",
        "--config",
        config.to_str().unwrap(),
    ];
    let (code, text) = case.run(&options, "");
    assert_eq!(code, Some(1));
    assert!(text.contains("Configuration illisible"));
    for invalid in [
        "{",
        "[]",
        r#"{"left_label": null}"#,
        r#"{"right_label": " "}"#,
        r#"{"left_label": "a\nb"}"#,
    ] {
        fs::write(&config, invalid).unwrap();
        assert_eq!(case.run(&options, "").0, Some(1), "{invalid}");
    }
    // Avec BOM, et l'autre libellé par défaut.
    fs::write(&config, "\u{feff}{\"left_label\": \" serveur \"}").unwrap();
    assert!(case.run(&options, "").1.contains("serveur <-> Droite"));
    case.folder.file(
        "données/SudGit/sud_folder_sync_config.json",
        br#"{"right_label": "local"}"#,
    );
    let (_, text) = case.run(&options[..4], "");
    assert!(text.contains("Gauche <-> local"), "{text}");
}

#[test]
fn options_et_dossiers_refuses() {
    let case = Case::new("folder_refus");
    case.folder.file("gauche/sous/x", b"x");
    let nested = format!("{}/sous", case.left);
    let missing = format!("{}/absent", case.left);
    let other_spelling = format!("{}/../gauche", case.right);
    for (arguments, code, message) in [
        (&["--live", "--once"][..], 2, "--once"),
        (
            &["--trash-retention-days", "0"],
            2,
            "--trash-retention-days",
        ),
        (&["--direction", "invalide"], 2, "invalide"),
        (
            &[&case.left, &case.left, "--once"],
            1,
            "doivent être différents",
        ),
        (
            &[&case.left, &other_spelling, "--once"],
            1,
            "doivent être différents",
        ),
        (&[&case.left, &nested, "--once"], 1, "imbriqués"),
        (&[&nested, &case.left, "--once"], 1, "imbriqués"),
        (&[&case.left, &missing, "--once"], 1, "n'existe pas"),
    ] {
        let (actual, text) = case.run(arguments, "");
        assert_eq!(actual, Some(code), "{text}");
        assert!(text.contains(message), "{text}");
    }
}

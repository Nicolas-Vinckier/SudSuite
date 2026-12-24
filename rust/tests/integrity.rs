//! Tests de Sud Integrity, repris de la suite Python.

mod common;

use std::fs;
use std::path::PathBuf;

use common::{run, Folder};
use serde_json::{json, Value};

struct Case {
    folder: Folder,
    root: String,
    manifest: PathBuf,
}

impl Case {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        folder.file("données/z.txt", b"test");
        folder.file("données/A/é.txt", "é".as_bytes());
        let root = folder.path.join("données").to_str().unwrap().to_string();
        let manifest = folder.path.join("manifeste.json");
        Case {
            folder,
            root,
            manifest,
        }
    }

    fn create(&self) -> (Option<i32>, String) {
        let output = self.manifest.to_str().unwrap();
        run(
            &["security", "integrity", "create", &self.root, "-o", output],
            "",
        )
    }

    fn verify(&self, options: &[&str]) -> (Option<i32>, String) {
        let manifest = self.manifest.to_str().unwrap();
        let base = [
            "security",
            "integrity",
            "verify",
            manifest,
            "--root",
            &self.root,
        ];
        run(&[&base, options].concat(), "")
    }

    fn data(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.manifest).unwrap()).unwrap()
    }
}

#[test]
fn contenu_trie_et_dossiers_techniques_ignores() {
    let case = Case::new("contenu");
    for directory in [".git", "node_modules", "__pycache__"] {
        case.folder
            .file(&format!("données/{directory}/ignoré.txt"), b"x");
    }
    let (code, text) = case.create();
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("2 fichier(s) enregistrés"));
    let data = case.data();
    assert_eq!(data["format"], "sudsuite-integrity-v1");
    assert_eq!(data["algorithm"], "sha256");
    assert_eq!(data["root_name"], "données");
    assert_eq!(data["file_count"], 2);
    assert_eq!(data["files"][0]["path"], "A/é.txt");
    assert_eq!(data["files"][0]["size"], 2);
    assert_eq!(data["files"][1]["path"], "z.txt");
    assert_eq!(
        data["files"][1]["sha256"],
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
    );
    let (code, text) = case.verify(&[]);
    assert_eq!(code, Some(0));
    assert!(text.contains("Fichiers intacts : 2/2") && text.contains("Intégrité confirmée"));
}

#[test]
fn modification_suppression_et_ajout() {
    let case = Case::new("differences");
    case.create();
    case.folder.file("données/z.txt", b"TEST"); // même taille
    fs::remove_file(case.folder.path.join("données/A/é.txt")).unwrap();
    case.folder.file("données/nouveau.txt", b"x");
    let (code, text) = case.verify(&[]);
    assert_eq!(code, Some(1));
    for expected in [
        "Fichiers intacts : 0/2",
        "Absents : 1",
        "Modifiés : 1",
        "z.txt — Empreinte SHA-256 différente",
        "Nouveaux : 1",
    ] {
        assert!(text.contains(expected), "{expected}");
    }
    let (_, text) = case.verify(&["--ignore-new"]);
    assert!(!text.contains("Nouveaux"));
    case.folder.file("données/z.txt", b"plus long");
    assert!(case.verify(&[]).1.contains("Taille attendue 4, obtenue 9"));
}

#[test]
fn manifeste_dans_le_dossier_controle() {
    let mut case = Case::new("interne");
    case.manifest = PathBuf::from(&case.root).join("inventaire.json");
    for _ in 0..2 {
        case.create();
        assert_eq!(case.data()["file_count"], 2);
        assert_eq!(case.verify(&[]).0, Some(0));
    }
}

#[test]
fn manifestes_malformes_ou_dangereux() {
    let case = Case::new("malformes");
    case.create();
    let data = case.data();
    let entry = data["files"][1].clone();
    let with = |key: &str, value: Value| {
        let mut copy = data.clone();
        copy[key] = value;
        copy
    };
    let mut payloads = vec![
        json!([]),
        with("format", json!("inconnu")),
        with("algorithm", json!("sha1")),
        with("files", json!({})),
        with("files", json!([0])),
        with("files", json!([entry, entry])),
    ];
    for path in [
        json!(null),
        json!("."),
        json!(""),
        json!("/ailleurs"),
        json!("../ailleurs"),
        json!("A/../../x"),
    ] {
        let mut copy = entry.clone();
        copy["path"] = path;
        payloads.push(with("files", json!([copy])));
    }
    if cfg!(windows) {
        for path in [
            "C:\\Windows\\win.ini",
            "..\\manifeste.json",
            "\\\\serveur\\partage\\x",
        ] {
            let mut copy = entry.clone();
            copy["path"] = json!(path);
            payloads.push(with("files", json!([copy])));
        }
    }
    for payload in payloads {
        fs::write(&case.manifest, payload.to_string()).unwrap();
        let (code, text) = case.verify(&[]);
        assert_eq!(code, Some(2), "{payload}\n{text}");
    }
    fs::write(&case.manifest, "{").unwrap();
    assert!(case.verify(&[]).1.contains("Manifeste JSON invalide"));
}

#[test]
fn mode_interactif_et_annulations() {
    let case = Case::new("interactif");
    let command = ["security", "integrity"];
    let (code, text) = run(&command, &format!(" 1 \n\"{}\"\n", case.root));
    assert_eq!(code, Some(0), "{text}");
    let created: Vec<_> = fs::read_dir(&case.folder.path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("_Integrity_"))
        .collect();
    assert_eq!(created.len(), 1);
    let manifest = created[0].to_str().unwrap();
    let (code, text) = run(&command, &format!("2\n{manifest}\n{}\n", case.root));
    assert_eq!(code, Some(0));
    assert!(text.contains("Fichiers intacts : 2/2"));
    for answers in ["0\n", "1\n0\n", "2\n\n", &format!("2\n{manifest}\n0\n")] {
        assert_eq!(run(&command, answers).0, Some(0));
    }
    let (code, text) = run(&command, "");
    assert_eq!(code, Some(130));
    assert!(text.contains("Interrompu"));
}

#[test]
fn chemins_et_options_invalides() {
    let case = Case::new("invalides");
    let missing = case.folder.path.join("absent");
    let missing = missing.to_str().unwrap();
    let tool = |arguments: &[&str]| run(&[&["security", "integrity"], arguments].concat(), "");
    for (arguments, code, message) in [
        (&["create", missing][..], 2, "Dossier invalide"),
        (&["verify", missing], 2, "Manifeste introuvable"),
        (
            &["create", &case.root, "-o", &case.root],
            2,
            "Impossible de créer le manifeste",
        ),
        (&["create", "--inconnue"], 2, "--inconnue"),
        (&["verify", "--help"], 0, "--ignore-new"),
    ] {
        let (actual, text) = tool(arguments);
        assert_eq!(actual, Some(code), "{text}");
        assert!(text.contains(message), "{text}");
    }
}

//! Tests de la commande Sud Sorting.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use common::{run_with, Folder, DATED};

const CONFIG: &str = "données/SudMedia/configs/image_sorting_config.json";

struct Case {
    folder: Folder,
}

impl Case {
    fn new(name: &str) -> Self {
        Case {
            folder: Folder::new(name),
        }
    }

    fn path(&self, name: &str) -> String {
        self.folder.path.join(name).to_str().unwrap().to_string()
    }

    fn configure(&self, source: &str, destination: &str, mode: &str) {
        let config = serde_json::json!({
            "source": source, "destination": destination,
            "mode_tri": mode, "format_nom": (mode == "nom").then_some("AAAAMMDD"),
        });
        self.folder.file(CONFIG, config.to_string().as_bytes());
    }

    /// Lance l'outil sans jamais toucher à la configuration réelle.
    fn run(&self, answers: &str) -> (Option<i32>, String) {
        let data = self.path("données");
        run_with(
            &["media", "sorting"],
            answers,
            &[("SUDSUITE_DATA_DIR", &data)],
        )
    }

    fn exists(&self, name: &str) -> bool {
        self.folder.path.join(name).exists()
    }

    /// Contenus des images d'un dossier, sous-dossiers compris.
    fn contents(&self, name: &str) -> BTreeSet<String> {
        fn visit(folder: &Path, contents: &mut BTreeSet<String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, contents);
                } else {
                    contents.insert(fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut contents = BTreeSet::new();
        visit(&self.folder.path.join(name), &mut contents);
        contents
    }
}

#[test]
fn premiere_configuration_puis_format_demande_plus_tard() {
    let case = Case::new("sorting_config");
    let (source, destination) = (case.path("source"), case.path("destination"));
    let (code, text) = case.run(&format!("{source}\n\"{destination}\"\nx\n4\n"));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Choix invalide") && text.contains("lors du premier tri"));
    assert!(case.exists("source") && case.exists("destination/doublon"));

    case.folder.file("source/IMG_20240229.png", b"photo");
    let (code, text) = case.run("1\n O \n");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Format de date détecté : AAAAMMDD"));
    assert_eq!(
        fs::read(case.path("destination/2024/Février/IMG_20240229.png")).unwrap(),
        b"photo"
    );
    assert!(!case.exists("source/IMG_20240229.png"));
    assert!(fs::read_to_string(case.path(CONFIG))
        .unwrap()
        .contains("AAAAMMDD"));

    // Nouvelle configuration, avec un format choisi à la main.
    case.folder.file("source/31122023.png", b"x");
    let (_, text) = case.run(&format!("2\n{source}\n{destination}\n4\nn\n2\n"));
    assert!(
        case.exists("destination/2023/Décembre/31122023.png"),
        "{text}"
    );
}

#[test]
fn configuration_corrompue_et_date_de_prise_de_vue() {
    let case = Case::new("sorting_corrompue");
    case.folder.file(CONFIG, b"{");
    let photo = case.folder.file("source/sous/photo.MOV", b"x");
    let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_597_000_000);
    let file = fs::OpenOptions::new().write(true).open(photo).unwrap();
    file.set_modified(date).unwrap();
    drop(file);
    case.folder.file("source/prise.jpg", DATED);
    case.folder.file("source/2018-05-06 070809.png", b"nom");
    let (code, text) = case.run(&format!(
        "{}\n{}\n1\n",
        case.path("source"),
        case.path("tri")
    ));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("configuration invalide"));
    // Sans prise de vue, la date de modification prend le relais.
    assert!(case.exists("tri/2020/Août/photo.MOV"));
    assert!(case.exists("tri/2019/Juillet/prise.jpg"), "{text}");
    assert!(text.contains("Sans date de prise de vue : 2"), "{text}");
    assert!(case.exists("tri/2018/Mai/2018-05-06 070809.png"), "{text}");
    assert!(!case.exists("source/sous") && case.exists("source"));
}

#[test]
fn tri_et_restauration_sans_perte() {
    let case = Case::new("sorting_collisions");
    case.configure(&case.path("source"), &case.path("destination"), "nom");
    for folder in ["a", "b", "c"] {
        case.folder.file(
            &format!("source/{folder}/IMG_20240229.png"),
            folder.as_bytes(),
        );
    }
    case.folder.file("source/sans_date.png", b"inconnu");
    case.folder.file("source/.git/IMG_20240229.png", b"git");
    case.folder.file("source/notes.txt", b"notes");
    let (code, text) = case.run("1\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("3 fichier(s) média(s) classé(s)") && text.contains("• sans_date.png"));
    let set = |items: &[&str]| {
        items
            .iter()
            .map(|item| item.to_string())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(case.contents("destination"), set(&["a", "b", "c"]));
    assert!(case.exists("destination/doublon/Février/IMG_20240229_2.png"));
    assert!(!case.exists("source/a"));
    assert_eq!(case.contents("source"), set(&["inconnu", "git", "notes"]));

    case.folder.file("source/IMG_20240229.png", b"occupe");
    let (code, text) = case.run("3\n");
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        fs::read(case.path("source/IMG_20240229.png")).unwrap(),
        b"occupe"
    );
    assert_eq!(
        case.contents("source"),
        set(&["a", "b", "c", "inconnu", "git", "notes", "occupe"])
    );
    assert_eq!(fs::read_dir(case.path("destination")).unwrap().count(), 0);
}

#[test]
fn dossiers_imbriques_ou_absents_refuses() {
    let case = Case::new("sorting_refus");
    case.folder.file("source/IMG_20240229.png", b"x");
    let source = case.path("source");
    for (destination, action, message) in [
        (source.clone(), "1\n", "imbriqués"),
        (format!("{source}/tri"), "1\n", "imbriqués"),
        (
            case.folder.path.to_str().unwrap().to_string(),
            "3\n",
            "imbriqués",
        ),
        (case.path("absent"), "3\n", "n'existe pas"),
    ] {
        case.configure(&source, &destination, "nom");
        let (code, text) = case.run(action);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(message), "{text}");
        assert!(case.exists("source/IMG_20240229.png"));
    }
}

#[test]
fn nettoyage_complet_avec_confirmation_stricte() {
    let case = Case::new("sorting_nettoyage");
    let (source, destination) = (case.path("source"), case.path("destination"));
    case.configure(&source, &destination, "nom");
    case.folder.file("source/a.png", b"a");
    case.folder.file("source/facture.pdf", b"important");
    case.folder.file("destination/b.png", b"b");
    let (code, text) = case.run("4\noui\n");
    assert_eq!(code, Some(0));
    assert!(
        text.contains("3 fichiers seront") && text.contains("dont 1 qui ne sont ni"),
        "{text}"
    );
    assert!(
        case.exists("source/facture.pdf")
            && case.exists("destination/b.png")
            && case.exists(CONFIG)
    );
    let (code, text) = case.run("4\nOUI\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(!case.exists("source") && !case.exists("destination") && !case.exists(CONFIG));

    // Un dossier qui contient la configuration de SudSuite est refusé avant toute question.
    case.folder.file("autre/a.png", b"a");
    case.configure(
        &case.path("autre"),
        case.folder.path.to_str().unwrap(),
        "nom",
    );
    let (code, text) = case.run("4\nOUI\n");
    assert_eq!(code, Some(1));
    assert!(text.contains("Suppression refusée") && !text.contains("ABSOLUMENT"));
    assert!(case.exists("autre/a.png") && case.exists(CONFIG));
}

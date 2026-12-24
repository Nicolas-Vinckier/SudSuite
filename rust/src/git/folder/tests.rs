//! Tests du moteur, repris de la suite Python et complétés.

use std::env;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;
use crate::git::folder::live::Live;

struct Case {
    base: PathBuf,
    job: Job,
}

const OLD: u64 = 1_000_000_000;
const NEW: u64 = 1_100_000_000;

impl Case {
    fn new(name: &str) -> Self {
        let base = env::temp_dir().join(format!("sudsuite_sync_{name}_{}", std::process::id()));
        let (left, right) = (base.join("left"), base.join("right"));
        fs::create_dir_all(&left).unwrap();
        fs::create_dir_all(&right).unwrap();
        let job = Job {
            store: Store::new(base.join("state"), &left, &right),
            left,
            right,
            excluded: vec![".git".into()],
            prefer: Prefer::Newer,
            source: None,
            dry_run: false,
            propagate_deletes: false,
            retention_days: 30,
            verbose: false,
            labels: Labels {
                left: "Gauche".into(),
                right: "Droite".into(),
            },
        };
        Case { base, job }
    }

    fn put(&self, side: Side, name: &str, content: &str, seconds: u64) -> PathBuf {
        let path = self.job.root(side).join(name);
        write(&path, content, seconds);
        path
    }

    /// Mêmes fichiers des deux côtés et état enregistré.
    fn seed(&self, names: &[&str]) {
        for name in names {
            self.put(Side::Left, name, name, OLD);
            self.put(Side::Right, name, name, OLD);
        }
        assert_eq!(self.job.sync_once().unwrap().errors, 0);
    }

    fn read(&self, side: Side, name: &str) -> Option<String> {
        fs::read_to_string(self.job.root(side).join(name)).ok()
    }

    /// Fichiers créés sous le dossier d'état.
    fn stored(&self, folder: &str) -> Vec<PathBuf> {
        scan_folder(&self.base, &[])
            .unwrap()
            .into_values()
            .map(|info| info.relative)
            .filter(|path| path.starts_with(Path::new("state").join(folder)))
            .map(|path| self.base.join(path))
            .collect()
    }

    fn state(&self) -> Vec<u8> {
        fs::read(self.job.store.state_file()).unwrap()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn set_time(path: &Path, time: SystemTime) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

fn write(path: &Path, content: &str, seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    set_time(path, UNIX_EPOCH + Duration::from_secs(seconds));
}

fn info(files: &Files, name: &str) -> FileInfo {
    files
        .values()
        .find(|info| info.relative == Path::new(name))
        .unwrap()
        .clone()
}

#[test]
fn copie_dans_les_deux_sens_puis_stable() {
    let case = Case::new("deux_sens");
    case.put(Side::Left, "Sous/À gauche.txt", "gauche", OLD);
    case.put(Side::Right, "droite.txt", "droite", NEW);
    case.put(Side::Left, ".git/ignoré", "x", OLD);
    let stats = case.job.sync_once().unwrap();
    assert_eq!(
        (stats.copied_left_to_right, stats.copied_right_to_left),
        (1, 1)
    );
    assert_eq!(
        case.read(Side::Right, "Sous/À gauche.txt").unwrap(),
        "gauche"
    );
    assert_eq!(case.read(Side::Left, "droite.txt").unwrap(), "droite");
    assert!(!case.job.right.join(".git").exists());
    let copied = fs::metadata(case.job.left.join("droite.txt")).unwrap();
    assert_eq!(
        copied.modified().unwrap(),
        UNIX_EPOCH + Duration::from_secs(NEW)
    );
    let stats = case.job.sync_once().unwrap();
    assert_eq!((stats.changes(), stats.unchanged), (0, 2));
}

#[test]
fn choix_de_la_version_a_conserver() {
    for (prefer, expected) in [
        (Prefer::Left, "gauche"),
        (Prefer::Right, "droite"),
        (Prefer::Newer, "droite"),
    ] {
        let mut case = Case::new(expected);
        case.job.prefer = prefer;
        case.put(Side::Left, "partagé", "gauche", OLD);
        case.put(Side::Right, "partagé", "droite", NEW);
        assert_eq!(case.job.sync_once().unwrap().changes(), 1);
        for side in [Side::Left, Side::Right] {
            assert_eq!(case.read(side, "partagé").unwrap(), expected);
        }
    }
}

#[test]
fn suppression_avec_manifeste_et_restauration_possible() {
    for gone in [Side::Left, Side::Right] {
        let mut case = Case::new(&format!("suppression_{}", gone.name()));
        let kept = gone.other();
        case.job.propagate_deletes = true;
        case.seed(&["garder.txt", "sous dossier/retiré.txt"]);
        fs::remove_file(case.job.root(gone).join("sous dossier/retiré.txt")).unwrap();

        case.job.dry_run = true;
        let before = case.state();
        assert_eq!(case.job.sync_once().unwrap().changes(), 1);
        assert!(case.read(kept, "sous dossier/retiré.txt").is_some());
        assert!(case.stored("deletion_plans").is_empty() && case.stored("trash").is_empty());
        assert_eq!(case.state(), before);

        case.job.dry_run = false;
        let stats = case.job.sync_once().unwrap();
        let deleted = if kept == Side::Left {
            stats.deleted_left
        } else {
            stats.deleted_right
        };
        assert_eq!((deleted, stats.changes()), (1, 1));
        assert!(!case.job.root(kept).join("sous dossier").exists());
        assert!(case.read(kept, "garder.txt").is_some());
        let manifest = fs::read_to_string(&case.stored("deletion_plans")[0]).unwrap();
        assert!(manifest.contains(&format!("{} | sous dossier", kept.name())));
        assert!(manifest.contains("# Gauche : "));
        let trash = case.stored("trash");
        assert_eq!(trash.len(), 1);
        assert_eq!(
            fs::read_to_string(&trash[0]).unwrap(),
            "sous dossier/retiré.txt"
        );
    }
}

#[test]
fn sans_option_un_fichier_supprime_est_recopie() {
    let case = Case::new("sans_delete");
    case.seed(&["a", "b"]);
    fs::remove_file(case.job.right.join("a")).unwrap();
    assert_eq!(case.job.sync_once().unwrap().copied_left_to_right, 1);
    assert!(case.read(Side::Right, "a").is_some());
}

#[test]
fn suppression_totale_bloquee_sans_toucher_a_l_etat() {
    for source in [None, Some(Side::Left)] {
        let mut case = Case::new(if source.is_some() {
            "totale_sens"
        } else {
            "totale"
        });
        case.job.propagate_deletes = true;
        case.seed(&["a.txt", "b.txt"]);
        case.job.source = source;
        let before = case.state();
        for name in ["a.txt", "b.txt"] {
            fs::remove_file(case.job.left.join(name)).unwrap();
        }
        let error = case.job.sync_once().unwrap_err().to_string();
        assert!(error.contains("Suppression totale bloquée côté Droite (2 fichiers)"));
        assert!(case.read(Side::Right, "a.txt").is_some());
        assert_eq!(case.state(), before);
        assert_eq!(case.stored("deletion_plans").len(), 1);
    }
}

#[test]
fn dossier_disparu_ne_supprime_rien() {
    let mut case = Case::new("disparu");
    case.job.propagate_deletes = true;
    case.seed(&["a", "b"]);
    fs::remove_dir_all(&case.job.left).unwrap();
    let error = case.job.sync_once().unwrap_err().to_string();
    assert!(error.contains("Dossier inaccessible"));
    assert!(case.read(Side::Right, "a").is_some() && case.read(Side::Right, "b").is_some());
}

#[test]
fn sens_unique_source_de_reference() {
    for source in [Side::Left, Side::Right] {
        let mut case = Case::new(&format!("sens_{}", source.name()));
        let target = source.other();
        case.job.source = Some(source);
        case.job.propagate_deletes = true;
        case.job.prefer = if source == Side::Left {
            Prefer::Right
        } else {
            Prefer::Left
        };
        case.put(source, "partagé", "source", OLD);
        case.put(target, "partagé", "destination plus récente", NEW);
        case.put(source, "nouveau", "à copier", OLD);
        case.put(target, "seul", "à laisser", OLD);
        assert_eq!(case.job.sync_once().unwrap().changes(), 2);
        assert_eq!(case.read(target, "partagé").unwrap(), "source");
        assert_eq!(case.read(source, "partagé").unwrap(), "source");
        // Le fichier propre à la destination survit à tous les passages.
        for _ in 0..2 {
            assert_eq!(case.job.sync_once().unwrap().changes(), 0);
        }
        assert!(case.read(target, "seul").is_some() && case.read(source, "seul").is_none());

        // Supprimé à la source : propagé. Supprimé à destination : recopié.
        fs::remove_file(case.job.root(source).join("partagé")).unwrap();
        fs::remove_file(case.job.root(target).join("nouveau")).unwrap();
        assert_eq!(case.job.sync_once().unwrap().changes(), 2);
        assert!(case.read(target, "partagé").is_none());
        assert!(case.read(target, "nouveau").is_some() && case.read(source, "nouveau").is_some());
    }
}

#[test]
fn fichier_arrive_pendant_la_synchro_jamais_pris_pour_une_suppression() {
    let mut case = Case::new("arrivee");
    case.job.propagate_deletes = true;
    case.seed(&["a", "b"]);
    // Le nouveau fichier apparaît juste avant l'enregistrement de l'état.
    case.put(Side::Left, "nouveau", "précieux", OLD);
    let (left, right) = case.job.scan().unwrap();
    case.job
        .store
        .save(&case.job.left, &case.job.right, &left, &right)
        .unwrap();
    let stats = case.job.sync_once().unwrap();
    assert_eq!((stats.deleted_left, stats.copied_left_to_right), (0, 1));
    assert_eq!(case.read(Side::Right, "nouveau").unwrap(), "précieux");
}

#[test]
fn destination_modifiee_depuis_le_scan_laissee_intacte() {
    let case = Case::new("course");
    let source = case.put(Side::Left, "a", "version source", NEW);
    case.put(Side::Right, "a", "ancienne", OLD);
    let right = scan_folder(&case.job.right, &[]).unwrap();
    let seen = info(&right, "a");
    case.put(Side::Right, "a", "modifiée entre-temps", NEW + 5);
    for expected in [Some(&seen), None] {
        let error = copy_file(&source, &case.job.right, Path::new("a"), expected).unwrap_err();
        assert!(error.to_string().contains("laissée intacte"));
    }
    assert_eq!(case.read(Side::Right, "a").unwrap(), "modifiée entre-temps");
    assert_eq!(fs::read_dir(&case.job.right).unwrap().count(), 1);
}

#[test]
fn echec_de_copie_compte_et_etat_conserve() {
    let case = Case::new("echec");
    case.seed(&["témoin"]);
    let before = case.state();
    // « x » est un fichier à gauche et un dossier à droite.
    case.put(Side::Left, "x", "fichier", OLD);
    case.put(Side::Right, "x/y", "dossier", OLD);
    case.put(Side::Right, "b", "b", OLD);
    let stats = case.job.sync_once().unwrap();
    assert_eq!((stats.errors, stats.copied_right_to_left), (2, 1));
    assert_eq!(case.read(Side::Left, "x").unwrap(), "fichier");
    assert_eq!(case.read(Side::Right, "x/y").unwrap(), "dossier");
    assert_eq!(case.state(), before);
}

#[test]
fn archivage_refuse_un_fichier_modifie_ou_deja_archive() {
    let case = Case::new("archive");
    case.put(Side::Left, "sous/a", "source", OLD);
    case.put(Side::Left, "sous/autre", "garder", OLD);
    let relative = Path::new("sous").join("a");
    let files = scan_folder(&case.job.left, &[]).unwrap();
    let seen = info(&files, relative.to_str().unwrap());
    let trash = case.base.join("tampon");
    assert!(archive_file(&seen, &case.job.right, Side::Right, &trash).is_err());
    case.put(Side::Left, "sous/a", "autres", NEW);
    assert!(archive_file(&seen, &case.job.left, Side::Left, &trash).is_err());
    let files = scan_folder(&case.job.left, &[]).unwrap();
    let seen = info(&files, relative.to_str().unwrap());
    let collision = trash.join("left").join(&relative);
    write(&collision, "existant", OLD);
    assert!(archive_file(&seen, &case.job.left, Side::Left, &trash).is_err());
    assert_eq!(fs::read_to_string(&collision).unwrap(), "existant");
    fs::remove_file(&collision).unwrap();
    archive_file(&seen, &case.job.left, Side::Left, &trash).unwrap();
    assert_eq!(fs::read_to_string(&collision).unwrap(), "autres");
    assert!(case.read(Side::Left, "sous/autre").is_some());
}

#[test]
fn etat_illisible_ne_provoque_aucune_suppression() {
    let mut case = Case::new("etat");
    case.job.propagate_deletes = true;
    for content in [
        "",
        "{",
        "[]",
        r#"{"files": null}"#,
        r#"{"files": ["a"]}"#,
        r#"{"left": "x"}"#,
    ] {
        case.seed(&["a", "b"]);
        fs::write(case.job.store.state_file(), content).unwrap();
        fs::remove_file(case.job.right.join("a")).unwrap();
        let stats = case.job.sync_once().unwrap();
        assert_eq!(
            (stats.deleted_left, stats.copied_left_to_right),
            (0, 1),
            "{content}"
        );
    }
}

#[cfg(windows)]
#[test]
fn casse_ignoree_sous_windows() {
    let mut case = Case::new("casse");
    case.job.propagate_deletes = true;
    case.put(Side::Left, "Photo.JPG", "même", OLD);
    case.put(Side::Right, "photo.jpg", "même", OLD);
    let stats = case.job.sync_once().unwrap();
    assert_eq!((stats.changes(), stats.unchanged), (0, 1));
}

#[test]
fn purge_limitee_aux_lots_expires_de_la_paire() {
    let case = Case::new("purge");
    let run = case.job.store.new_deletion_run();
    let root = run.trash.parent().unwrap();
    let recent = root.join("récent/fichier");
    write(&recent, "x", OLD);
    write(&root.join("notes"), "x", OLD);
    let other = root.parent().unwrap().join("autre/lot/fichier");
    write(&other, "x", OLD);
    case.job.store.purge_expired_trash(1).unwrap();
    assert!(recent.exists() && root.join("notes").exists() && other.exists());
    std::thread::sleep(Duration::from_millis(20));
    case.job.store.purge_expired_trash(0).unwrap();
    assert!(!recent.exists() && root.join("notes").exists() && other.exists());
}

#[test]
fn live_ignore_les_dossiers_stables_et_voit_un_renommage() {
    let case = Case::new("live");
    case.put(Side::Left, "initial", "premier", OLD);
    let mut live = Live::default();
    // Copie, puis confirmation, puis plus rien à faire.
    assert!(live.pass(&case.job).unwrap());
    assert!(case.read(Side::Right, "initial").is_some());
    assert!(live.pass(&case.job).unwrap());
    assert!(!live.pass(&case.job).unwrap());
    // Même nombre de fichiers, même taille, mêmes dates.
    fs::rename(case.job.left.join("initial"), case.job.left.join("renommé")).unwrap();
    assert!(live.pass(&case.job).unwrap());
    assert!(case.read(Side::Right, "renommé").is_some());
}

#[test]
fn live_reessaie_apres_une_erreur() {
    let case = Case::new("live_erreur");
    case.put(Side::Left, "x", "fichier", OLD);
    case.put(Side::Right, "x/y", "dossier", OLD);
    let mut live = Live::default();
    for _ in 0..3 {
        assert!(live.pass(&case.job).unwrap());
    }
}

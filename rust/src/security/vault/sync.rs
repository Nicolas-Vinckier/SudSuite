//! Copie chiffrée d'un dossier et synchronisation dans les deux sens.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use fernet::Fernet;
use serde_json::{json, Map, Value};

use super::crypto::{decrypt_file, encrypt_file};
use crate::core::files::{atomic_write_json, unique_path};
use crate::core::interrupt;
use crate::core::stage;

const STATE_FILE: &str = ".sudvault_state.json";
pub const EXTENSION: &str = ".sud";
const IGNORED: [&str; 3] = [".git", "node_modules", "__pycache__"];
/// Écart sous lequel deux dates sont égales : les états sont en virgule flottante.
const TOLERANCE: f64 = 1e-5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Clear,
    Encrypted,
}

/// Dates de modification par chemin relatif clair, séparé par des `/`.
type Files = BTreeMap<String, f64>;

fn modified(path: &Path) -> io::Result<f64> {
    let time = fs::metadata(path)?.modified()?;
    Ok(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs() as f64 + f64::from(after.subsec_nanos()) * 1e-9,
        Err(before) => -before.duration().as_secs_f64(),
    })
}

/// Parcourt un dossier. Toute erreur interrompt : un dossier à moitié lu ferait
/// passer des fichiers présents pour supprimés.
pub fn scan(root: &Path, kind: Kind) -> io::Result<Files> {
    fn visit(folder: &Path, prefix: &str, kind: Kind, files: &mut Files) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name().into_string().map_err(|name| {
                io::Error::other(format!("Nom de fichier illisible : {}", name.display()))
            })?;
            if file_type.is_dir() {
                if !IGNORED.contains(&&*name) {
                    visit(&entry.path(), &format!("{prefix}{name}/"), kind, files)?;
                }
                continue;
            }
            let temporary = name.starts_with('.') && name.ends_with(".tmp");
            if temporary || (file_type.is_symlink() && entry.path().is_dir()) {
                continue;
            }
            let clear_name = match kind {
                Kind::Clear if name == STATE_FILE => continue,
                Kind::Clear => &*name,
                Kind::Encrypted => match name.strip_suffix(EXTENSION) {
                    Some(name) if !name.is_empty() => name,
                    _ => continue,
                },
            };
            files.insert(format!("{prefix}{clear_name}"), modified(&entry.path())?);
        }
        Ok(())
    }
    let mut files = Files::new();
    visit(root, "", kind, &mut files).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{} est illisible : {error}", root.display()),
        )
    })?;
    Ok(files)
}

pub fn clear_path(folder: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(folder.to_path_buf(), |path, name| path.join(name))
}

pub fn encrypted_path(folder: &Path, relative: &str) -> PathBuf {
    clear_path(folder, &format!("{relative}{EXTENSION}"))
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Dates {
    local: f64,
    cloud: f64,
}

#[derive(Debug, Default, PartialEq)]
pub struct State(BTreeMap<String, Dates>);

impl State {
    /// Un état absent ou invalide est vide : aucune suppression n'en est déduite.
    pub fn load(local: &Path) -> State {
        let data = fs::read(local.join(STATE_FILE)).unwrap_or_default();
        let Ok(Value::Object(values)) = serde_json::from_slice(&data) else {
            return State::default();
        };
        let date = |value: &Value, key| value.get(key).and_then(Value::as_f64);
        State(
            values
                .iter()
                .filter_map(|(path, value)| {
                    let dates = Dates {
                        local: date(value, "local_mtime")?,
                        cloud: date(value, "cloud_mtime")?,
                    };
                    Some((path.clone(), dates))
                })
                .collect(),
        )
    }

    pub fn save(&self, local: &Path) -> io::Result<()> {
        let values: Map<String, Value> = self
            .0
            .iter()
            .map(|(path, dates)| {
                let dates = json!({"local_mtime": dates.local, "cloud_mtime": dates.cloud});
                (path.clone(), dates)
            })
            .collect();
        atomic_write_json(&local.join(STATE_FILE), &Value::Object(values))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    AddEncrypted,
    AddDecrypted,
    UpdateEncrypted,
    UpdateDecrypted,
    DeleteLocal,
    DeleteCloud,
    /// Les deux copies ont changé : la version du cloud est gardée à part.
    Conflict,
}

pub struct Sync<'a> {
    pub key: &'a Fernet,
    pub local: &'a Path,
    pub cloud: &'a Path,
}

impl Sync<'_> {
    /// Une passe complète ; renvoie `true` si l'état a changé.
    pub fn step(
        &self,
        state: &mut State,
        report: &mut dyn FnMut(&str, Result<Event, &io::Error>),
    ) -> io::Result<bool> {
        let local = scan(self.local, Kind::Clear)?;
        let cloud = scan(self.cloud, Kind::Encrypted)?;
        for (files, others, folder) in [(&local, &cloud, self.local), (&cloud, &local, self.cloud)]
        {
            let lost = others
                .keys()
                .filter(|path| state.0.contains_key(*path))
                .count();
            if files.is_empty() && lost > 0 {
                return Err(io::Error::other(format!(
                    "Suppression totale bloquée : {} est vide alors que {lost} fichier(s) y \
                     étaient synchronisés. Vérifiez que le disque ou le cloud est bien connecté. \
                     Rien n'a été supprimé.",
                    folder.display()
                )));
            }
        }
        stage::plan(0, 0, 0);
        let mut changed = false;
        let paths: BTreeSet<&String> = local.keys().chain(cloud.keys()).collect();
        for path in &paths {
            if interrupt::requested() {
                return Ok(changed);
            }
            let dates = (local.get(*path).copied(), cloud.get(*path).copied());
            match self.sync_path(path, dates, state, report) {
                Ok(updated) => changed |= updated,
                Err(error) => report(path, Err(&error)),
            }
        }
        let known = state.0.len();
        state.0.retain(|path, _| paths.contains(path));
        Ok(changed || state.0.len() != known)
    }

    fn sync_path(
        &self,
        path: &str,
        dates: (Option<f64>, Option<f64>),
        state: &mut State,
        report: &mut dyn FnMut(&str, Result<Event, &io::Error>),
    ) -> io::Result<bool> {
        let local_file = clear_path(self.local, path);
        let cloud_file = encrypted_path(self.cloud, path);
        let known = state.0.get(path).copied();
        let newer = |date: f64, known: f64| date > known + TOLERANCE;
        let encrypt = match (dates, known) {
            // Une copie supprimée : l'autre l'est aussi, sauf si elle a changé depuis.
            ((Some(local), None), Some(known)) if !newer(local, known.local) => {
                report(path, Ok(Event::DeleteLocal));
                fs::remove_file(&local_file)?;
                state.0.remove(path);
                return Ok(true);
            }
            ((None, Some(cloud)), Some(known)) if !newer(cloud, known.cloud) => {
                report(path, Ok(Event::DeleteCloud));
                fs::remove_file(&cloud_file)?;
                state.0.remove(path);
                return Ok(true);
            }
            ((Some(_), None), _) => {
                report(path, Ok(Event::AddEncrypted));
                true
            }
            ((None, _), _) => {
                report(path, Ok(Event::AddDecrypted));
                false
            }
            ((Some(local), Some(cloud)), None) => {
                state.0.insert(path.to_string(), Dates { local, cloud });
                return Ok(true);
            }
            ((Some(local), Some(cloud)), Some(known)) => {
                match (newer(local, known.local), newer(cloud, known.cloud)) {
                    (false, false) => return Ok(false),
                    (false, true) => {
                        report(path, Ok(Event::UpdateDecrypted));
                        false
                    }
                    (true, cloud_changed) => {
                        if cloud_changed {
                            report(path, Ok(Event::Conflict));
                            decrypt_file(self.key, &cloud_file, &conflict_path(&local_file))?;
                        }
                        report(path, Ok(Event::UpdateEncrypted));
                        true
                    }
                }
            }
        };
        // La date de la source est lue avant le transfert : une modification
        // faite pendant celui-ci sera vue au passage suivant.
        let dates = if encrypt {
            let local = modified(&local_file)?;
            encrypt_file(self.key, &local_file, &cloud_file)?;
            Dates {
                local,
                cloud: modified(&cloud_file)?,
            }
        } else {
            let cloud = modified(&cloud_file)?;
            decrypt_file(self.key, &cloud_file, &local_file)?;
            Dates {
                local: modified(&local_file)?,
                cloud,
            }
        };
        state.0.insert(path.to_string(), dates);
        Ok(true)
    }
}

/// `rapport.txt` devient `rapport (conflit cloud).txt`.
fn conflict_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    unique_path(&path.with_file_name(format!("{stem} (conflit cloud){extension}")))
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::time::Duration;

    use super::*;

    struct Case {
        base: PathBuf,
        key: Fernet,
        state: State,
        events: Vec<(String, Option<Event>)>,
    }

    impl Case {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("sudsuite_vault_{name}_{}", std::process::id()));
            for folder in ["local", "cloud"] {
                fs::create_dir_all(base.join(folder)).unwrap();
            }
            Case {
                base,
                key: Fernet::new(&Fernet::generate_key()).unwrap(),
                state: State::default(),
                events: Vec::new(),
            }
        }

        fn step(&mut self) -> io::Result<bool> {
            self.events.clear();
            let (local, cloud) = (self.base.join("local"), self.base.join("cloud"));
            let sync = Sync {
                key: &self.key,
                local: &local,
                cloud: &cloud,
            };
            let events = &mut self.events;
            sync.step(&mut self.state, &mut |path, event| {
                events.push((path.into(), event.ok()))
            })
        }

        fn local(&self, name: &str) -> PathBuf {
            clear_path(&self.base.join("local"), name)
        }

        fn cloud(&self, name: &str) -> PathBuf {
            encrypted_path(&self.base.join("cloud"), name)
        }

        fn write(&self, name: &str, text: &str, later: u64) {
            write(&self.local(name), text, later);
        }

        /// Dépose une version chiffrée comme le ferait l'autre ordinateur.
        fn write_cloud(&self, name: &str, text: &str, later: u64) {
            let clear = self.base.join("clair");
            write(&clear, text, 0);
            encrypt_file(&self.key, &clear, &self.cloud(name)).unwrap();
            postpone(&self.cloud(name), later);
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.local(name)).unwrap()
        }

        fn read_cloud(&self, name: &str) -> String {
            let clear = self.base.join("clair");
            decrypt_file(&self.key, &self.cloud(name), &clear).unwrap();
            fs::read_to_string(clear).unwrap()
        }
    }

    impl Drop for Case {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn postpone(path: &Path, seconds: u64) {
        let time = fs::metadata(path).unwrap().modified().unwrap() + Duration::from_secs(seconds);
        OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn write(path: &Path, text: &str, later: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        postpone(path, later);
    }

    #[test]
    fn modifications_puis_suppression_dans_les_deux_sens() {
        let mut case = Case::new("sens");
        case.write("sous/é.txt", "un", 0);
        case.write("témoin", "témoin", 0);
        assert!(case.step().unwrap());
        assert_eq!(
            case.events[0],
            ("sous/é.txt".into(), Some(Event::AddEncrypted))
        );
        case.state.save(&case.base.join("local")).unwrap();
        let loaded = State::load(&case.base.join("local"));
        assert_eq!(loaded, case.state);
        assert!(!case.step().unwrap());

        case.write("sous/é.txt", "deux", 10);
        case.step().unwrap();
        assert_eq!(
            case.events,
            [("sous/é.txt".into(), Some(Event::UpdateEncrypted))]
        );
        assert_eq!(case.read_cloud("sous/é.txt"), "deux");
        case.write_cloud("sous/é.txt", "trois", 20);
        case.step().unwrap();
        assert_eq!(
            case.events,
            [("sous/é.txt".into(), Some(Event::UpdateDecrypted))]
        );
        assert_eq!(case.read("sous/é.txt"), "trois");

        fs::remove_file(case.local("sous/é.txt")).unwrap();
        case.step().unwrap();
        assert_eq!(
            case.events,
            [("sous/é.txt".into(), Some(Event::DeleteCloud))]
        );
        assert!(!case.cloud("sous/é.txt").exists());
        case.write_cloud("nouveau", "x", 0);
        case.step().unwrap();
        assert_eq!(case.read("nouveau"), "x");
        fs::remove_file(case.cloud("nouveau")).unwrap();
        case.step().unwrap();
        assert_eq!(case.events, [("nouveau".into(), Some(Event::DeleteLocal))]);
        assert!(!case.local("nouveau").exists());
        assert!(!case.step().unwrap());
    }

    #[test]
    fn dossier_vide_ou_absent_ne_supprime_rien() {
        let mut case = Case::new("vide");
        case.write("a", "a", 0);
        case.write("b", "b", 0);
        case.step().unwrap();
        for folder in ["cloud", "local"] {
            let (path, aside) = (case.base.join(folder), case.base.join("aside"));
            fs::rename(&path, &aside).unwrap();
            assert!(case.step().is_err());
            fs::create_dir(&path).unwrap();
            assert!(case
                .step()
                .unwrap_err()
                .to_string()
                .contains("Suppression totale bloquée"));
            fs::remove_dir(&path).unwrap();
            fs::rename(&aside, &path).unwrap();
        }
        assert!(!case.step().unwrap());
        assert_eq!(
            (case.read("a"), case.read_cloud("b")),
            ("a".into(), "b".into())
        );
    }

    #[test]
    fn modification_jamais_perdue() {
        let mut case = Case::new("conflit");
        for name in ["a.txt", "b", "témoin"] {
            case.write(name, "initial", 0);
        }
        case.step().unwrap();
        // Supprimé d'un côté mais modifié de l'autre : la modification gagne.
        fs::remove_file(case.cloud("b")).unwrap();
        case.write("b", "modifié", 10);
        // Modifié des deux côtés : les deux versions sont gardées.
        case.write("a.txt", "local", 10);
        case.write_cloud("a.txt", "distant", 10);
        case.step().unwrap();
        assert_eq!(case.read_cloud("b"), "modifié");
        assert_eq!(
            (case.read("a.txt"), case.read_cloud("a.txt")),
            ("local".into(), "local".into())
        );
        assert_eq!(case.read("a (conflit cloud).txt"), "distant");
        case.step().unwrap();
        assert_eq!(case.read_cloud("a (conflit cloud).txt"), "distant");
        assert!(!case.step().unwrap());
    }

    #[test]
    fn transfert_echoue_puis_repris_et_fichiers_ignores() {
        let mut case = Case::new("echec");
        for name in [".git/x", "node_modules/x", ".écriture.tmp"] {
            case.write(name, "ignoré", 0);
            write(&case.cloud(name), "ignoré", 0);
        }
        fs::remove_file(case.cloud(".écriture.tmp")).unwrap();
        write(&case.base.join("cloud/sans-extension"), "ignoré", 0);
        case.write(STATE_FILE, "[]", 0);
        assert_eq!(State::load(&case.base.join("local")), State::default());
        assert!(!case.step().unwrap());
        assert!(case.events.is_empty());

        write(&case.cloud("a"), "corrompu", 0);
        assert!(!case.step().unwrap());
        assert_eq!(case.events[1], ("a".into(), None));
        assert!(!case.local("a").exists() && case.state.is_empty());
        case.write_cloud("a", "réparé", 0);
        assert!(case.step().unwrap());
        assert_eq!(case.read("a"), "réparé");
    }

    #[test]
    fn etat_ecrit_par_python() {
        let mut case = Case::new("python");
        case.write("a", "a", 0);
        case.write_cloud("a", "a", 0);
        case.step().unwrap();
        let dates = case.state.0["a"];
        let text = format!(
            r#"{{"a": {{"cloud_mtime": {:?}, "local_mtime": {:?}}}, "fantôme": {{"local_mtime": 1.0, "cloud_mtime": 1.0}}}}"#,
            dates.cloud, dates.local
        );
        fs::write(case.local(STATE_FILE), text).unwrap();
        case.state = State::load(&case.base.join("local"));
        // Seul le fichier disparu des deux côtés quitte l'état.
        assert!(case.step().unwrap());
        assert!(case.events.is_empty());
        assert_eq!(case.state.0.len(), 1);
    }
}

//! Dossier où la fenêtre range les résultats, avec un sous-dossier par outil.
//!
//! Le terminal et les scripts n'en tiennent pas compte : ils écrivent à côté
//! des originaux ou dans le dossier courant.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::files::{atomic_write_json, unique_path};
use super::install::{setting, settings_file};
use super::stage;

const FILE: &str = "window.json";

/// Dossier personnel de Windows, même déplacé (OneDrive, autre disque).
/// `key` est son nom dans le registre.
pub fn user_folder(key: &str, name: &str) -> PathBuf {
    let test = setting("SUDSUITE_TEST_FOLDERS", "");
    if !test.is_empty() {
        return Path::new(&test).join(name);
    }
    let profile = env::var("USERPROFILE").unwrap_or_default();
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        const FOLDERS: &str =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders";
        let folder = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(FOLDERS)
            .and_then(|folders| folders.get_value::<String, _>(key));
        if let Ok(folder) = folder {
            // Windows n'y utilise que cette variable.
            return folder.replace("%USERPROFILE%", &profile).into();
        }
    }
    #[cfg(not(windows))]
    let _ = key;
    Path::new(&profile).join(name)
}

pub fn documents() -> PathBuf {
    user_folder("Personal", "Documents")
}

/// Dossier proposé à l'installation.
pub fn proposed() -> PathBuf {
    documents().join("SudSuite")
}

fn read() -> Value {
    fs::read(settings_file(FILE))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

/// Dossier choisi, ou `None` pour écrire à côté des originaux.
pub fn chosen() -> Option<PathBuf> {
    read()["results"].as_str().map(PathBuf::from)
}

/// Vrai si l'utilisateur a déjà décidé où vont les résultats.
pub fn is_decided() -> bool {
    read().get("results").is_some()
}

/// Change un réglage de la fenêtre, sans perdre les autres.
fn set(key: &str, value: Value) -> io::Result<()> {
    let mut settings = read();
    if !settings.is_object() {
        settings = json!({});
    }
    settings[key] = value;
    atomic_write_json(&settings_file(FILE), &settings)
}

pub fn choose(folder: Option<&Path>) -> io::Result<()> {
    set("results", json!(folder.map(Path::to_string_lossy)))
}

/// Vrai si la fenêtre installée se met à jour sans demander.
pub fn updates_alone() -> bool {
    read()["update"].as_bool().unwrap_or(true)
}

pub fn set_updates_alone(alone: bool) -> io::Result<()> {
    set("update", json!(alone))
}

/// Sous-dossier de l'outil, si les résultats sont réunis.
pub fn folder(task: &str) -> Option<PathBuf> {
    if !stage::windowed() {
        return None;
    }
    chosen().map(|root| root.join(task))
}

/// Comme `folder`, avec un nouveau dossier au nom de l'élément traité.
pub fn folder_for(task: &str, source: &Path) -> Option<PathBuf> {
    folder(task).map(|folder| inside(&folder, source))
}

fn inside(folder: &Path, source: &Path) -> PathBuf {
    let name = if source.is_dir() {
        source.file_name()
    } else {
        source.file_stem()
    };
    // La racine d'un disque n'a pas de nom.
    name.map_or_else(
        || folder.to_path_buf(),
        |name| unique_path(&folder.join(name)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_dossier_par_traitement() {
        let base = env::temp_dir().join(format!("sudsuite_sorties_{}", std::process::id()));
        let source = base.join("été.2024");
        fs::create_dir_all(&source).unwrap();
        let results = base.join("Images converties");
        assert_eq!(inside(&results, &source), results.join("été.2024"));
        fs::create_dir_all(results.join("été.2024")).unwrap();
        assert_ne!(inside(&results, &source), results.join("été.2024"));
        assert_eq!(inside(&results, &base.join("a.pdf")), results.join("a"));
        assert_eq!(inside(&results, Path::new("C:\\")), results);
        // Hors de la fenêtre, rien ne change.
        assert_eq!(folder("Images converties"), None);
        fs::remove_dir_all(base).unwrap();
    }
}

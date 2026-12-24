//! Liste des dépôts et réglages, au même format que la version Python.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::command::is_git_repo;
use super::symbols::{use_emojis, ERROR};
use crate::core::files::atomic_write_json;
use crate::core::launcher::data_folder;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub path: String,
    /// Vide : branche détectée automatiquement.
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub repos: Vec<Repo>,
    pub interval: u64,
    pub workers: usize,
    pub emojis: bool,
    /// Clés inconnues, conservées telles quelles.
    others: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            repos: Vec::new(),
            interval: 60,
            workers: 5,
            emojis: true,
            others: Map::new(),
        }
    }
}

fn config_file() -> PathBuf {
    data_folder("SudGit").join("sud_git_config.json")
}

fn parse_repo(value: &Value) -> Option<Repo> {
    Some(Repo {
        path: value.get("chemin")?.as_str()?.to_string(),
        branch: match value.get("branche") {
            None | Some(Value::Null) => String::new(),
            Some(branch) => branch.as_str()?.to_string(),
        },
    })
}

impl Config {
    fn parse(data: &[u8]) -> Option<Config> {
        let Value::Object(mut values) = serde_json::from_slice(data).ok()? else {
            return None;
        };
        let default = Config::default();
        Some(Config {
            repos: match values.remove("depots") {
                None => Vec::new(),
                Some(repos) => repos
                    .as_array()?
                    .iter()
                    .map(parse_repo)
                    .collect::<Option<_>>()?,
            },
            interval: match values.remove("intervalle") {
                None => default.interval,
                Some(value) => value.as_u64()?.max(1),
            },
            workers: match values.remove("parallelisme") {
                None => default.workers,
                Some(value) => value.as_u64()?.clamp(1, 64) as usize,
            },
            emojis: match values.remove("use_emojis") {
                None => default.emojis,
                Some(value) => value.as_bool()?,
            },
            others: values,
        })
    }

    pub fn load() -> io::Result<Config> {
        let config = match fs::read(config_file()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Config::default(),
            data => Config::parse(&data?).ok_or_else(|| {
                // Repartir de zéro effacerait la liste à la prochaine sauvegarde.
                io::Error::other(format!(
                    "Configuration illisible, corrigez ou supprimez ce fichier : {}",
                    config_file().display()
                ))
            })?,
        };
        use_emojis(config.emojis);
        Ok(config)
    }

    pub fn save(&self) {
        let mut values = self.others.clone();
        let repos: Vec<Value> = self
            .repos
            .iter()
            .map(|repo| json!({"chemin": repo.path, "branche": repo.branch}))
            .collect();
        values.insert("depots".into(), repos.into());
        values.insert("intervalle".into(), self.interval.into());
        values.insert("parallelisme".into(), self.workers.into());
        values.insert("use_emojis".into(), self.emojis.into());
        if let Err(error) = atomic_write_json(&config_file(), &Value::Object(values)) {
            println!("{ERROR} \x1b[91mErreur lors de la sauvegarde : {error}\x1b[0m");
        }
    }

    /// Ajoute un dépôt ou change sa branche ; renvoie `true` s'il existait déjà.
    pub fn add_or_update(&mut self, path: &str, branch: &str) -> bool {
        let known = self
            .repos
            .iter_mut()
            .find(|repo| normalize(&repo.path) == normalize(path));
        if let Some(repo) = known {
            repo.branch = branch.to_string();
            return true;
        }
        self.repos.push(Repo {
            path: path.to_string(),
            branch: branch.to_string(),
        });
        false
    }
}

fn normalize(path: &str) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    if cfg!(windows) {
        path.to_string_lossy().to_lowercase().into()
    } else {
        path
    }
}

pub struct Scan {
    pub found: usize,
    pub added: usize,
    pub removed: usize,
}

/// Aligne la liste sur les dépôts situés directement dans `parent`.
pub fn scan_parent(repos: &mut Vec<Repo>, parent: &Path) -> io::Result<Scan> {
    let mut found = Vec::new();
    for entry in fs::read_dir(parent)? {
        let path = entry?.path();
        if is_git_repo(&path) {
            found.push(path.to_string_lossy().into_owned());
        }
    }
    found.sort();
    let parent = normalize(&parent.to_string_lossy());
    let present: Vec<PathBuf> = found.iter().map(|path| normalize(path)).collect();
    let before = repos.len();
    repos.retain(|repo| {
        let path = normalize(&repo.path);
        path.parent() != Some(&parent) || present.contains(&path)
    });
    let removed = before - repos.len();
    let known: Vec<PathBuf> = repos.iter().map(|repo| normalize(&repo.path)).collect();
    let mut added = 0;
    for (path, normalized) in found.iter().zip(&present) {
        if !known.contains(normalized) {
            repos.push(Repo {
                path: path.clone(),
                branch: String::new(),
            });
            added += 1;
        }
    }
    Ok(Scan {
        found: found.len(),
        added,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_avec_valeurs_par_defaut() {
        assert_eq!(Config::parse(b"{}"), Some(Config::default()));
        let config = Config::parse(
            br#"{"depots": [{"chemin": "x"}], "parallelisme": 2, "autre": 1, "use_emojis": false}"#,
        )
        .unwrap();
        assert_eq!(
            config.repos,
            [Repo {
                path: "x".into(),
                branch: String::new()
            }]
        );
        assert_eq!(
            (config.interval, config.workers, config.emojis),
            (60, 2, false)
        );
        assert_eq!(config.others["autre"], 1);
        for invalid in ["{", "[]", r#"{"depots": 1}"#, r#"{"depots": [{}]}"#] {
            assert_eq!(Config::parse(invalid.as_bytes()), None, "{invalid}");
        }
    }

    #[test]
    fn ajout_et_scan_du_dossier_parent() {
        let base = std::env::temp_dir().join(format!("sudsuite_scan_{}", std::process::id()));
        let parent = base.join("projets");
        for name in ["conservé", "nouveau", "ordinaire/imbriqué"] {
            fs::create_dir_all(parent.join(name).join(".git")).unwrap();
        }
        fs::write(parent.join("fichier"), "").unwrap();
        let text = |path: PathBuf| path.to_str().unwrap().to_string();
        let mut config = Config::default();
        assert!(!config.add_or_update(&text(parent.join("conservé")), "main"));
        assert!(config.add_or_update(&text(parent.join("conservé")), "dev"));
        config.add_or_update(&text(parent.join("retiré")), "main");
        config.add_or_update(&text(base.join("ailleurs")), "");
        let scan = scan_parent(&mut config.repos, &parent).unwrap();
        assert_eq!((scan.found, scan.added, scan.removed), (2, 1, 1));
        let repos: Vec<_> = config
            .repos
            .iter()
            .map(|repo| (repo.path.clone(), &*repo.branch))
            .collect();
        assert_eq!(
            repos,
            [
                (text(parent.join("conservé")), "dev"),
                (text(base.join("ailleurs")), ""),
                (text(parent.join("nouveau")), ""),
            ]
        );
        let scan = scan_parent(&mut config.repos, &parent).unwrap();
        assert_eq!((scan.added, scan.removed), (0, 0));
        fs::remove_dir_all(base).unwrap();
    }
}

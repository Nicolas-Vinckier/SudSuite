//! Liste des fichiers à archiver, avec exclusions.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::files::{is_ignored_directory, resolve};

/// Noms ou chemins relatifs exclus, sans tenir compte de la casse.
pub struct Exclusions {
    folders: HashSet<String>,
    files: HashSet<String>,
    extensions: HashSet<String>,
}

impl Exclusions {
    pub fn new(folders: &[String], files: &[String], extensions: &[String]) -> Self {
        let set = |values: &[String], edges: &[char]| -> HashSet<String> {
            values
                .iter()
                .map(|value| {
                    value
                        .trim()
                        .replace('\\', "/")
                        .trim_matches(edges)
                        .to_lowercase()
                })
                .filter(|value| !value.is_empty())
                .collect()
        };
        Exclusions {
            folders: set(folders, &['/', '"', '\'']),
            files: set(files, &['/', '"', '\'']),
            extensions: set(extensions, &['.', '*', '"', '\'']),
        }
    }

    fn matches(set: &HashSet<String>, name: &str, relative: &str) -> bool {
        set.contains(&name.to_lowercase()) || set.contains(&relative.to_lowercase())
    }

    fn file(&self, name: &str, relative: &str) -> bool {
        let extension = Path::new(name)
            .extension()
            .unwrap_or_default()
            .to_string_lossy();
        Self::matches(&self.files, name, relative)
            || self.extensions.contains(&extension.to_lowercase())
    }

    fn folder(&self, name: &str, relative: &str) -> bool {
        is_ignored_directory(name) || Self::matches(&self.folders, name, relative)
    }
}

pub struct Entry {
    pub path: PathBuf,
    /// Chemin dans l'archive, séparé par des `/`.
    pub name: String,
    pub size: u64,
}

#[derive(Default)]
pub struct Sources {
    pub entries: Vec<Entry>,
    pub size: u64,
    pub skipped: Vec<(PathBuf, io::Error)>,
}

impl Sources {
    /// Ajoute le contenu d'un dossier sous `root` ; les liens vers des dossiers sont ignorés.
    pub fn add(&mut self, folder: &Path, root: &str, exclusions: &Exclusions) {
        let mut pending = vec![(folder.to_path_buf(), String::new())];
        while let Some((folder, prefix)) = pending.pop() {
            let entries =
                match fs::read_dir(&folder).and_then(Iterator::collect::<io::Result<Vec<_>>>) {
                    Ok(entries) => entries,
                    Err(error) => {
                        self.skipped.push((folder, error));
                        continue;
                    }
                };
            for entry in entries {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                let relative = format!("{prefix}{name}");
                match entry
                    .file_type()
                    .and_then(|kind| Ok((kind, fs::metadata(&path)?)))
                {
                    Err(error) => self.skipped.push((path, error)),
                    Ok((kind, _)) if kind.is_dir() => {
                        if !exclusions.folder(&name, &relative) {
                            pending.push((path, format!("{relative}/")));
                        }
                    }
                    Ok((_, metadata)) if metadata.is_file() => {
                        if !exclusions.file(&name, &relative) {
                            let name = if root.is_empty() {
                                relative
                            } else {
                                format!("{root}/{relative}")
                            };
                            self.size += metadata.len();
                            self.entries.push(Entry {
                                path,
                                name,
                                size: metadata.len(),
                            });
                        }
                    }
                    Ok(_) => {}
                }
            }
        }
        self.entries
            .sort_by(|first, second| first.name.cmp(&second.name));
    }

    pub fn remove(&mut self, path: &Path) {
        let Ok(path) = resolve(path) else {
            return;
        };
        self.entries
            .retain(|entry| resolve(&entry.path).ok().as_ref() != Some(&path));
        self.size = self.entries.iter().map(|entry| entry.size).sum();
    }
}

/// Un nom différent par dossier : `docs`, `docs_2`...
pub fn unique_roots(names: &[String]) -> Vec<String> {
    let mut counts = HashMap::new();
    let mut used: HashSet<String> = HashSet::new();
    names
        .iter()
        .map(|name| loop {
            let count = counts.entry(name.to_lowercase()).or_insert(0);
            *count += 1;
            let root = if *count == 1 {
                name.clone()
            } else {
                format!("{name}_{count}")
            };
            if used.insert(root.to_lowercase()) {
                return root;
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusions_et_racines() {
        let folder = std::env::temp_dir().join(format!("sudsuite_exclu_{}", std::process::id()));
        for name in [
            "a.txt",
            "b.LOG",
            "secret.env",
            "sous/a.txt",
            "sous/Privé/x",
            "autre/privé/x",
            "node_modules/x",
            ".git/x",
            "cache/x",
        ] {
            fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
            fs::write(folder.join(name), "12").unwrap();
        }
        let list = |values: &[&str]| {
            values
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
        };
        let exclusions = Exclusions::new(
            &list(&["Sous\\privé\\", " Cache "]),
            &list(&["secret.env", "sous/A.txt"]),
            &list(&[".log"]),
        );
        let mut sources = Sources::default();
        sources.add(&folder, "racine", &exclusions);
        let names: Vec<_> = sources.entries.iter().map(|entry| &*entry.name).collect();
        assert_eq!(names, ["racine/a.txt", "racine/autre/privé/x"]);
        sources.remove(&folder.join("a.txt"));
        assert_eq!((sources.entries.len(), sources.size), (1, 2));
        fs::remove_dir_all(folder).unwrap();
        let roots = unique_roots(&list(&["docs", "Docs", "docs_2", "autre"]));
        assert_eq!(roots, ["docs", "Docs_2", "docs_2_2", "autre"]);
    }
}

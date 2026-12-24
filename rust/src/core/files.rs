//! Primitives sûres pour manipuler des fichiers.

use std::collections::HashSet;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use sha2::{Digest, Sha256};

const IGNORED_DIRECTORIES: [&str; 10] = [
    ".git",
    ".idea",
    ".next",
    ".venv",
    ".vscode",
    "__pycache__",
    "build",
    "dist",
    "node_modules",
    "venv",
];

/// Retire les espaces et la paire de guillemets d'un chemin glissé-déposé.
pub fn clean_input_path(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.to_string();
        }
    }
    value.to_string()
}

pub fn expand_user(path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path,
    }
}

/// Retire le préfixe `\\?\` ajouté par Windows aux chemins canoniques.
fn without_verbatim(path: &Path) -> PathBuf {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.to_path_buf();
    };
    let mut base = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => std::ffi::OsString::from(format!("{}:", letter as char)),
        Prefix::VerbatimUNC(server, share) => {
            let mut base = std::ffi::OsString::from(r"\\");
            base.push(server);
            base.push(r"\");
            base.push(share);
            base
        }
        _ => return path.to_path_buf(),
    };
    base.push(r"\");
    PathBuf::from(base).join(
        components
            .filter(|component| !matches!(component, Component::RootDir))
            .collect::<PathBuf>(),
    )
}

/// Chemin absolu sans lien symbolique ; la partie qui n'existe pas est gardée telle quelle.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        if let Ok(real) = fs::canonicalize(ancestor) {
            let rest = absolute.strip_prefix(ancestor).unwrap_or(Path::new(""));
            let real = without_verbatim(&real);
            return Ok(if rest.as_os_str().is_empty() {
                real
            } else {
                real.join(rest)
            });
        }
    }
    Ok(absolute)
}

/// Retourne les fichiers uniques d'un dossier, dans le même ordre que Python.
///
/// Les dossiers techniques ou cachés et les liens vers des dossiers sont ignorés.
pub fn collect_files(root: &Path) -> Vec<PathBuf> {
    fn visit(folder: &Path, seen: &mut HashSet<PathBuf>, files: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        let mut folders = Vec::new();
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !IGNORED_DIRECTORIES.contains(&&*name)
                    && !name.starts_with('.')
                    && !name.starts_with("__")
                {
                    folders.push(path);
                }
            } else if !(kind.is_symlink() && path.is_dir()) {
                names.push((path, kind.is_symlink()));
            }
        }
        names.sort();
        folders.sort();
        for (path, is_link) in names {
            // Seul un lien peut mener deux fois au même fichier : on évite
            // un accès disque supplémentaire pour les fichiers ordinaires.
            let identity = if is_link {
                resolve(&path).unwrap_or_else(|_| path.clone())
            } else {
                path.clone()
            };
            if seen.insert(identity) {
                files.push(path);
            }
        }
        for path in folders {
            visit(&path, seen, files);
        }
    }

    let mut files = Vec::new();
    visit(root, &mut HashSet::new(), &mut files);
    files
}

/// Empreinte SHA-256 calculée en flux, sans charger le fichier en mémoire.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => digest.update(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Date de modification en nanosecondes depuis 1970 (négative avant).
pub fn modified_ns(metadata: &fs::Metadata) -> io::Result<i64> {
    let modified = metadata.modified()?;
    Ok(match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i64,
        Err(before) => -(before.duration().as_nanos() as i64),
    })
}

/// Écrit dans un fichier temporaire voisin, puis remplace la destination d'un coup.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::path::absolute(path)?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| fs::rename(&temporary, &path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

/// Écrit un JSON indenté aux clés triées, au même format que la version Python.
pub fn atomic_write_json(path: &Path, value: &Value) -> io::Result<()> {
    let mut data = serde_json::to_vec_pretty(value)?;
    data.push(b'\n');
    atomic_write(path, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nettoyage_des_chemins() {
        assert_eq!(clean_input_path("  \"C:\\x y\" "), "C:\\x y");
        assert_eq!(clean_input_path("'a'"), "a");
        assert_eq!(clean_input_path("l'eau"), "l'eau");
        assert_eq!(clean_input_path("\""), "\"");
    }

    #[test]
    fn ecriture_atomique_et_empreinte() {
        let folder = env::temp_dir().join(format!("sudsuite_files_{}", std::process::id()));
        let path = folder.join("a").join("test.txt");
        atomic_write(&path, b"ancien").unwrap();
        atomic_write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // Un dossier ne peut pas être remplacé, et aucun temporaire ne reste.
        assert!(atomic_write(&folder.join("a"), b"x").is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(
            resolve(&path).unwrap(),
            resolve(&folder).unwrap().join("a").join("test.txt")
        );
        assert!(!resolve(&folder.join("absent"))
            .unwrap()
            .to_string_lossy()
            .contains('?'));
        fs::remove_dir_all(folder).unwrap();
    }
}

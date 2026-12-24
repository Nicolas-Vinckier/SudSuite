//! Inventaire d'un dossier. La moindre erreur interrompt le parcours : un
//! inventaire incomplet ferait passer des fichiers présents pour supprimés.

use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use crate::core::files::modified_ns;
use crate::core::parallel;

/// Lectures de métadonnées simultanées, utile surtout sur un lecteur réseau.
const WORKERS: usize = 8;
pub const TEMPORARY_SUFFIX: &str = ".sudsync_tmp";

/// Clé d'un chemin relatif : sans distinction de casse sous Windows.
pub type Key = String;
pub type Files = BTreeMap<Key, FileInfo>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub relative: PathBuf,
    pub size: u64,
    pub created_ns: i64,
    pub modified_ns: i64,
}

#[cfg(windows)]
fn created_ns(metadata: &Metadata) -> io::Result<i64> {
    use std::os::windows::fs::MetadataExt;
    // Intervalles de 100 ns depuis 1601, ramenés à 1970.
    Ok((metadata.creation_time() as i64 - 116_444_736_000_000_000) * 100)
}

#[cfg(unix)]
fn created_ns(metadata: &Metadata) -> io::Result<i64> {
    use std::os::unix::fs::MetadataExt;
    Ok(metadata.ctime() * 1_000_000_000 + metadata.ctime_nsec())
}

impl FileInfo {
    fn new(relative: PathBuf, metadata: &Metadata) -> io::Result<Self> {
        Ok(FileInfo {
            relative,
            size: metadata.len(),
            created_ns: created_ns(metadata)?,
            modified_ns: modified_ns(metadata)?,
        })
    }

    /// Indique si le fichier sous `root` est toujours celui de l'inventaire.
    pub fn is_current(&self, root: &Path) -> bool {
        fs::metadata(root.join(&self.relative)).is_ok_and(|metadata| {
            metadata.is_file()
                && FileInfo::new(self.relative.clone(), &metadata).is_ok_and(|now| now == *self)
        })
    }
}

fn key(relative: &Path) -> Key {
    let text = relative.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

fn with_path(error: io::Error, path: &Path) -> io::Error {
    io::Error::new(error.kind(), format!("{} : {error}", path.display()))
}

pub fn ensure_available(root: &Path) -> io::Result<()> {
    if root.is_dir() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Dossier inaccessible pendant la synchronisation : {}",
            root.display()
        )))
    }
}

pub fn scan_folder(root: &Path, excluded: &[String]) -> io::Result<Files> {
    ensure_available(root)?;
    let mut paths = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(folder) = pending.pop() {
        let absolute = root.join(&folder);
        for entry in fs::read_dir(&absolute).map_err(|error| with_path(error, &absolute))? {
            let entry = entry.map_err(|error| with_path(error, &absolute))?;
            let kind = entry
                .file_type()
                .map_err(|error| with_path(error, &entry.path()))?;
            let name = entry.file_name();
            let relative = folder.join(&name);
            if kind.is_dir() {
                if !excluded.iter().any(|excluded| name == **excluded) {
                    pending.push(relative);
                }
            } else if kind.is_symlink() && entry.path().is_dir() {
                // Les liens et jonctions vers des dossiers ne sont pas suivis.
            } else if !name.to_string_lossy().ends_with(TEMPORARY_SUFFIX) {
                paths.push(relative);
            }
        }
    }

    let infos = parallel::map(&paths, WORKERS, |relative| {
        let path = root.join(relative);
        fs::metadata(&path)
            .and_then(|metadata| FileInfo::new(relative.clone(), &metadata))
            .map_err(|error| with_path(error, &path))
    });
    let mut files = Files::new();
    for info in infos {
        let info = info?;
        if let Some(other) = files.insert(key(&info.relative), info.clone()) {
            return Err(io::Error::other(format!(
                "Deux fichiers ne diffèrent que par la casse ou par un caractère invalide : {} et {}",
                other.relative.display(),
                info.relative.display()
            )));
        }
    }
    // Un lecteur déconnecté pendant le parcours peut sembler vide.
    ensure_available(root)?;
    Ok(files)
}

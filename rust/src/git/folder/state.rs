//! État de la dernière synchronisation, manifestes de suppression et tampon.
//!
//! Emplacements et formats sont ceux de la version Python : on peut passer de
//! l'une à l'autre sans perdre l'historique d'une paire de dossiers.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde_json::{json, Map, Value};

use super::scan::{FileInfo, Files};
use super::{Labels, Side};
use crate::core::files::{atomic_write, atomic_write_json, move_file, sha256_hex};

const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub struct Store {
    folder: PathBuf,
    pair: String,
}

/// Emplacements réservés à une vague de suppressions.
pub struct DeletionRun {
    pub manifest: PathBuf,
    pub trash: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf, left: &Path, right: &Path) -> Self {
        let pair = sha256_hex(format!("{}|{}", left.display(), right.display()).as_bytes());
        Store {
            folder,
            pair: pair[..16].to_string(),
        }
    }

    pub fn state_file(&self) -> PathBuf {
        self.folder.join(format!("{}.json", self.pair))
    }

    /// Chemins connus des deux côtés lors du passage précédent.
    ///
    /// Un état absent ou illisible est vide : aucune suppression n'est déduite.
    pub fn load(&self) -> HashSet<String> {
        let path = self.state_file();
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return HashSet::new(),
            Err(_) => Vec::new(),
        };
        let state: Value = serde_json::from_slice(&data).unwrap_or(Value::Null);
        match (&state, state.get("files")) {
            (Value::Object(_), Some(Value::Object(files))) => files.keys().cloned().collect(),
            (Value::Object(_), None) => HashSet::new(),
            _ => {
                println!("⚠️  État de synchro illisible, ignoré : {}", path.display());
                HashSet::new()
            }
        }
    }

    /// Mémorise les fichiers présents des deux côtés.
    ///
    /// Un fichier présent d'un seul côté vient d'arriver pendant la synchro :
    /// le mémoriser le ferait passer pour une suppression au passage suivant.
    pub fn save(
        &self,
        left_root: &Path,
        right_root: &Path,
        left: &Files,
        right: &Files,
    ) -> io::Result<()> {
        let files: Map<String, Value> = left
            .iter()
            .filter(|(key, _)| right.contains_key(*key))
            .map(|(_, info)| {
                let entry = json!({
                    "size": info.size,
                    "created_ns": info.created_ns,
                    "modified_ns": info.modified_ns,
                });
                (info.relative.to_string_lossy().into_owned(), entry)
            })
            .collect();
        atomic_write_json(
            &self.state_file(),
            &json!({
                "left": left_root.to_string_lossy(),
                "right": right_root.to_string_lossy(),
                "updated_at": Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                "files": files,
            }),
        )
    }

    pub fn new_deletion_run(&self) -> DeletionRun {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let unique = sha256_hex(format!("{nanos}-{}-{count}", std::process::id()).as_bytes());
        let run = format!(
            "{}-{}",
            Local::now().format("%Y-%m-%d-%H-%M-%S"),
            &unique[..8]
        );
        DeletionRun {
            manifest: self
                .folder
                .join("deletion_plans")
                .join(&self.pair)
                .join(format!("{run}.txt")),
            trash: self.trash_folder().join(run),
        }
    }

    fn trash_folder(&self) -> PathBuf {
        self.folder.join("trash").join(&self.pair)
    }

    /// Supprime définitivement les lots plus vieux que la durée de conservation.
    pub fn purge_expired_trash(&self, retention_days: u32) -> io::Result<()> {
        let entries = match fs::read_dir(self.trash_folder()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        let retention = Duration::from_secs(u64::from(retention_days) * 86_400);
        for entry in entries {
            let entry = entry?;
            // `file_type` ne suit pas les liens : seul un vrai lot est supprimé.
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let modified = fs::metadata(entry.path())?.modified()?;
            // Une date future donne une erreur : le lot est conservé.
            if modified.elapsed().is_ok_and(|age| age > retention) {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }
}

pub fn write_manifest(
    run: &DeletionRun,
    planned: &[(Side, &FileInfo)],
    left_root: &Path,
    right_root: &Path,
    labels: &Labels,
) -> io::Result<()> {
    if run.manifest.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let timestamp = Local::now().format("%Y-%m-%d-%H-%M-%S");
    let mut lines = vec![
        format!("# Suppressions prévues : {timestamp}"),
        format!("# {} : {}", labels.left, left_root.display()),
        format!("# {} : {}", labels.right, right_root.display()),
        format!("# Tampon : {}", run.trash.display()),
    ];
    lines.extend(planned.iter().map(|(side, info)| {
        format!(
            "{} | {} | {timestamp}",
            side.name(),
            info.relative.display()
        )
    }));
    lines.push(String::new());
    atomic_write(&run.manifest, lines.join(LINE_END).as_bytes())
}

/// Déplace un fichier dans le tampon s'il n'a pas changé depuis l'inventaire.
pub fn archive_file(info: &FileInfo, root: &Path, side: Side, trash: &Path) -> io::Result<()> {
    let source = root.join(&info.relative);
    if !info.is_current(root) {
        return Err(io::Error::other(format!(
            "Fichier modifié ou inaccessible depuis le scan : {}",
            source.display()
        )));
    }
    let destination = trash.join(side.name()).join(&info.relative);
    if let Some(folder) = destination.parent() {
        fs::create_dir_all(folder)?;
    }
    if destination.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("Déjà présent dans le tampon : {}", destination.display()),
        ));
    }
    move_file(&source, &destination)?;
    // `remove_dir` refuse un dossier non vide : on s'arrête au premier utile.
    let mut parent = source.parent();
    while let Some(folder) = parent.filter(|folder| *folder != root && folder.starts_with(root)) {
        if fs::remove_dir(folder).is_err() {
            break;
        }
        parent = folder.parent();
    }
    Ok(())
}

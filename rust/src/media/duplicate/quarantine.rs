//! Déplacement réversible des copies exactes, avec manifeste.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Value};

use super::scan::{candidate, Candidate, Group};
use crate::core::files::{atomic_write_json, iso_timestamp, move_file, resolve, unique_path};

pub struct Quarantine {
    pub destination: PathBuf,
    pub moved_files: usize,
    /// Fichiers laissés en place car modifiés entre l'analyse et le déplacement.
    pub changed: Vec<PathBuf>,
}

fn unchanged(file: &Candidate) -> bool {
    candidate(&file.path).is_ok_and(|current| current == *file)
}

fn move_groups(
    groups: &[Group],
    destination: &Path,
    records: &mut Vec<Value>,
    changed: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for (index, group) in groups.iter().enumerate() {
        let Some((keeper, copies)) = group.files.split_first() else {
            continue;
        };
        let folder = destination.join(format!("groupe_{:04}", index + 1));
        for copy in copies {
            // La réponse à la question peut arriver longtemps après l'analyse.
            if !unchanged(keeper) || !unchanged(copy) {
                changed.push(copy.path.clone());
                continue;
            }
            fs::create_dir_all(&folder)?;
            let source = resolve(&copy.path)?;
            let target = unique_path(&folder.join(copy.path.file_name().unwrap_or_default()));
            move_file(&copy.path, &target)?;
            records.push(json!({
                "origine": source.to_string_lossy(),
                "quarantaine": target.to_string_lossy(),
                "conserve": resolve(&keeper.path)?.to_string_lossy(),
                "taille": copy.size,
                "type": "exact",
            }));
        }
    }
    Ok(())
}

/// Déplace les copies exactes, sauf la plus ancienne de chaque groupe.
pub fn quarantine(groups: &[Group], destination: &Path) -> io::Result<Quarantine> {
    let destination = resolve(&unique_path(destination))?;
    fs::create_dir_all(&destination)?;
    let mut records = Vec::new();
    let mut changed = Vec::new();
    let moved = move_groups(groups, &destination, &mut records, &mut changed);
    let moved_files = records.len();
    // Le manifeste est écrit même après une erreur : les fichiers déjà
    // déplacés doivent rester retrouvables.
    let written = atomic_write_json(
        &destination.join("manifest.json"),
        &json!({
            "format": "sudsuite-duplicate-quarantine-v1",
            "created_at": iso_timestamp(&Local::now()),
            "files": records,
        }),
    );
    moved.and(written)?;
    Ok(Quarantine {
        destination,
        moved_files,
        changed,
    })
}

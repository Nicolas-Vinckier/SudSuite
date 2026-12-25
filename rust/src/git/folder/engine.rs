//! Un passage de synchronisation entre deux dossiers.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::scan::{ensure_available, scan_folder, FileInfo, Files, TEMPORARY_SUFFIX};
use super::state::{archive_file, write_manifest, DeletionRun, Store};
use super::{Labels, Prefer, Side};
use crate::core::files::{copy_with_date, reason};
use crate::core::format::format_elapsed;
use crate::core::interrupt;
use crate::core::stage::{self, Way};

pub struct Job {
    pub left: PathBuf,
    pub right: PathBuf,
    pub excluded: Vec<String>,
    pub prefer: Prefer,
    /// Côté qui fait référence en sens unique ; `None` en bidirectionnel.
    pub source: Option<Side>,
    pub dry_run: bool,
    pub propagate_deletes: bool,
    pub retention_days: u32,
    pub verbose: bool,
    pub labels: Labels,
    pub store: Store,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub copied_left_to_right: usize,
    pub copied_right_to_left: usize,
    pub deleted_left: usize,
    pub deleted_right: usize,
    pub unchanged: usize,
    pub conflicts: usize,
    pub errors: usize,
}

impl Stats {
    pub fn changes(&self) -> usize {
        self.copied_left_to_right
            + self.copied_right_to_left
            + self.deleted_left
            + self.deleted_right
    }

    pub fn add(&mut self, other: &Stats) {
        self.copied_left_to_right += other.copied_left_to_right;
        self.copied_right_to_left += other.copied_right_to_left;
        self.deleted_left += other.deleted_left;
        self.deleted_right += other.deleted_right;
        self.unchanged += other.unchanged;
        self.conflicts += other.conflicts;
        self.errors += other.errors;
    }
}

/// Erreur renvoyée quand Ctrl+C a interrompu le passage ; l'état n'est pas écrit.
pub fn interrupted() -> io::Error {
    io::Error::other("Synchronisation interrompue.")
}

fn choose_source(left: &FileInfo, right: &FileInfo, prefer: Prefer) -> Option<Side> {
    // La date de création n'est pas conservée par une copie : elle ne suffit
    // pas à déclarer deux fichiers différents, sinon ils seraient recopiés
    // en boucle.
    if left.modified_ns == right.modified_ns && left.size == right.size {
        return None;
    }
    let order = |info: &FileInfo| (info.modified_ns, info.created_ns, info.size);
    Some(match prefer {
        Prefer::Left => Side::Left,
        Prefer::Right => Side::Right,
        Prefer::Newer if order(left) > order(right) => Side::Left,
        Prefer::Newer => Side::Right,
    })
}

/// Copie via un fichier temporaire. `expected` est la destination vue par
/// l'inventaire : si elle a changé depuis, elle n'est pas remplacée.
fn copy_file(
    source: &Path,
    root: &Path,
    relative: &Path,
    expected: Option<&FileInfo>,
) -> io::Result<()> {
    let destination = root.join(relative);
    let (Some(folder), Some(name)) = (destination.parent(), destination.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(".{}{TEMPORARY_SUFFIX}", name.to_string_lossy()));
    let _ = fs::remove_file(&temporary);
    let copy = || {
        copy_with_date(source, &temporary)?;
        let unchanged = match expected {
            Some(info) => info.is_current(root),
            None => destination.symlink_metadata().is_err(),
        };
        if !unchanged {
            return Err(io::Error::other(
                "destination modifiée depuis le scan, laissée intacte",
            ));
        }
        fs::rename(&temporary, &destination)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Ce qu'un passage doit faire d'un fichier.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Identique des deux côtés.
    Same,
    /// Absent de la source, en sens unique : laissé tel quel.
    Leave,
    Copy(Side),
    Delete(Side),
}

struct Pass<'a> {
    job: &'a Job,
    left: &'a Files,
    right: &'a Files,
    deleted: HashSet<&'a Path>,
    trash: PathBuf,
    stats: Stats,
}

impl Job {
    pub fn root(&self, side: Side) -> &Path {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn log(&self, message: impl FnOnce() -> String) {
        if self.verbose {
            say!("{}", message());
        }
    }

    pub fn scan(&self) -> io::Result<(Files, Files)> {
        ensure_available(&self.left)?;
        ensure_available(&self.right)?;
        let left = scan_folder(&self.left, &self.excluded)?;
        let right = scan_folder(&self.right, &self.excluded)?;
        // Le premier dossier a pu disparaître pendant l'analyse du second.
        ensure_available(&self.left)?;
        Ok((left, right))
    }

    /// Fichiers connus au passage précédent et disparus d'un seul côté.
    fn plan_deletions<'a>(&self, left: &'a Files, right: &'a Files) -> Vec<(Side, &'a FileInfo)> {
        if !self.propagate_deletes {
            return Vec::new();
        }
        let known = self.store.load();
        let only = |side, files: &'a Files, others: &'a Files| {
            files
                .iter()
                .filter(|(key, _)| !others.contains_key(*key))
                .map(move |(_, info)| (side, info))
                .collect::<Vec<_>>()
        };
        let mut planned = only(Side::Left, left, right);
        planned.extend(only(Side::Right, right, left));
        planned.retain(|(side, info)| {
            Some(*side) != self.source && known.contains(&*info.relative.to_string_lossy())
        });
        planned.sort_by_cached_key(|(_, info)| info.relative.to_string_lossy().to_lowercase());
        planned
    }

    /// Un côté entièrement vidé ressemble plus à un disque débranché qu'à un choix.
    fn check_total_deletion(
        &self,
        planned: &[(Side, &FileInfo)],
        left: &Files,
        right: &Files,
        run: &DeletionRun,
    ) -> io::Result<()> {
        for (side, files) in [(Side::Left, left), (Side::Right, right)] {
            let count = planned
                .iter()
                .filter(|(planned, _)| *planned == side)
                .count();
            if !files.is_empty() && count == files.len() {
                return Err(io::Error::other(format!(
                    "Suppression totale bloquée côté {} ({count} fichiers). Vérifiez la connexion \
                     et les deux dossiers. Liste : {}. Aucun état mis à jour.",
                    self.labels.get(side),
                    run.manifest.display()
                )));
            }
        }
        Ok(())
    }

    pub fn sync_once(&self) -> io::Result<Stats> {
        self.log(|| {
            format!(
                "🔍 Scan metadata :\n   {} : {}\n   {} : {}",
                self.labels.left,
                self.left.display(),
                self.labels.right,
                self.right.display()
            )
        });
        let (left, right) = self.scan()?;
        let planned = self.plan_deletions(&left, &right);
        let run = self.store.new_deletion_run();
        if !planned.is_empty() {
            if !self.dry_run {
                write_manifest(&run, &planned, &self.left, &self.right, &self.labels)?;
            }
            self.log(|| {
                let count = planned.len();
                if self.dry_run {
                    format!("⚠️  {count} suppression(s) prévue(s)")
                } else {
                    format!(
                        "⚠️  {count} suppression(s) prévue(s) : {}\n📂 Tampon de restauration : {}",
                        run.manifest.display(),
                        run.trash.display()
                    )
                }
            });
        }
        self.check_total_deletion(&planned, &left, &right, &run)?;
        if !self.dry_run {
            self.store.purge_expired_trash(self.retention_days)?;
        }

        let mut pass = Pass {
            job: self,
            left: &left,
            right: &right,
            deleted: planned
                .iter()
                .map(|(_, info)| info.relative.as_path())
                .collect(),
            trash: run.trash,
            stats: Stats::default(),
        };
        let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
        pass.announce(&keys);
        for key in keys {
            if interrupt::requested() {
                return Err(interrupted());
            }
            pass.sync_path(key);
        }
        let stats = pass.stats;
        if !self.dry_run && stats.errors == 0 {
            let (left, right) = self.scan()?;
            self.store.save(&self.left, &self.right, &left, &right)?;
        }
        Ok(stats)
    }

    pub fn run(&self) -> io::Result<Stats> {
        let started = Instant::now();
        let stats = self.sync_once()?;
        if self.verbose {
            print_stats(&stats, started.elapsed().as_secs_f64(), &self.labels);
        }
        Ok(stats)
    }
}

impl<'a> Pass<'a> {
    fn decide(&self, key: &str) -> Action {
        let single = |side: Side, info: &FileInfo| {
            if self.deleted.contains(info.relative.as_path()) {
                Action::Delete(side)
            } else if self.job.source != Some(side.other()) {
                Action::Copy(side)
            } else {
                Action::Leave
            }
        };
        match (self.left.get(key), self.right.get(key)) {
            (Some(left), Some(right)) => {
                let prefer = match self.job.source {
                    Some(Side::Left) => Prefer::Left,
                    Some(Side::Right) => Prefer::Right,
                    None => self.job.prefer,
                };
                choose_source(left, right, prefer).map_or(Action::Same, Action::Copy)
            }
            (Some(info), None) => single(Side::Left, info),
            (None, Some(info)) => single(Side::Right, info),
            (None, None) => Action::Leave,
        }
    }

    fn files(&self, side: Side) -> &'a Files {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }

    /// Donne à la fenêtre le travail à venir.
    fn announce(&self, keys: &BTreeSet<&String>) {
        if !stage::windowed() {
            return;
        }
        let (mut total, mut bytes, mut same) = (0, 0, 0);
        for key in keys {
            match self.decide(key) {
                Action::Same => same += 1,
                Action::Leave => {}
                Action::Copy(side) => {
                    total += 1;
                    bytes += self.files(side)[*key].size;
                }
                Action::Delete(_) => total += 1,
            }
        }
        stage::plan(total, bytes, same);
    }

    fn sync_path(&mut self, key: &str) {
        let action = self.decide(key);
        let (left, right) = (self.left.get(key), self.right.get(key));
        let result = match (action, left, right) {
            (Action::Same, ..) => {
                self.stats.unchanged += 1;
                Ok(())
            }
            (Action::Copy(Side::Left), Some(left), _) => self.transfer(Side::Left, left, right),
            (Action::Copy(Side::Right), _, Some(right)) => self.transfer(Side::Right, right, left),
            (Action::Delete(side), ..) => match self.files(side).get(key) {
                Some(info) => self.delete(side, info),
                None => Ok(()),
            },
            _ => Ok(()),
        };
        if let Err(error) = result {
            let path = left.or(right).map(|info| info.relative.display());
            let path = path.map(|path| path.to_string()).unwrap_or_default();
            self.job.log(|| format!("❌ Erreur sur {path} : {error}"));
            stage::deed(Way::Failed, &path, &reason(&error), 0);
            self.stats.errors += 1;
        }
    }

    fn transfer(
        &mut self,
        from: Side,
        info: &FileInfo,
        target: Option<&FileInfo>,
    ) -> io::Result<()> {
        let (job, to) = (self.job, from.other());
        job.log(|| {
            let symbol = match (job.dry_run, target) {
                (true, _) => "🧪",
                (_, Some(_)) => "🔄",
                (_, None) => "📄",
            };
            format!(
                "{symbol} {} -> {} : {}",
                job.labels.get(from),
                job.labels.get(to),
                info.relative.display()
            )
        });
        let path = info.relative.to_string_lossy();
        stage::doing(&path);
        if !job.dry_run {
            // La destination garde sa propre casse si elle existe déjà.
            let relative = target.map_or(&info.relative, |target| &target.relative);
            copy_file(
                &job.root(from).join(&info.relative),
                job.root(to),
                relative,
                target,
            )?;
        }
        let way = match from {
            Side::Left => {
                self.stats.copied_left_to_right += 1;
                Way::Right
            }
            Side::Right => {
                self.stats.copied_right_to_left += 1;
                Way::Left
            }
        };
        let note = match (target, job.source) {
            (None, _) => "Nouveau fichier",
            (Some(_), None) => "Version plus récente",
            (Some(_), Some(_)) => "Version de référence",
        };
        stage::deed(way, &path, note, info.size);
        Ok(())
    }

    fn delete(&mut self, side: Side, info: &FileInfo) -> io::Result<()> {
        let job = self.job;
        job.log(|| {
            format!(
                "{} Suppression propagée sur {} : {}",
                if job.dry_run { "🧪" } else { "⚠️" },
                job.labels.get(side),
                info.relative.display()
            )
        });
        if !job.dry_run {
            if job
                .root(side.other())
                .join(&info.relative)
                .symlink_metadata()
                .is_ok()
            {
                return Err(io::Error::other(
                    "fichier réapparu depuis le scan, rien n'est supprimé",
                ));
            }
            archive_file(info, job.root(side), side, &self.trash)?;
        }
        let way = match side {
            Side::Left => {
                self.stats.deleted_left += 1;
                Way::RemovedLeft
            }
            Side::Right => {
                self.stats.deleted_right += 1;
                Way::RemovedRight
            }
        };
        stage::deed(way, &info.relative.to_string_lossy(), "", 0);
        Ok(())
    }
}

fn print_stats(stats: &Stats, elapsed: f64, labels: &Labels) {
    let (left, right) = (&labels.left, &labels.right);
    let line = "=".repeat(52);
    say!("\n{line}");
    say!("📊 Bilan SudFolder Sync");
    say!("  📄 {left} -> {right} : {}", stats.copied_left_to_right);
    say!("  📄 {right} -> {left} : {}", stats.copied_right_to_left);
    say!("  ⚠️  Supprimés {left} : {}", stats.deleted_left);
    say!("  ⚠️  Supprimés {right} : {}", stats.deleted_right);
    say!("  ✅ Inchangés       : {}", stats.unchanged);
    say!("  ⚠️  Conflits ignorés  : {}", stats.conflicts);
    say!("  ❌ Erreurs          : {}", stats.errors);
    say!("  ⏳ Durée           : {}", format_elapsed(elapsed));
    say!("{line}");
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

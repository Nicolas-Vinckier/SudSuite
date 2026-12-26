//! Traitement d'un lot de fichiers, avec avancement et bilan.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use super::file_name;
use crate::core::files::reason;
use crate::core::format::{format_size, format_size_short};
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::progress::Progress;
use crate::core::stage::{self, Way};

pub enum Outcome {
    Done {
        original: u64,
        size: u64,
        /// Seule la première image d'une animation a été gardée.
        animated: bool,
    },
    /// Rien n'a été fait, pour cette raison.
    Skipped(&'static str),
}

impl Outcome {
    pub const PRESENT: Outcome = Outcome::Skipped("Résultat déjà présent");
}

#[derive(Default)]
pub struct Stats {
    total: usize,
    done: usize,
    skipped: usize,
    errors: usize,
    animated: usize,
    original: u64,
    size: u64,
    seconds: f64,
}

/// Donne à la fenêtre le sort du fichier.
fn tell(path: &Path, result: &io::Result<Outcome>) {
    let (way, note) = match result {
        Ok(Outcome::Done {
            original,
            size,
            animated,
        }) => {
            let sizes = [*original, *size].map(format_size_short);
            let animated = if *animated {
                ", première image seulement"
            } else {
                ""
            };
            (Way::Done, format!("{} → {}{animated}", sizes[0], sizes[1]))
        }
        Ok(Outcome::Skipped(why)) => (Way::Skipped, (*why).into()),
        // L'arrêt demandé n'est pas un échec.
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return,
        Err(error) => (Way::Failed, reason(error)),
    };
    stage::deed(way, &file_name(path), &note, 0);
}

/// Traite chaque fichier ; une erreur n'arrête pas les autres.
pub fn process(
    label: &'static str,
    files: &[PathBuf],
    workers: usize,
    work: impl Fn(&Path) -> io::Result<Outcome> + Sync,
) -> Stats {
    process_long(label, files, workers, |path, _| work(path))
}

/// Comme `process`, pour des fichiers longs à traiter : `work` indique aussi
/// la part déjà faite du sien, de 0 à 1.
pub fn process_long(
    label: &'static str,
    files: &[PathBuf],
    workers: usize,
    work: impl Fn(&Path, &(dyn Fn(f64) + Sync)) -> io::Result<Outcome> + Sync,
) -> Stats {
    let started = Instant::now();
    let _guard = interrupt::guard();
    let progress = Mutex::new(Progress::new(label, files.len()));
    let results = parallel::map(files, workers, |path| {
        if interrupt::requested() {
            return None;
        }
        let result = work(path, &|part| {
            if let Ok(mut progress) = progress.lock() {
                progress.partial(part, &file_name(path));
            }
        });
        tell(path, &result);
        if let Ok(mut progress) = progress.lock() {
            progress.advance(&file_name(path));
        }
        Some(result)
    });
    drop(progress);
    let mut stats = Stats {
        total: files.len(),
        ..Stats::default()
    };
    for (path, result) in files.iter().zip(results) {
        match result {
            None => {}
            Some(Ok(Outcome::Skipped(why))) => {
                stats.skipped += 1;
                // Une relance peut ignorer tout un dossier : le bilan suffit.
                if !matches!(Outcome::PRESENT, Outcome::Skipped(present) if present == why) {
                    say!("⏩ {} : {why}", file_name(path));
                }
            }
            Some(Ok(Outcome::Done {
                original,
                size,
                animated,
            })) => {
                stats.done += 1;
                stats.original += original;
                stats.size += size;
                stats.animated += usize::from(animated);
            }
            Some(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {}
            Some(Err(error)) => {
                stats.errors += 1;
                say!("❌ {} : {error}", path.display());
            }
        }
    }
    if interrupt::requested() {
        say!("\n⚠️ Interruption : les fichiers restants n'ont pas été traités.");
    }
    stats.seconds = started.elapsed().as_secs_f64();
    stats
}

impl Stats {
    /// Affiche le bilan et renvoie le code de sortie.
    pub fn report(&self, label: &str, output: Option<&Path>) -> u8 {
        let line = "=".repeat(45);
        say!("\n{line}\n📊 BILAN DE L'OPÉRATION\n{line}");
        say!("✅ {label} : {}/{}", self.done, self.total);
        if self.skipped > 0 {
            say!("⏩ Fichiers ignorés : {}", self.skipped);
        }
        if self.errors > 0 {
            say!("⚠️  Erreurs : {}", self.errors);
        }
        if self.animated > 0 {
            say!(
                "⚠️  Animations réduites à leur première image : {}",
                self.animated
            );
        }
        say!("⏱️  Temps écoulé : {:.2} secondes", self.seconds);
        say!("📦 Taille initiale : {}", format_size(self.original));
        say!("📦 Taille finale : {}", format_size(self.size));
        let percent =
            100.0 * self.original.abs_diff(self.size) as f64 / self.original.max(1) as f64;
        let change = format_size(self.original.abs_diff(self.size));
        match self.size.cmp(&self.original) {
            std::cmp::Ordering::Less => say!("📉 Gain d'espace : {change} ({percent:.1} %)"),
            std::cmp::Ordering::Greater => say!("📈 Augmentation : {change} ({percent:.1} %)"),
            std::cmp::Ordering::Equal => say!("➖ Variation : aucune"),
        }
        if let Some(output) = output {
            say!("📂 Sortie : {}", output.display());
        }
        say!("{line}");
        if interrupt::requested() {
            130
        } else {
            u8::from(self.errors > 0)
        }
    }
}

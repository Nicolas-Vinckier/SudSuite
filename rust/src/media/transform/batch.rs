//! Traitement parallèle d'un lot d'images, avec avancement et bilan.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use super::file_name;
use crate::core::format::format_size;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::progress::Progress;

pub enum Outcome {
    Done {
        original: u64,
        size: u64,
        /// Seule la première image d'une animation a été gardée.
        animated: bool,
    },
    Skipped,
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

/// Traite chaque fichier ; une erreur n'arrête pas les autres.
pub fn process(
    label: &'static str,
    files: &[PathBuf],
    workers: usize,
    work: impl Fn(&Path) -> io::Result<Outcome> + Sync,
) -> Stats {
    let started = Instant::now();
    let _guard = interrupt::guard();
    let progress = Mutex::new(Progress::new(label, files.len()));
    let results = parallel::map(files, workers, |path| {
        if interrupt::requested() {
            return None;
        }
        let result = work(path);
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
            Some(Ok(Outcome::Skipped)) => stats.skipped += 1,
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
            Some(Err(error)) => {
                stats.errors += 1;
                println!("❌ {} : {error}", path.display());
            }
        }
    }
    if interrupt::requested() {
        println!("\n⚠️ Interruption : les images restantes n'ont pas été traitées.");
    }
    stats.seconds = started.elapsed().as_secs_f64();
    stats
}

impl Stats {
    /// Affiche le bilan et renvoie le code de sortie.
    pub fn report(&self, label: &str, output: Option<&Path>) -> u8 {
        let line = "=".repeat(45);
        println!("\n{line}\n📊 BILAN DE L'OPÉRATION\n{line}");
        println!("✅ {label} : {}/{}", self.done, self.total);
        if self.skipped > 0 {
            println!("⏩ Fichiers ignorés : {}", self.skipped);
        }
        if self.errors > 0 {
            println!("⚠️  Erreurs : {}", self.errors);
        }
        if self.animated > 0 {
            println!(
                "⚠️  Animations réduites à leur première image : {}",
                self.animated
            );
        }
        println!("⏱️  Temps écoulé : {:.2} secondes", self.seconds);
        println!("📦 Taille initiale : {}", format_size(self.original));
        println!("📦 Taille finale : {}", format_size(self.size));
        let percent =
            100.0 * self.original.abs_diff(self.size) as f64 / self.original.max(1) as f64;
        let change = format_size(self.original.abs_diff(self.size));
        match self.size.cmp(&self.original) {
            std::cmp::Ordering::Less => println!("📉 Gain d'espace : {change} ({percent:.1} %)"),
            std::cmp::Ordering::Greater => println!("📈 Augmentation : {change} ({percent:.1} %)"),
            std::cmp::Ordering::Equal => println!("➖ Variation : aucune"),
        }
        if let Some(output) = output {
            println!("📂 Sortie : {}", output.display());
        }
        println!("{line}");
        if interrupt::requested() {
            130
        } else {
            u8::from(self.errors > 0)
        }
    }
}

//! Traitement parallèle d'un lot d'images, avec avancement et bilan.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::file_name;
use crate::core::format::format_size;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::progress::Progress;
use crate::media::image;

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

/// Noms de sortie déjà attribués pendant ce lot.
#[derive(Default)]
pub struct Names(Mutex<HashSet<String>>);

impl Names {
    /// Réserve un nom unique dans le lot, qu'il existe déjà ou non sur le disque.
    pub fn reserve(&self, path: &Path) -> PathBuf {
        self.find(path, |_| true)
    }

    /// Réserve un nom absent du lot et du disque.
    pub fn reserve_free(&self, path: &Path) -> PathBuf {
        self.find(path, |path| path.symlink_metadata().is_err())
    }

    fn find(&self, path: &Path, accept: impl Fn(&Path) -> bool) -> PathBuf {
        let mut used = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut candidate = path.to_path_buf();
        let mut index = 2;
        // Le nom est réservé sans tenir compte de la casse, comme sous Windows.
        while !accept(&candidate) || !used.insert(candidate.to_string_lossy().to_lowercase()) {
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            candidate = path.with_file_name(format!("{}_{index}.{extension}", super::stem(path)));
            index += 1;
        }
        candidate
    }
}

/// Traite chaque fichier ; une erreur n'arrête pas les autres.
///
/// `target_pixels` est la taille de sortie si elle est connue, pour limiter la
/// mémoire utilisée.
pub fn process(
    label: &'static str,
    files: &[PathBuf],
    target_pixels: u64,
    work: impl Fn(&Path) -> io::Result<Outcome> + Sync,
) -> Stats {
    let started = Instant::now();
    let _guard = interrupt::guard();
    let progress = Mutex::new(Progress::new(label, files.len()));
    let results = parallel::map(files, image::workers_for(files, target_pixels), |path| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_uniques_entre_threads() {
        let folder = std::env::temp_dir().join(format!("sudsuite_noms_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), "").unwrap();
        std::fs::write(folder.join("a_3.png"), "").unwrap();
        let names = Names::default();
        let items: Vec<usize> = (0..40).collect();
        let paths = parallel::map(&items, 8, |index| {
            names.reserve_free(&folder.join(if index % 2 == 0 { "a.png" } else { "A.png" }))
        });
        let unique: HashSet<_> = paths
            .iter()
            .map(|path| path.to_string_lossy().to_lowercase())
            .collect();
        assert_eq!(unique.len(), 40);
        assert!(paths.iter().all(|path| !path.exists()));
        let names = Names::default();
        assert_eq!(names.reserve(&folder.join("a.png")), folder.join("a.png"));
        assert_eq!(names.reserve(&folder.join("a.png")), folder.join("a_2.png"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

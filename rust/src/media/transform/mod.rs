//! Outils qui transforment des images : conversion, taille et compression.

mod batch;
pub mod compress;
pub mod convert;
pub mod master;
pub mod pdf;
mod questions;
pub mod resize;

pub use questions::quality_risk;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser;

use super::image::extension;
use crate::core::console::{ask_path, parse_args};
use crate::core::files::{clean_input_path, collect_files, expand_user};
use crate::core::output;
use crate::core::stage::Place;

#[derive(Parser)]
#[command(about = "Transforme des images ; les réglages sont demandés ensuite.")]
struct Cli {
    /// Fichiers ou dossiers
    paths: Vec<String>,
}

/// Chemins donnés et images qu'ils contiennent.
struct Inputs {
    first: PathBuf,
    files: Vec<PathBuf>,
}

/// Lit les chemins en argument ou les demande ; `Err` contient le code de sortie.
fn inputs(
    name: &'static str,
    arguments: &[String],
    extensions: &[&str],
) -> io::Result<Result<Inputs, u8>> {
    let cli: Cli = match parse_args(name, arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(Err(code)),
    };
    let mut paths = cli.paths;
    if paths.is_empty() {
        match ask_path(
            "Source",
            "Glissez un fichier ou un dossier (ou entrez le chemin)",
            Place::Any,
        )? {
            Some(path) => paths.push(path),
            None => return Ok(Err(0)),
        }
    }
    let paths = absolute(&paths)?;
    for path in paths.iter().filter(|path| !path.exists()) {
        say!("⚠️ Introuvable : {}", path.display());
    }
    let mut files = collect_files(&paths);
    files.retain(|path| extensions.contains(&&*extension(path)));
    if files.is_empty() {
        say!("❌ Aucun fichier pris en charge à traiter.");
        return Ok(Err(1));
    }
    say!("✅ {} fichier(s) détecté(s).", files.len());
    Ok(Ok(Inputs {
        first: paths[0].clone(),
        files,
    }))
}

fn absolute(paths: &[String]) -> io::Result<Vec<PathBuf>> {
    paths
        .iter()
        .map(|path| std::path::absolute(expand_user(&clean_input_path(path))))
        .collect()
}

impl Inputs {
    /// `dossier` donne `dossier_suffixe` ; un fichier, un sous-dossier voisin.
    /// La fenêtre peut réunir les résultats, rangés alors sous le nom de `task`.
    fn output_folder(&self, task: &str, suffix: &str, neighbour: &str) -> PathBuf {
        let shared = if self.first.is_dir() {
            output::folder_for(task, &self.first)
        } else {
            output::folder(task)
        };
        if let Some(folder) = shared {
            return folder;
        }
        if self.first.is_dir() {
            let mut name = self.first.file_name().unwrap_or_default().to_os_string();
            name.push(suffix);
            self.first.with_file_name(name)
        } else {
            parent(&self.first).join(neighbour)
        }
    }
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn file_size(path: &Path) -> io::Result<u64> {
    Ok(fs::metadata(path)?.len())
}

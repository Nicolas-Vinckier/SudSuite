//! Sud Compressor : allège des images, à côté des originaux.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use super::batch::{process, Outcome};
use super::questions::ask_quality;
use super::{file_name, file_size, inputs, stem};
use crate::core::console::{ask, ask_choice, ask_yes_no, print_banner};
use crate::core::files::{atomic_write, Names};
use crate::core::format::format_size;
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::{format_of, read, workers};

const EXTENSIONS: [&str; 6] = ["png", "jpeg", "jpg", "webp", "mpo", "gif"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settings {
    Lossless,
    Lossy { quality: u8, webp: bool },
}

impl Settings {
    fn mode(self) -> Mode {
        match self {
            Settings::Lossless => Mode::Best(100),
            Settings::Lossy { quality, .. } => Mode::Lossy(quality),
        }
    }

    /// Format de sortie d'une image, WebP si la conversion est demandée.
    fn format(self, path: &Path) -> Format {
        if matches!(self, Settings::Lossy { webp: true, .. }) {
            return Format::WebP;
        }
        match Format::of(format_of(path)) {
            format @ (Format::Jpeg | Format::WebP) => format,
            _ => Format::Png,
        }
    }

    fn output(self, path: &Path) -> PathBuf {
        path.with_file_name(format!(
            "{}_min.{}",
            stem(path),
            self.format(path).extension()
        ))
    }

    fn encode(self, path: &Path) -> io::Result<(Vec<u8>, bool)> {
        let picture = read(path, (None, None))?;
        let data = encode(
            &picture.image,
            picture.icc.as_deref(),
            self.format(path),
            self.mode(),
        )?;
        Ok((data, picture.animated))
    }
}

fn ask_settings() -> io::Result<Settings> {
    println!("\n🎨 MODE DE COMPRESSION");
    println!("1. SANS PERTE : optimisation sans dégradation");
    println!("2. AVEC PERTE : qualité réduite, fichier beaucoup plus léger");
    if ask_choice("\nVotre choix (1 ou 2) : ", &[true, false])? {
        return Ok(Settings::Lossless);
    }
    Ok(Settings::Lossy {
        quality: ask_quality(70)?,
        webp: ask_yes_no("Convertir en WebP pour un gain maximum ?", true)?,
    })
}

/// Compresse une image en demandant ses réglages, renvoyés si elle est enregistrée.
fn compress_one(path: &Path) -> io::Result<Option<Settings>> {
    let original = file_size(path)?;
    println!("\n[Info] Fichier en cours : {}", file_name(path));
    println!("[Poids] Taille originale : {}", format_size(original));
    let settings = ask_settings()?;
    println!("\n[Traitement] Compression en cours...");
    let (data, animated) = settings.encode(path)?;
    let size = data.len() as u64;
    if animated {
        println!("⚠️ Image animée : seule la première image sera gardée.");
    }
    let change = 100.0 * original.abs_diff(size) as f64 / original.max(1) as f64;
    let sizes = format!("de {} à {}", format_size(original), format_size(size));
    if size < original {
        println!("📉 Gain de {change:.2} % ({sizes})");
    } else {
        println!("📈 Taille augmentée de {change:.2} % ({sizes})");
    }
    if settings == Settings::Lossless {
        if size >= original {
            println!("ℹ️ L'image est déjà optimale, rien n'a été enregistré.");
            return Ok(None);
        }
    } else if !matches!(
        &*ask("\nEnregistrer avec cette qualité ? (o/n) : ")?.to_lowercase(),
        "o" | "oui"
    ) {
        println!("Opération annulée.");
        return Ok(None);
    }
    let output = settings.output(path);
    atomic_write(&output, &data)?;
    println!("✓ Fichier sauvegardé : {}", file_name(&output));
    Ok(Some(settings))
}

/// Applique les réglages de la première image aux suivantes.
fn compress_all(files: &[PathBuf], settings: Settings) -> u8 {
    // Deux sources de même nom (a.png, a.jpg) ne doivent pas viser la même sortie.
    let names = Names::default();
    let outputs: HashMap<&PathBuf, PathBuf> = files
        .iter()
        .map(|path| (path, names.reserve(&settings.output(path))))
        .collect();
    let stats = process("Compression", &files[1..], workers(files), |path| {
        let original = file_size(path)?;
        let (data, animated) = settings.encode(path)?;
        let size = data.len() as u64;
        if size >= original {
            return Ok(Outcome::Skipped);
        }
        atomic_write(&outputs[&path.to_path_buf()], &data)?;
        Ok(Outcome::Done {
            original,
            size,
            animated,
        })
    });
    stats.report("Autres images compressées", None)
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudCompressor");
    let files = match inputs("compressor", arguments, &EXTENSIONS)? {
        Ok(inputs) => inputs.files,
        Err(code) => return Ok(code),
    };
    if files.len() > 1 && ask_yes_no("\n📦 Appliquer les mêmes réglages à toutes ?", false)? {
        println!("\n--- Réglages choisis sur la première image ---");
        return Ok(match compress_one(&files[0])? {
            Some(settings) => compress_all(&files, settings),
            None => {
                println!("Traitement groupé abandonné.");
                0
            }
        });
    }
    let mut code = 0;
    for path in &files {
        match compress_one(path) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Err(error),
            Err(error) => {
                println!("❌ {} : {error}", file_name(path));
                code = 1;
            }
            Ok(_) => {}
        }
    }
    Ok(code)
}

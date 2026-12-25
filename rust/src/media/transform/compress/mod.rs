//! Sud Compressor : allège des images, à côté des originaux.

pub mod engine;
mod screen;

use std::io;
use std::path::{Path, PathBuf};

use super::batch::process;
use super::questions::ask_quality;
use super::{file_name, file_size, inputs};
use crate::core::console::{ask, ask_yes_no, print_banner};
use crate::core::files::atomic_write;
use crate::core::format::format_size;
use crate::core::question::Question;
use crate::core::screen::interactive;
use crate::media::image::workers;
use engine::{outputs, Settings, EXTENSIONS};

fn ask_settings() -> io::Result<Settings> {
    println!("\n🎨 MODE DE COMPRESSION");
    println!("1. SANS PERTE : optimisation sans dégradation");
    println!("2. AVEC PERTE : qualité réduite, fichier beaucoup plus léger");
    if Question::new("Mode").pick(
        "\nVotre choix (1 ou 2) : ",
        &[(true, "Sans perte", ""), (false, "Avec perte", "")],
    )? {
        return Ok(Settings::Lossless);
    }
    Ok(Settings::Lossy {
        quality: ask_quality(70)?,
        webp: ask_yes_no("WebP", "Convertir en WebP pour un gain maximum ?", true)?,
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
    let outputs = outputs(files, settings, None);
    let stats = process("Compression", &files[1..], workers(files), |path| {
        engine::compress(path, &outputs[path], settings)
    });
    stats.report("Autres images compressées", None)
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    if interactive() {
        return screen::run(arguments);
    }
    print_banner("SudCompressor");
    let files = match inputs("compressor", arguments, &EXTENSIONS)? {
        Ok(inputs) => inputs.files,
        Err(code) => return Ok(code),
    };
    if files.len() > 1
        && ask_yes_no(
            "Tout le lot",
            "\n📦 Appliquer les mêmes réglages à toutes ?",
            false,
        )?
    {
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

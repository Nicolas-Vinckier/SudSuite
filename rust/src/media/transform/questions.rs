//! Questions partagées par les outils d'images.

use std::io;
use std::path::PathBuf;

use super::file_name;
use crate::core::console::ask;
use crate::media::image::dimensions;
use crate::media::image::resize::Method;
use crate::media::image::save::Format;

/// Largeur et hauteur demandées ; une seule suffit.
pub type Dimensions = (Option<u32>, Option<u32>);

fn error<T>(message: &str) -> io::Result<T> {
    Err(io::Error::other(message))
}

fn print_dimensions(files: &[PathBuf]) {
    println!("📐 Dimensions d'origine (en pixels) :");
    let sample = if files.len() > 5 { &files[..1] } else { files };
    for path in sample {
        if let Ok((width, height)) = dimensions(path) {
            println!("   • {} : {width} × {height} px", file_name(path));
        }
    }
    if files.len() > 5 {
        println!("   ({} images au total)", files.len());
    }
}

fn ask_length(label: &str) -> io::Result<Option<u32>> {
    let answer = ask(&format!("{label} (laisser vide si auto) : "))?;
    if answer.is_empty() {
        return Ok(None);
    }
    match answer.parse() {
        Ok(length @ 1..=65535) => Ok(Some(length)),
        _ => error("Dimensions invalides : un nombre entier entre 1 et 65535 est attendu."),
    }
}

/// Demande les dimensions, puis la méthode si les deux sont fixées.
pub fn ask_resize(files: &[PathBuf]) -> io::Result<(Dimensions, Method)> {
    println!("\n--- 📏 DIMENSIONS CIBLES ---");
    print_dimensions(files);
    println!("💡 Laissez une dimension vide (Entrée) pour un calcul automatique du ratio.");
    let target = (ask_length("Largeur")?, ask_length("Hauteur")?);
    if target == (None, None) {
        return error("Au moins une dimension (largeur ou hauteur) doit être indiquée.");
    }
    if target.0.is_none() || target.1.is_none() {
        return Ok((target, Method::Fill));
    }
    println!("\n--- ⚙️ MÉTHODE DE REDIMENSIONNEMENT ---");
    println!("1. Remplissage (Recadrage centré)");
    println!("2. Adaptation (Bandes transparentes)");
    println!("3. Étirage (Peut déformer l'image)");
    let method = match &*ask("Votre choix (par défaut 1) : ")? {
        "" | "1" => Method::Fill,
        "2" => Method::Fit,
        "3" => Method::Stretch,
        _ => {
            println!("⚠️ Choix invalide, utilisation de 'Remplissage'.");
            Method::Fill
        }
    };
    Ok((target, method))
}

pub fn ask_format(formats: &[Format]) -> io::Result<Format> {
    println!("\n--- 🎯 FORMAT CIBLE ---");
    for (index, format) in formats.iter().enumerate() {
        println!("{}. {}", index + 1, format.name());
    }
    let choice = ask("\nChoisissez le format cible (numéro) : ")?
        .parse::<usize>()
        .unwrap_or(0);
    match choice.checked_sub(1).and_then(|index| formats.get(index)) {
        Some(format) => Ok(*format),
        None => error("Choix invalide."),
    }
}

/// Risque de dégradation à cette qualité, et sa description.
pub fn quality_risk(quality: u8) -> (&'static str, &'static str) {
    match quality {
        0..50 => (
            "ÉLEVÉ",
            "Artefacts visibles, flou et dégradation possible des couleurs.",
        ),
        50..80 => (
            "MODÉRÉ",
            "Légère perte de netteté, généralement acceptable pour le web.",
        ),
        _ => ("FAIBLE", "Perte généralement peu perceptible à l'œil nu."),
    }
}

/// Demande une qualité de 1 à 100 et décrit la perte attendue.
pub fn ask_quality(default: u8) -> io::Result<u8> {
    let answer = ask(&format!("Qualité souhaitée (1-100) [{default}] : "))?;
    let quality = answer
        .parse::<i64>()
        .map_or(default, |quality| quality.clamp(1, 100) as u8);
    let (risk, description) = quality_risk(quality);
    println!("[Risque {risk}] Qualité {quality}/100\n   {description}");
    Ok(quality)
}

/// Question où seul un « n » refuse.
pub fn confirm(prompt: &str) -> io::Result<bool> {
    let answer = ask(&format!("{prompt} (O/n) : "))?.to_lowercase();
    let accepted = !matches!(answer.as_str(), "n" | "non");
    if !accepted {
        println!("🚫 Opération annulée.");
    }
    Ok(accepted)
}

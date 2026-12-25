//! Questions partagées par les outils d'images.

use std::io;
use std::path::PathBuf;

use super::file_name;
use crate::core::question::{between, Question};
use crate::media::image::dimensions;
use crate::media::image::resize::Method;
use crate::media::image::save::Format;

/// Largeur et hauteur demandées ; une seule suffit.
pub type Dimensions = (Option<u32>, Option<u32>);

fn error<T>(message: &str) -> io::Result<T> {
    Err(io::Error::other(message))
}

fn print_dimensions(files: &[PathBuf]) {
    say!("📐 Dimensions d'origine (en pixels) :");
    let sample = if files.len() > 5 { &files[..1] } else { files };
    for path in sample {
        if let Ok((width, height)) = dimensions(path) {
            say!("   • {} : {width} × {height} px", file_name(path));
        }
    }
    if files.len() > 5 {
        say!("   ({} images au total)", files.len());
    }
}

fn ask_length(label: &str, required: bool) -> io::Result<Option<u32>> {
    let answer = Question::new(label)
        .hint("En pixels. Laissez vide pour la calculer à partir de l'autre.")
        .default("automatique")
        .check(&|answer| {
            if answer.is_empty() && required {
                return Err("Indiquez au moins une des deux dimensions.".into());
            }
            between(1, 65535)(answer)
        })
        .text(&format!("{label} (laisser vide si auto) : "))?;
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
    plain!("\n--- 📏 DIMENSIONS CIBLES ---");
    print_dimensions(files);
    plain!("💡 Laissez une dimension vide (Entrée) pour un calcul automatique du ratio.");
    let width = ask_length("Largeur", false)?;
    let target = (width, ask_length("Hauteur", width.is_none())?);
    if target == (None, None) {
        return error("Au moins une dimension (largeur ou hauteur) doit être indiquée.");
    }
    if target.0.is_none() || target.1.is_none() {
        return Ok((target, Method::Fill));
    }
    plain!("\n--- ⚙️ MÉTHODE DE REDIMENSIONNEMENT ---");
    let plain = "1. Remplissage (Recadrage centré)\n2. Adaptation (Bandes transparentes)\n\
                 3. Étirage (Peut déformer l'image)\nVotre choix (par défaut 1) : ";
    let options = [
        (
            "1",
            "Remplissage",
            "Remplit le cadre en recadrant au centre.",
        ),
        (
            "2",
            "Adaptation",
            "Garde l'image entière et ajoute des bandes.",
        ),
        ("3", "Étirage", "Remplit le cadre en déformant l'image."),
    ];
    let method = match &*Question::new("Méthode").choose(plain, &options)? {
        "" | "1" => Method::Fill,
        "2" => Method::Fit,
        "3" => Method::Stretch,
        _ => {
            say!("⚠️ Choix invalide, utilisation de 'Remplissage'.");
            Method::Fill
        }
    };
    Ok((target, method))
}

pub fn ask_format(formats: &[Format]) -> io::Result<Format> {
    plain!("\n--- 🎯 FORMAT CIBLE ---");
    let numbers: Vec<String> = (1..=formats.len()).map(|n| n.to_string()).collect();
    let mut plain = String::new();
    for (number, format) in numbers.iter().zip(formats) {
        plain += &format!("{number}. {}\n", format.name());
    }
    plain += "\nChoisissez le format cible (numéro) : ";
    let options: Vec<_> = numbers
        .iter()
        .zip(formats)
        .map(|(number, format)| (&**number, format.name(), ""))
        .collect();
    let choice = Question::new("Format")
        .choose(&plain, &options)?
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
    let shown = default.to_string();
    let answer = Question::new("Qualité")
        .hint("De 1 à 100. Plus haut : plus fidèle, mais plus lourd.")
        .default(&shown)
        .check(&between(1, 100))
        .text(&format!("Qualité souhaitée (1-100) [{default}] : "))?;
    let quality = answer
        .parse::<i64>()
        .map_or(default, |quality| quality.clamp(1, 100) as u8);
    let (risk, description) = quality_risk(quality);
    say!("[Risque {risk}] Qualité {quality}/100\n   {description}");
    Ok(quality)
}

/// Question où seul un « n » refuse.
pub fn confirm(label: &str, prompt: &str) -> io::Result<bool> {
    let answer = Question::new(label)
        .yes_no(&format!("{prompt} (O/n) : "))?
        .to_lowercase();
    let accepted = !matches!(answer.as_str(), "n" | "non");
    if !accepted {
        say!("🚫 Opération annulée.");
    }
    Ok(accepted)
}

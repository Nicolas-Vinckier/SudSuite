//! Sud Duplicate : doublons exacts et images visuellement similaires.

mod quarantine;
mod scan;

use std::env;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use clap::Parser;

use crate::core::console::{ask_path, parse_args, print_banner};
use crate::core::files::{clean_input_path, expand_user};
use crate::core::format::{format_size, format_size_short};
use crate::core::output;
use crate::core::question::Question;
use crate::core::stage::{self, Place, Way};
use scan::Group;

#[derive(Parser)]
#[command(about = "Détecte les fichiers en double.")]
struct Cli {
    /// Fichiers ou dossiers à analyser
    paths: Vec<String>,
    /// Chercher aussi les images similaires
    #[arg(long)]
    similar: bool,
    /// Distance visuelle de 0 à 16
    #[arg(long, default_value_t = 6, value_parser = clap::value_parser!(u32).range(0..=16))]
    threshold: u32,
    /// Déplacer les doublons exacts dans ce dossier
    #[arg(long)]
    quarantine: Option<String>,
    /// Confirmer la quarantaine non-interactivement
    #[arg(long)]
    yes: bool,
}

fn print_groups(title: &str, groups: &[Group]) {
    if groups.is_empty() {
        return;
    }
    say!("\n{title}");
    for (index, group) in groups.iter().enumerate() {
        let suffix = group
            .distance
            .map(|distance| format!(" — distance max {distance}"))
            .unwrap_or_default();
        say!(
            "\n  Groupe {} ({} récupérables){suffix}",
            index + 1,
            format_size(group.recoverable_bytes())
        );
        for file in &group.files {
            say!("    • {} ({})", file.path.display(), format_size(file.size));
        }
    }
}

/// Dossier de quarantaine choisi, ou `None` si rien ne doit être déplacé.
fn quarantine_destination(cli: &Cli) -> io::Result<Option<PathBuf>> {
    if let Some(folder) = &cli.quarantine {
        let folder = clean_input_path(folder);
        return Ok((!folder.is_empty()).then(|| expand_user(&folder)));
    }
    if !cli.yes {
        let answer = Question::new("Mettre de côté")
            .hint("Déplace les copies exactes en quarantaine ; un exemplaire reste en place.")
            .default("n")
            .yes_no("\nDéplacer les copies exactes en quarantaine ? [o/N] : ")?;
        if !matches!(answer.to_lowercase().as_str(), "o" | "oui") {
            return Ok(None);
        }
    }
    let name = Local::now().format("SudDuplicate_Quarantaine_%Y%m%d_%H%M%S");
    let folder = match output::folder("Doublons mis de côté") {
        Some(folder) => folder,
        None => env::current_dir()?,
    };
    Ok(Some(folder.join(name.to_string())))
}

/// Donne à la fenêtre la liste des doublons.
fn tell(report: &scan::Report, roots: &[PathBuf], recoverable: u64) {
    let shown = |path: &Path| {
        let short = roots.iter().find_map(|root| path.strip_prefix(root).ok());
        let short = short.filter(|short| !short.as_os_str().is_empty());
        short.unwrap_or(path).display().to_string()
    };
    for (groups, way, verb) in [
        (&report.exact_groups, Way::Done, "Même contenu que"),
        (&report.similar_groups, Way::Skipped, "Ressemble à"),
    ] {
        for group in groups {
            let Some((first, others)) = group.files.split_first() else {
                continue;
            };
            let size = format_size_short(first.size);
            stage::deed(Way::Kept, &shown(&first.path), &size, 0);
            for file in others {
                let note = format!("{verb} {}", shown(&first.path));
                stage::deed(way, &shown(&file.path), &note, 0);
            }
        }
    }
    for error in &report.errors {
        stage::deed(Way::Failed, error, "Fichier non analysé", 0);
    }
    let title = match report.exact_groups.len() {
        0 => "Aucun doublon".into(),
        _ => format!("{} à récupérer", format_size_short(recoverable)),
    };
    let detail = format!("{} fichiers comparés.", report.scanned_files);
    stage::verdict(&title, &detail);
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudDuplicate");
    let cli: Cli = match parse_args("duplicate", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let paths = if cli.paths.is_empty() {
        match ask_path("Source", "📂 Fichier ou dossier à analyser", Place::Any)? {
            Some(path) => vec![path],
            None => return Ok(0),
        }
    } else {
        cli.paths.clone()
    };
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|path| clean_input_path(path))
        .filter(|path| !path.is_empty())
        .map(|path| expand_user(&path))
        .collect();
    if !paths.iter().any(|path| path.exists()) {
        say!("❌ Aucun chemin valide à analyser.");
        return Ok(2);
    }

    say!("🔍 Analyse des tailles et empreintes...");
    let report = scan::scan_duplicates(&paths, cli.similar.then_some(cli.threshold));
    print_groups("📎 Doublons exacts", &report.exact_groups);
    print_groups(
        "🖼️  Images visuellement similaires (à vérifier)",
        &report.similar_groups,
    );

    let recoverable = report
        .exact_groups
        .iter()
        .map(Group::recoverable_bytes)
        .sum();
    say!("\n{}", "=".repeat(52));
    say!("📊 Fichiers analysés : {}", report.scanned_files);
    say!("📚 Groupes exacts : {}", report.exact_groups.len());
    say!("💾 Espace récupérable sûr : {}", format_size(recoverable));
    if !report.errors.is_empty() {
        say!("⚠️  Fichiers non analysés : {}", report.errors.len());
        for error in report.errors.iter().take(10) {
            say!("    • {error}");
        }
    }
    say!("{}", "=".repeat(52));
    tell(&report, &paths, recoverable);

    if report.exact_groups.is_empty() {
        return Ok(0);
    }
    let Some(destination) = quarantine_destination(&cli)? else {
        return Ok(0);
    };
    let result = quarantine::quarantine(&report.exact_groups, &destination)?;
    say!(
        "✅ {} fichier(s) déplacé(s) vers {}",
        result.moved_files,
        result.destination.display()
    );
    let title = match result.moved_files {
        1 => "Une copie mise de côté".into(),
        count => format!("{count} copies mises de côté"),
    };
    let mut detail = "L'original de chaque fichier est resté à sa place.".to_string();
    if !result.changed.is_empty() {
        detail += &format!(
            " Laissés en place, car modifiés depuis l'analyse : {}.",
            result.changed.len()
        );
    }
    stage::verdict(&title, &detail);
    for path in &result.changed {
        say!(
            "⚠️  Laissé en place, modifié depuis l'analyse : {}",
            path.display()
        );
    }
    say!("↩️  Le manifeste permet de retrouver chaque emplacement d'origine.");
    Ok(0)
}

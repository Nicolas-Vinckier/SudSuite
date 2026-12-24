//! Sud Rename : copie les médias d'un dossier sous un nom tiré de leur date.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};
use clap::Parser;

use super::is_media;
use crate::core::console::{ask, parse_args, print_banner};
use crate::core::files::{clean_input_path, copy_new, expand_user};
use crate::core::interrupt;
use crate::core::progress::Progress;

const DEFAULT_PATTERN: &str = "YYYYMMDD_HHmmSS_#";
const PREVIEW: usize = 5;
const SHOWN_ERRORS: usize = 10;

#[derive(Parser)]
#[command(about = "Copie les images et vidéos d'un dossier en les renommant selon leur date.")]
struct Cli {}

struct Copy {
    source: PathBuf,
    target: PathBuf,
}

/// Remplace les symboles YYYY, MM, DD, HH, mm et SS du motif.
fn format_date(date: &DateTime<Local>, pattern: &str) -> String {
    [
        ("YYYY", "%Y"),
        ("MM", "%m"),
        ("DD", "%d"),
        ("HH", "%H"),
        ("mm", "%M"),
        ("SS", "%S"),
    ]
    .iter()
    .fold(pattern.to_string(), |text, (symbol, code)| {
        text.replace(symbol, &date.format(code).to_string())
    })
}

fn is_valid_pattern(pattern: &str) -> bool {
    !pattern
        .contains(|character: char| r#"/\:*?"<>|"#.contains(character) || character.is_control())
}

/// Médias placés directement dans `folder`, du plus ancien au plus récent.
fn list_media(folder: &Path) -> io::Result<Vec<(PathBuf, SystemTime)>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if is_media(&path) && path.is_file() {
            let modified = fs::metadata(&path)?.modified()?;
            files.push((path, modified));
        }
    }
    files.sort_by_key(|(_, modified)| *modified);
    Ok(files)
}

/// Attribue à chaque fichier un nom libre, sur le disque comme dans le lot.
fn plan(files: &[(PathBuf, SystemTime)], target_folder: &Path, pattern: &str) -> Vec<Copy> {
    let mut used = HashSet::new();
    let mut counters: HashMap<String, usize> = HashMap::new();
    files
        .iter()
        .map(|(source, modified)| {
            let base = format_date(&DateTime::from(*modified), pattern);
            let extension = source
                .extension()
                .map(|extension| format!(".{}", extension.to_string_lossy()))
                .unwrap_or_default();
            // Sans « # », le premier fichier garde le nom exact du motif.
            let first = usize::from(base.contains('#'));
            let counter = counters
                .entry(format!("{base}{extension}"))
                .or_insert(first);
            let target = loop {
                let name = match *counter {
                    0 => base.clone(),
                    index if base.contains('#') => base.replace('#', &index.to_string()),
                    index => format!("{base}_{index}"),
                };
                *counter += 1;
                let name = format!("{name}{extension}");
                let target = target_folder.join(&name);
                // Windows ne distingue pas les majuscules.
                if target.symlink_metadata().is_err() && used.insert(name.to_lowercase()) {
                    break target;
                }
            };
            Copy {
                source: source.clone(),
                target,
            }
        })
        .collect()
}

/// Dossier voisin `[Nom]_renamed` ; à la racine d'un disque, `_renamed` dedans.
fn target_folder(folder: &Path) -> PathBuf {
    match folder.file_name() {
        Some(name) => {
            let mut name = name.to_os_string();
            name.push("_renamed");
            folder.with_file_name(name)
        }
        None => folder.join("_renamed"),
    }
}

fn ask_folder() -> io::Result<PathBuf> {
    loop {
        let answer = ask("\n📂 Chemin du dossier à traiter (ou glissez-déposez) : ")?;
        let answer = clean_input_path(&answer);
        if !answer.is_empty() {
            let folder = std::path::absolute(expand_user(&answer))?;
            if folder.is_dir() {
                return Ok(folder);
            }
        }
        println!("❌ Dossier invalide. Veuillez réessayer.");
    }
}

fn ask_pattern() -> io::Result<String> {
    println!("\n--- Format de renommage ---");
    println!(
        "Symboles : YYYY (Année), MM (Mois), DD (Jour), HH (Heure), mm (Minute), SS (Seconde)"
    );
    println!("Utilisez '#' pour placer le numéro des fichiers de même date.");
    println!("Exemple : {DEFAULT_PATTERN}");
    loop {
        let answer = ask(&format!("Format souhaité (défaut: {DEFAULT_PATTERN}) : "))?;
        if answer.is_empty() {
            return Ok(DEFAULT_PATTERN.to_string());
        }
        if is_valid_pattern(&answer) {
            return Ok(answer);
        }
        println!("❌ Le motif doit former un nom de fichier, sans chemin ni / \\ : * ? \" < > |");
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Renvoie le nombre de copies réussies et les erreurs.
fn copy_all(copies: &[Copy]) -> (usize, Vec<String>) {
    let _guard = interrupt::guard();
    let mut progress = Progress::new("Renommage", copies.len());
    let mut copied = 0;
    let mut errors = Vec::new();
    for copy in copies {
        if interrupt::requested() {
            break;
        }
        let name = file_name(&copy.source);
        match copy_new(&copy.source, &copy.target) {
            Ok(()) => copied += 1,
            Err(error) => errors.push(format!("{name} : {error}")),
        }
        progress.advance(&name);
    }
    (copied, errors)
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudRenamer");
    if let Err(code) = parse_args::<Cli>("rename", arguments) {
        return Ok(code);
    }
    let folder = ask_folder()?;
    let files = list_media(&folder)?;
    if files.is_empty() {
        println!("⚠️ Aucun fichier média trouvé dans ce dossier.");
        return Ok(0);
    }
    println!("✅ {} fichiers trouvés.", files.len());

    let pattern = ask_pattern()?;
    let destination = target_folder(&folder);
    let copies = plan(&files, &destination, &pattern);
    println!("\n🧐 Prévisualisation ({PREVIEW} premiers fichiers) :");
    for copy in copies.iter().take(PREVIEW) {
        println!(
            "  {}  ->  {}",
            file_name(&copy.source),
            file_name(&copy.target)
        );
    }
    println!("\n📂 Dossier de destination : {}", destination.display());
    let answer = ask("\n🚀 Confirmer la copie et le renommage ? (O/N) : ")?;
    if !matches!(answer.to_lowercase().as_str(), "o" | "oui") {
        println!("❌ Opération annulée.");
        return Ok(0);
    }

    fs::create_dir_all(&destination)?;
    println!("\n🔄 Traitement en cours...");
    let (copied, errors) = copy_all(&copies);
    let interrupted = interrupt::requested();
    if interrupted {
        println!("\n👋 Arrêt demandé. Les fichiers déjà copiés sont conservés.");
    } else {
        println!("\n✅ Opération terminée !");
    }
    println!("📊 Fichiers copiés et renommés : {copied}");
    println!("📂 Retrouvez vos fichiers dans : {}", destination.display());
    if !errors.is_empty() {
        println!("⚠️ Erreurs rencontrées : {}", errors.len());
        for error in errors.iter().take(SHOWN_ERRORS) {
            println!("    • {error}");
        }
    }
    Ok(match (interrupted, errors.is_empty()) {
        (true, _) => 130,
        (_, false) => 1,
        _ => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn symboles_et_motifs_valides() {
        let date = Local.with_ymd_and_hms(2026, 9, 7, 2, 34, 56).unwrap();
        assert_eq!(format_date(&date, "YYYY-MM-DD_HHmmSS"), "2026-09-07_023456");
        assert_eq!(format_date(&date, "été #"), "été #");
        assert!(is_valid_pattern(DEFAULT_PATTERN));
        for pattern in ["../x", "a\\b", "C:x", "a*", "a?", "a\tb"] {
            assert!(!is_valid_pattern(pattern), "{pattern}");
        }
    }

    #[test]
    fn numeros_libres_sans_ecrasement() {
        let folder = std::env::temp_dir().join(format!("sudsuite_plan_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("photo_1.jpg"), "").unwrap();
        fs::write(folder.join("fixe.png"), "").unwrap();
        let names = |sources: &[&str], pattern: &str| -> Vec<String> {
            let files: Vec<_> = sources
                .iter()
                .map(|name| (PathBuf::from(name), SystemTime::now()))
                .collect();
            let copies = plan(&files, &folder, pattern);
            copies.iter().map(|copy| file_name(&copy.target)).collect()
        };
        assert_eq!(
            names(&["a.jpg", "b.jpg", "c.png"], "photo_#"),
            ["photo_2.jpg", "photo_3.jpg", "photo_1.png"]
        );
        assert_eq!(
            names(&["a.png", "b.png"], "fixe"),
            ["fixe_1.png", "fixe_2.png"]
        );
        assert_eq!(names(&["a.png", "b.png"], "x"), ["x.png", "x_1.png"]);
        // Deux noms qui ne diffèrent que par la casse seraient le même fichier.
        assert_eq!(names(&["a.png", "b.PNG"], "x"), ["x.png", "x_1.PNG"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn dossier_de_destination() {
        let folder = std::env::temp_dir().join("Photos été");
        assert_eq!(
            target_folder(&folder),
            std::env::temp_dir().join("Photos été_renamed")
        );
        let root = folder.ancestors().last().unwrap();
        assert_eq!(target_folder(root), root.join("_renamed"));
    }
}

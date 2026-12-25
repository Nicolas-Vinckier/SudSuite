//! Sud Rename : copie les médias d'un dossier sous un nom tiré de leur date.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDateTime};
use clap::Parser;

use super::is_media;
use super::taken::{moment, Undated};
use crate::core::console::{parse_args, print_banner};
use crate::core::files::{clean_input_path, copy_new, expand_user, reason};
use crate::core::interrupt;
use crate::core::output;
use crate::core::progress::Progress;
use crate::core::question::{is_folder, steps, Question};
use crate::core::stage::{self, Place, Way};

pub const DEFAULT_PATTERN: &str = "YYYYMMDD_HHmmSS_#";
const PREVIEW: usize = 5;
const SHOWN_ERRORS: usize = 10;

#[derive(Parser)]
#[command(
    about = "Copie les images et vidéos d'un dossier en les renommant selon leur date de prise de vue."
)]
struct Cli {}

struct Copy {
    source: PathBuf,
    target: PathBuf,
}

/// Remplace les symboles YYYY, MM, DD, HH, mm et SS du motif.
fn format_date(date: &NaiveDateTime, pattern: &str) -> String {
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

/// Nom que ce motif donnerait à la première photo du dossier, ou à une photo
/// prise maintenant.
pub fn example(folder: Option<&Path>, pattern: &str) -> Result<String, String> {
    if pattern.is_empty() || !is_valid_pattern(pattern) {
        return Err("Un nom de fichier ne peut pas contenir / \\ : * ? \" < > |".into());
    }
    // Appelé à chaque affichage : une seule photo est lue.
    let first = folder.and_then(|folder| {
        let path = media_in(folder).ok()?.into_iter().next()?;
        let date = moment(&path).ok()?.date;
        Some((path, date))
    });
    let (path, date) = first.unwrap_or_else(|| ("photo.jpg".into(), Local::now().naive_local()));
    let copies = plan(&[(path, date)], Path::new(""), pattern);
    let name = |path: &Path| file_name(path);
    Ok(format!(
        "{} devient {}",
        name(&copies[0].source),
        name(&copies[0].target)
    ))
}

fn is_valid_pattern(pattern: &str) -> bool {
    !pattern
        .contains(|character: char| r#"/\:*?"<>|"#.contains(character) || character.is_control())
}

/// Médias placés directement dans `folder`, par nom.
fn media_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if is_media(&path) && path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Médias du plus ancien au plus récent, et ceux qui n'indiquent pas leur prise de vue.
fn list_media(folder: &Path) -> io::Result<(Vec<(PathBuf, NaiveDateTime)>, Undated)> {
    let mut files = Vec::new();
    let mut undated = Undated::default();
    for path in media_in(folder)? {
        let moment = moment(&path)?;
        undated.add(moment.origin);
        files.push((path, moment.date));
    }
    files.sort_by_key(|(_, date)| *date);
    Ok((files, undated))
}

/// Attribue à chaque fichier un nom libre, sur le disque comme dans le lot.
fn plan(files: &[(PathBuf, NaiveDateTime)], target_folder: &Path, pattern: &str) -> Vec<Copy> {
    let mut used = HashSet::new();
    let mut counters: HashMap<String, usize> = HashMap::new();
    files
        .iter()
        .map(|(source, date)| {
            let base = format_date(date, pattern);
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
        let answer = Question::new("Dossier")
            .hint("Glissez ici le dossier de photos et vidéos à renommer.")
            .place(Place::Folder)
            .check(&is_folder)
            .text("\n📂 Chemin du dossier à traiter (ou glissez-déposez) : ")?;
        let answer = clean_input_path(&answer);
        if !answer.is_empty() {
            let folder = std::path::absolute(expand_user(&answer))?;
            if folder.is_dir() {
                return Ok(folder);
            }
        }
        say!("❌ Dossier invalide. Veuillez réessayer.");
    }
}

fn ask_pattern() -> io::Result<String> {
    plain!("\n--- Format de renommage ---");
    plain!("Symboles : YYYY (Année), MM (Mois), DD (Jour), HH (Heure), mm (Minute), SS (Seconde)");
    plain!("Utilisez '#' pour placer le numéro des fichiers de même date.");
    plain!("Exemple : {DEFAULT_PATTERN}");
    loop {
        let answer = Question::new("Format des noms")
            .hint("YYYY année, MM mois, DD jour, HH heure, mm minute, SS seconde, # numéro.")
            .default(DEFAULT_PATTERN)
            .check(&|answer| {
                if answer.is_empty() || is_valid_pattern(answer) {
                    return Ok(());
                }
                Err("Un nom de fichier est attendu, sans / \\ : * ? \" < > |".into())
            })
            .text(&format!("Format souhaité (défaut: {DEFAULT_PATTERN}) : "))?;
        if answer.is_empty() {
            return Ok(DEFAULT_PATTERN.to_string());
        }
        if is_valid_pattern(&answer) {
            return Ok(answer);
        }
        say!("❌ Le motif doit former un nom de fichier, sans chemin ni / \\ : * ? \" < > |");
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
            Ok(()) => {
                copied += 1;
                let note = format!("Copiée sous {}", file_name(&copy.target));
                stage::deed(Way::Done, &name, &note, 0);
            }
            Err(error) => {
                stage::deed(Way::Failed, &name, &reason(&error), 0);
                errors.push(format!("{name} : {error}"));
            }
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
    let answers = steps(|| {
        let folder = ask_folder()?;
        let (files, undated) = list_media(&folder)?;
        if files.is_empty() {
            say!("⚠️ Aucun fichier média trouvé dans ce dossier.");
            return Ok(None);
        }
        say!("✅ {} fichiers trouvés.", files.len());
        undated.report();

        let pattern = ask_pattern()?;
        let destination = output::folder_for("Photos renommées", &folder)
            .unwrap_or_else(|| target_folder(&folder));
        let copies = plan(&files, &destination, &pattern);
        say!("\n🧐 Prévisualisation ({PREVIEW} premiers fichiers) :");
        for copy in copies.iter().take(PREVIEW) {
            say!(
                "  {}  ->  {}",
                file_name(&copy.source),
                file_name(&copy.target)
            );
        }
        say!("\n📂 Dossier de destination : {}", destination.display());
        let answer = Question::new("Copier et renommer")
            .yes_no("\n🚀 Confirmer la copie et le renommage ? (O/N) : ")?;
        if !matches!(answer.to_lowercase().as_str(), "o" | "oui") {
            say!("❌ Opération annulée.");
            return Ok(None);
        }
        Ok(Some((destination, copies)))
    })?;
    let Some((destination, copies)) = answers else {
        return Ok(0);
    };

    fs::create_dir_all(&destination)?;
    say!("\n🔄 Traitement en cours...");
    let (copied, errors) = copy_all(&copies);
    let interrupted = interrupt::requested();
    if interrupted {
        say!("\n👋 Arrêt demandé. Les fichiers déjà copiés sont conservés.");
    } else {
        say!("\n✅ Opération terminée !");
    }
    say!("📊 Fichiers copiés et renommés : {copied}");
    say!("📂 Retrouvez vos fichiers dans : {}", destination.display());
    if !errors.is_empty() {
        say!("⚠️ Erreurs rencontrées : {}", errors.len());
        for error in errors.iter().take(SHOWN_ERRORS) {
            say!("    • {error}");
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
    use chrono::NaiveDate;

    #[test]
    fn symboles_et_motifs_valides() {
        let date = NaiveDate::from_ymd_opt(2026, 9, 7).unwrap();
        let date = date.and_hms_opt(2, 34, 56).unwrap();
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
                .map(|name| (PathBuf::from(name), Local::now().naive_local()))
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

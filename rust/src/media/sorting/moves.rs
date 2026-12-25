//! Déplacements, restauration et suppression des médias triés.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;

use super::date::{date_of, Place};
use super::Config;
use crate::core::files::{
    collect_files, is_ignored_directory, move_file, paths_overlap, reason, unique_path,
};
use crate::core::interrupt;
use crate::core::progress::Progress;
use crate::core::stage::{self, Way};
use crate::media::is_media;
use crate::media::taken::{Origin, Undated};

const SHOWN: usize = 10;

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn media_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = collect_files(&[folder.to_path_buf()]);
    files.retain(|path| is_media(path));
    files
}

fn check_folders(config: &Config) -> io::Result<()> {
    if paths_overlap(&config.source, &config.destination)? {
        return Err(io::Error::other(
            "Les dossiers source et destination doivent être distincts et ne pas être \
             imbriqués l'un dans l'autre.",
        ));
    }
    Ok(())
}

fn create(folder: &Path, label: &str) -> io::Result<()> {
    if !folder.is_dir() {
        fs::create_dir_all(folder)?;
        say!("{label} créé : {}", folder.display());
    }
    Ok(())
}

fn print_list(title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    say!("\n{title} : {}", items.len());
    for item in items.iter().take(SHOWN) {
        say!("    • {item}");
    }
    if items.len() > SHOWN {
        say!("    • ...");
    }
}

/// Supprime les dossiers vides, sans toucher aux dossiers techniques ou cachés
/// (un dossier vide de `.git` peut être indispensable) ni aux liens.
fn remove_empty_folders(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_folder || is_ignored_directory(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        remove_empty_folders(&path);
        // `remove_dir` refuse un dossier qui contient encore quelque chose.
        if fs::remove_dir(&path).is_ok() {
            say!("Dossier vide supprimé : {}", path.display());
        }
    }
}

/// Bilan commun ; renvoie le code de sortie.
fn finish(cleaned: &Path, errors: &[String], summary: String) -> u8 {
    print_list("⚠️  Erreurs, fichiers laissés en place", errors);
    if interrupt::requested() {
        say!("\n👋 Arrêt demandé. {summary}");
        return 130;
    }
    say!("\nNettoyage de '{}'...", cleaned.display());
    remove_empty_folders(cleaned);
    say!("\n✅ Terminé ! {summary}");
    u8::from(!errors.is_empty())
}

/// Range un média ; renvoie son sous-dossier et l'origine de sa date, ou `None`
/// si elle est inconnue.
fn sort_file(
    config: &Config,
    path: &Path,
    name: &str,
) -> io::Result<Option<(String, Option<Origin>)>> {
    let Some(Place {
        year,
        month,
        origin,
    }) = date_of(path, name, config.mode, config.format)?
    else {
        return Ok(None);
    };
    let mut target = config.destination.join(year).join(month).join(name);
    if target.symlink_metadata().is_ok() {
        let folder = config.destination.join("doublon").join(month);
        target = unique_path(&folder.join(name));
    }
    let folder = target.parent().unwrap_or(&config.destination);
    fs::create_dir_all(folder)?;
    move_file(path, &target)?;
    let place = folder.strip_prefix(&config.destination).unwrap_or(folder);
    Ok(Some((place.display().to_string(), origin)))
}

pub fn sort(config: &Config) -> io::Result<u8> {
    check_folders(config)?;
    create(&config.source, "Répertoire source")?;
    create(&config.destination, "Répertoire de destination")?;
    create(
        &config.destination.join("doublon"),
        "Répertoire des doublons",
    )?;

    let _guard = interrupt::guard();
    let files = media_files(&config.source);
    let (mut sorted, mut undated) = (0, Undated::default());
    let (mut unknown, mut errors) = (Vec::new(), Vec::new());
    let mut progress = Progress::new("Tri des médias", files.len());
    for path in &files {
        if interrupt::requested() {
            break;
        }
        let name = file_name(path);
        match sort_file(config, path, &name) {
            Ok(Some((folder, origin))) => {
                sorted += 1;
                if let Some(origin) = origin {
                    undated.add(origin);
                }
                let reason = match origin {
                    Some(Origin::Name) => ", selon la date de son nom",
                    Some(Origin::Modified) => ", selon sa date de modification",
                    _ => "",
                };
                let note = format!("Rangée dans {folder}{reason}");
                stage::deed(Way::Done, &name, &note, 0);
            }
            Ok(None) => {
                let note = "Date introuvable, laissée en place";
                stage::deed(Way::Skipped, &name, note, 0);
                unknown.push(name.clone());
            }
            Err(error) => {
                stage::deed(Way::Failed, &name, &reason(&error), 0);
                errors.push(format!("{} : {error}", path.display()));
            }
        }
        progress.advance(&name);
    }
    drop(progress);
    print_list(
        "❔ Date introuvable dans le nom, fichiers non classés",
        &unknown,
    );
    undated.report();
    let summary = format!("{sorted} fichier(s) média(s) classé(s).");
    let code = finish(&config.source, &errors, summary);
    say!("📂 Sortie : {}", config.destination.display());
    Ok(code)
}

/// Ramène tous les médias de la destination à la racine de la source.
pub fn restore(config: &Config) -> io::Result<u8> {
    check_folders(config)?;
    if !config.destination.is_dir() {
        return Err(io::Error::other(format!(
            "Le dossier destination '{}' n'existe pas.",
            config.destination.display()
        )));
    }
    create(&config.source, "Répertoire source")?;

    say!("\n--- Lancement du tri inverse (Destination -> Source) ---");
    let _guard = interrupt::guard();
    let files = media_files(&config.destination);
    let (mut restored, mut errors) = (0, Vec::new());
    let mut progress = Progress::new("Restauration", files.len());
    for path in &files {
        if interrupt::requested() {
            break;
        }
        let name = file_name(path);
        let mut target = config.source.join(&name);
        if target.symlink_metadata().is_ok() {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let extension = path
                .extension()
                .map(|extension| format!(".{}", extension.to_string_lossy()))
                .unwrap_or_default();
            let time = Local::now().format("%H%M%S");
            target =
                unique_path(&target.with_file_name(format!("{stem}_restaure_{time}{extension}")));
        }
        match move_file(path, &target) {
            Ok(()) => {
                restored += 1;
                stage::deed(Way::Done, &name, "Remise dans le dossier de départ", 0);
            }
            Err(error) => {
                stage::deed(Way::Failed, &name, &reason(&error), 0);
                errors.push(format!("{} : {error}", path.display()));
            }
        }
        progress.advance(&name);
    }
    drop(progress);
    let summary = format!(
        "{restored} fichier(s) restauré(s) vers '{}'.",
        config.source.display()
    );
    Ok(finish(&config.destination, &errors, summary))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Content {
    pub files: usize,
    /// Fichiers qui ne sont ni des images ni des vidéos.
    pub others: usize,
    pub folders: usize,
}

/// Compte tout ce que contient `folder`, y compris les éléments cachés.
pub fn count(folder: &Path, content: &mut Content) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    content.folders += 1;
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            count(&entry.path(), content);
        } else {
            content.files += 1;
            content.others += usize::from(!is_media(&entry.path()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dossiers_vides_et_comptage() {
        let base = std::env::temp_dir().join(format!("sudsuite_vides_{}", std::process::id()));
        for folder in ["a/b/c", ".git/refs", "plein"] {
            fs::create_dir_all(base.join(folder)).unwrap();
        }
        fs::write(base.join("plein/notes.txt"), "x").unwrap();
        fs::write(base.join(".git/photo.PNG"), "x").unwrap();
        let mut content = Content::default();
        count(&base, &mut content);
        count(&base.join("absent"), &mut content);
        assert_eq!(
            content,
            Content {
                files: 2,
                others: 1,
                folders: 7
            }
        );
        remove_empty_folders(&base);
        assert!(!base.join("a").exists());
        assert!(base.join(".git/refs").is_dir() && base.join("plein").is_dir());
        fs::remove_dir_all(base).unwrap();
    }
}

//! Sud Integrity : manifeste SHA-256 d'un dossier et vérification.
//!
//! Le format est celui de la version Python : un manifeste créé par l'une se
//! vérifie avec l'autre.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use clap::{Args, Parser, Subcommand};
use serde_json::{json, Value};

use crate::core::console::{ask_path, parse_args, print_banner};
use crate::core::files::{
    atomic_write_json, clean_input_path, collect_files, expand_user, iso_timestamp, modified_ns,
    resolve, sha256_file,
};
use crate::core::output;
use crate::core::parallel::{self, FILE_WORKERS};
use crate::core::question::Question;
use crate::core::stage::{self, Place, Way};

const FORMAT: &str = "sudsuite-integrity-v1";
const ALGORITHM: &str = "sha256";

#[derive(Parser)]
#[command(about = "Crée ou vérifie un manifeste SHA-256.")]
struct Cli {
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Créer un manifeste
    Create(CreateArgs),
    /// Vérifier un manifeste
    Verify(VerifyArgs),
}

#[derive(Args, Default)]
struct CreateArgs {
    /// Dossier à protéger
    root: Option<String>,
    /// Chemin du manifeste JSON
    #[arg(short, long)]
    output: Option<String>,
}

#[derive(Args, Default)]
struct VerifyArgs {
    /// Manifeste JSON
    manifest: Option<String>,
    /// Dossier à contrôler
    #[arg(long)]
    root: Option<String>,
    /// Ne pas signaler les nouveaux fichiers
    #[arg(long)]
    ignore_new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Missing,
    Modified,
    Unexpected,
    Error,
}

#[derive(Debug, PartialEq, Eq)]
struct Issue {
    path: String,
    kind: Kind,
    detail: String,
}

#[derive(Debug, Default)]
struct Report {
    checked_files: usize,
    unchanged_files: usize,
    issues: Vec<Issue>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Chemin relatif portable, avec des `/` ; un lien sortant du dossier est refusé.
fn relative_path(path: &Path, root: &Path) -> io::Result<String> {
    let real = resolve(path)?;
    let relative = real
        .strip_prefix(root)
        .map_err(|_| invalid(format!("Fichier hors du dossier : {}", path.display())))?;
    let parts: Vec<_> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Ok(parts.join("/"))
}

/// Refuse tout chemin de manifeste qui sortirait du dossier contrôlé.
fn safe_manifest_path(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let parts: Vec<_> = relative
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if relative.starts_with('/') || parts.is_empty() || parts.contains(&"..") {
        return Err(invalid(format!(
            "Chemin non sûr dans le manifeste : '{relative}'"
        )));
    }
    let candidate = resolve(
        &parts
            .iter()
            .fold(root.to_path_buf(), |path, part| path.join(part)),
    )?;
    if !candidate.starts_with(root) {
        return Err(invalid(format!(
            "Chemin hors du dossier contrôlé : '{relative}'"
        )));
    }
    Ok(candidate)
}

fn create_manifest(root: &Path, output: &Path) -> io::Result<usize> {
    let mut files = Vec::new();
    for path in collect_files(&[root.to_path_buf()]) {
        if resolve(&path)? != output {
            files.push(path);
        }
    }
    let entries = parallel::map(
        &files,
        FILE_WORKERS,
        |path| -> io::Result<(String, Value)> {
            let metadata = fs::metadata(path)?;
            let relative = relative_path(path, root)?;
            let entry = json!({
                "path": relative,
                "size": metadata.len(),
                "modified_ns": modified_ns(&metadata)?,
                "sha256": sha256_file(path)?,
            });
            Ok((relative.to_lowercase(), entry))
        },
    );
    let mut entries = entries.into_iter().collect::<io::Result<Vec<_>>>()?;
    entries.sort_by(|first, second| first.0.cmp(&second.0));
    let entries: Vec<Value> = entries.into_iter().map(|(_, entry)| entry).collect();
    let count = entries.len();
    let manifest = json!({
        "format": FORMAT,
        "algorithm": ALGORITHM,
        "created_at": iso_timestamp(&Local::now()),
        "root_name": root.file_name().unwrap_or_default().to_string_lossy(),
        "file_count": count,
        "files": entries,
    });
    atomic_write_json(output, &manifest)?;
    Ok(count)
}

/// Lit le manifeste et renvoie ses entrées après validation.
fn load_manifest(path: &Path) -> io::Result<Vec<Value>> {
    let manifest: Value = serde_json::from_slice(&fs::read(path)?)
        .map_err(|_| invalid("Manifeste JSON invalide."))?;
    if manifest.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(invalid(
            "Format de manifeste inconnu ou non pris en charge.",
        ));
    }
    match (
        manifest.get("algorithm").and_then(Value::as_str),
        manifest.get("files"),
    ) {
        (Some(ALGORITHM), Some(Value::Array(files))) => Ok(files.clone()),
        _ => Err(invalid(
            "Manifeste incomplet ou algorithme non pris en charge.",
        )),
    }
}

fn check_file(target: &Path, relative: &str, entry: &Value) -> Option<Issue> {
    let issue = |kind, detail: String| {
        Some(Issue {
            path: relative.to_string(),
            kind,
            detail,
        })
    };
    let metadata = match fs::metadata(target) {
        Ok(metadata) if metadata.is_file() => metadata,
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return issue(Kind::Error, error.to_string())
        }
        _ => return issue(Kind::Missing, "Fichier absent".into()),
    };
    let expected = entry.get("size");
    if expected.and_then(Value::as_u64) != Some(metadata.len()) {
        let expected = expected.map_or("inconnue".to_string(), Value::to_string);
        return issue(
            Kind::Modified,
            format!("Taille attendue {expected}, obtenue {}", metadata.len()),
        );
    }
    match sha256_file(target) {
        Err(error) => issue(Kind::Error, error.to_string()),
        Ok(hash) if entry.get("sha256").and_then(Value::as_str) != Some(&hash) => {
            issue(Kind::Modified, "Empreinte SHA-256 différente".into())
        }
        Ok(_) => None,
    }
}

fn verify_manifest(manifest: &Path, root: &Path, detect_unexpected: bool) -> io::Result<Report> {
    // Tout le manifeste est validé avant de lire le moindre fichier.
    let mut expected = HashSet::new();
    let mut targets = Vec::new();
    for entry in load_manifest(manifest)? {
        let relative = entry
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|path| expected.insert(path.clone()))
            .ok_or_else(|| invalid("Le manifeste contient un chemin invalide ou dupliqué."))?;
        targets.push((safe_manifest_path(root, &relative)?, relative, entry));
    }

    let results = parallel::map(&targets, FILE_WORKERS, |(target, relative, entry)| {
        check_file(target, relative, entry)
    });
    let checked_files = results.len();
    let mut issues: Vec<Issue> = results.into_iter().flatten().collect();
    let unchanged_files = checked_files - issues.len();

    if detect_unexpected {
        for path in collect_files(&[root.to_path_buf()]) {
            if resolve(&path)? == manifest {
                continue;
            }
            let relative = relative_path(&path, root)?;
            if !expected.contains(&relative) {
                issues.push(Issue {
                    path: relative,
                    kind: Kind::Unexpected,
                    detail: "Fichier ajouté depuis le manifeste".into(),
                });
            }
        }
    }
    Ok(Report {
        checked_files,
        unchanged_files,
        issues,
    })
}

fn print_report(report: &Report) {
    say!("\n{}", "=".repeat(52));
    say!(
        "✅ Fichiers intacts : {}/{}",
        report.unchanged_files,
        report.checked_files
    );
    for (kind, label) in [
        (Kind::Missing, "Absents"),
        (Kind::Modified, "Modifiés"),
        (Kind::Unexpected, "Nouveaux"),
        (Kind::Error, "Erreurs"),
    ] {
        let issues: Vec<_> = report
            .issues
            .iter()
            .filter(|issue| issue.kind == kind)
            .collect();
        if !issues.is_empty() {
            say!("⚠️  {label} : {}", issues.len());
            for issue in issues {
                say!("    • {} — {}", issue.path, issue.detail);
            }
        }
    }
    say!("{}", "=".repeat(52));
    say!(
        "{}",
        if report.issues.is_empty() {
            "✅ Intégrité confirmée."
        } else {
            "❌ Des différences ont été détectées."
        }
    );
}

/// Chemin donné en argument, sinon demandé ; `None` si la saisie est annulée.
fn path_or_ask(
    argument: Option<String>,
    label: &str,
    prompt: &str,
    place: Place,
) -> io::Result<Option<PathBuf>> {
    let raw = match argument {
        Some(path) => Some(clean_input_path(&path)).filter(|path| !path.is_empty()),
        None => None,
    };
    let raw = match raw {
        Some(path) => Some(path),
        None => ask_path(label, prompt, place)?,
    };
    raw.map(|path| resolve(&expand_user(&path))).transpose()
}

fn create(args: CreateArgs) -> io::Result<u8> {
    let Some(root) = path_or_ask(args.root, "Dossier", "📂 Dossier à protéger", Place::Folder)?
    else {
        return Ok(0);
    };
    if !root.is_dir() {
        say!("❌ Dossier invalide.");
        return Ok(2);
    }
    let output = match args.output {
        Some(output) => resolve(&expand_user(&output))?,
        None => {
            let name = root.file_name().unwrap_or_default().to_string_lossy();
            let date = Local::now().format("%Y%m%d_%H%M%S");
            output::folder("Contrôles d'intégrité")
                .unwrap_or_else(|| root.parent().unwrap_or(&root).to_path_buf())
                .join(format!("{name}_Integrity_{date}.json"))
        }
    };
    say!("🔐 Calcul des empreintes SHA-256...");
    match create_manifest(&root, &output) {
        Ok(count) => {
            say!(
                "✅ {count} fichier(s) enregistrés dans {}",
                output.display()
            );
            let name = output.file_name().unwrap_or_default().to_string_lossy();
            let detail = format!("{count} fichiers, dans « {name} ». Gardez ce fichier.");
            stage::verdict("État du dossier enregistré", &detail);
            Ok(0)
        }
        Err(error) => {
            say!("❌ Impossible de créer le manifeste : {error}");
            Ok(2)
        }
    }
}

fn verify(args: VerifyArgs) -> io::Result<u8> {
    let Some(manifest) = path_or_ask(
        args.manifest,
        "Manifeste",
        "📄 Manifeste à vérifier",
        Place::File,
    )?
    else {
        return Ok(0);
    };
    if !manifest.is_file() {
        say!("❌ Manifeste introuvable.");
        return Ok(2);
    }
    let Some(root) = path_or_ask(
        args.root,
        "Dossier",
        "📂 Dossier à contrôler",
        Place::Folder,
    )?
    else {
        return Ok(0);
    };
    say!("🔎 Vérification des fichiers...");
    if !root.is_dir() {
        say!("❌ Dossier invalide.");
        return Ok(2);
    }
    match verify_manifest(&manifest, &root, !args.ignore_new) {
        Ok(report) => {
            stage::plan(report.checked_files, 0, report.unchanged_files);
            for issue in &report.issues {
                let note = match issue.kind {
                    Kind::Missing => "Il a disparu",
                    Kind::Modified => "Son contenu a changé",
                    Kind::Unexpected => "Il a été ajouté",
                    Kind::Error => &issue.detail,
                };
                stage::deed(Way::Failed, &issue.path, note, 0);
            }
            let title = match report.issues.len() {
                0 => "Rien n'a changé".into(),
                1 => "Une différence trouvée".into(),
                count => format!("{count} différences trouvées"),
            };
            let detail = format!(
                "{} fichiers intacts sur {}.",
                report.unchanged_files, report.checked_files
            );
            stage::verdict(&title, &detail);
            print_report(&report);
            Ok(u8::from(!report.issues.is_empty()))
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            say!("❌ {error}");
            Ok(2)
        }
        Err(error) => {
            say!("❌ Impossible de vérifier le manifeste : {error}");
            Ok(2)
        }
    }
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudIntegrity");
    let cli: Cli = match parse_args("integrity", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    match cli.command {
        Some(Action::Create(args)) => create(args),
        Some(Action::Verify(args)) => verify(args),
        None => {
            let options = [
                (
                    "1",
                    "Créer un manifeste",
                    "Empreinte de chaque fichier d'un dossier.",
                ),
                (
                    "2",
                    "Vérifier un dossier",
                    "Compare un dossier à son manifeste.",
                ),
                ("0", "Retour", ""),
            ];
            let plain =
                "1. Créer un manifeste\n2. Vérifier un manifeste\n0. Retour\nVotre choix : ";
            match Question::new("Action").choose(plain, &options)?.as_str() {
                "1" => create(CreateArgs::default()),
                "2" => verify(VerifyArgs::default()),
                _ => Ok(0),
            }
        }
    }
}

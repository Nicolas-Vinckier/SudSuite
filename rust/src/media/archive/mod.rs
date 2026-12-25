//! Sud Archive : compresse des dossiers et décompresse des archives.

mod compress;
mod extract;
mod scan;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use chrono::Local;
use clap::{Parser, ValueEnum};

use crate::core::console::{ask_yes_no, parse_args, print_banner};
use crate::core::files::{
    clean_input_path, collect_files, expand_user, reason, resolve, split_paths, unique_path,
};
use crate::core::format::{format_size, format_size_short};
use crate::core::interrupt;
use crate::core::output;
use crate::core::question::{exists, is_folder, steps, Question};
use crate::core::stage::{self, Place, Way};
use compress::{Kind, Verify};
use extract::{base_name, detect, Outcome};
use scan::{unique_roots, Exclusions, Sources};

const LINE: &str = "============================================================";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Action {
    Compress,
    Decompress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Batch {
    /// Une seule archive pour tous les dossiers
    Single,
    /// Une archive par dossier
    Separate,
}

#[derive(Parser)]
#[command(about = "Compresse des dossiers et décompresse des archives ZIP ou TAR.XZ.")]
struct Cli {
    /// Opération à effectuer [défaut : selon la source]
    #[arg(short, long, value_enum)]
    action: Option<Action>,
    /// Raccourci pour --action decompress
    #[arg(short, long, conflicts_with = "action")]
    decompress: bool,
    /// Dossiers à compresser, archive ou dossier d'archives à décompresser
    #[arg(short, long, num_args = 1.., alias = "source")]
    input: Vec<String>,
    /// 1 = ZIP rapide, 2 = ZIP BZip2, 3 = TAR.XZ
    #[arg(short, long, value_parser = ["1", "2", "3"])]
    mode: Option<String>,
    /// Fichier ou dossier de sortie
    #[arg(short, long, alias = "destination")]
    output: Option<String>,
    /// Cherche aussi les archives dans les sous-dossiers
    #[arg(short, long)]
    recursive: bool,
    /// Extrait sans créer un sous-dossier par archive
    #[arg(long, alias = "flat")]
    no_subfolder: bool,
    /// Nombre de threads [défaut : selon le processeur]
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=256))]
    threads: Option<u32>,
    /// Contrôle de l'archive créée
    #[arg(long, value_enum, default_value = "quick")]
    verify: Verify,
    /// Avec plusieurs dossiers, une ou plusieurs archives
    #[arg(long, value_enum)]
    batch_archive: Option<Batch>,
    /// N'affiche pas l'avancement
    #[arg(long)]
    quiet: bool,
    /// Dossier à exclure, par nom ou chemin relatif (répétable, virgules acceptées)
    #[arg(long, alias = "exclude-dir", value_delimiter = ',')]
    exclude_folder: Vec<String>,
    /// Fichier à exclure, par nom ou chemin relatif (répétable, virgules acceptées)
    #[arg(long, value_delimiter = ',')]
    exclude_file: Vec<String>,
    /// Extension à exclure (répétable, virgules acceptées)
    #[arg(long, alias = "exclude-ext", value_delimiter = ',')]
    exclude_extension: Vec<String>,
}

impl Cli {
    fn interactive(&self) -> bool {
        self.input.is_empty()
    }

    fn workers(&self) -> usize {
        self.threads.map_or_else(
            || {
                thread::available_parallelism()
                    .map_or(1, |count| count.get())
                    .min(16)
            },
            |threads| threads as usize,
        )
    }

    fn paths(&self, question: Question, prompt: &str) -> io::Result<Vec<PathBuf>> {
        let paths = if self.interactive() {
            split_paths(&question.text(prompt)?)
        } else {
            self.input
                .iter()
                .map(|path| clean_input_path(path))
                .collect()
        };
        paths
            .iter()
            .map(|path| resolve(&expand_user(path)))
            .collect()
    }

    /// `task` nomme le sous-dossier si la fenêtre réunit les résultats.
    fn ask_output(&self, task: &str, default: &str, prompt: &str) -> io::Result<Option<PathBuf>> {
        let shared = output::folder(task);
        let shown = shared.as_ref().map(|folder| folder.display().to_string());
        let default = shown.as_deref().unwrap_or(default);
        let answer = match &self.output {
            Some(output) => output.clone(),
            None if self.interactive() => Question::new("Enregistrer dans")
                .hint("Glissez un dossier, ou laissez vide.")
                .place(Place::Folder)
                .default(default)
                .text(prompt)?,
            None => String::new(),
        };
        let path = clean_input_path(&answer);
        if path.is_empty() {
            return Ok(shared);
        }
        resolve(&expand_user(&path)).map(Some)
    }
}

fn title(text: &str) {
    say!("\n{LINE}\n{text}\n{LINE}");
}

fn usage_error(message: impl std::fmt::Display) -> io::Result<u8> {
    say!("[Erreur] {message}");
    Ok(2)
}

/// Fichier de sortie : `output` peut être un dossier ou un nom de fichier.
fn output_path(output: Option<&Path>, folder: &Path, label: &str, kind: Kind) -> PathBuf {
    let date = Local::now().format("%Y%m%d_%H%M%S");
    let name = format!("{label}_Archive_{date}.{}", kind.extension());
    let Some(output) = output else {
        return unique_path(&folder.join(name));
    };
    if output.is_dir() || output.extension().is_none() {
        return unique_path(&output.join(name));
    }
    let file_name = output
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let lower = file_name.to_lowercase();
    if lower.ends_with(&format!(".{}", kind.extension())) {
        output.to_path_buf()
    } else if kind == Kind::TarXz && lower.ends_with(".tar") {
        output.with_file_name(format!("{file_name}.xz"))
    } else {
        output.with_extension(kind.extension())
    }
}

/// Crée une archive ; renvoie `false` en cas d'échec.
fn compress_one(
    args: &Cli,
    folders: &[PathBuf],
    kind: Kind,
    output: Option<&Path>,
) -> io::Result<bool> {
    let exclusions = Exclusions::new(
        &args.exclude_folder,
        &args.exclude_file,
        &args.exclude_extension,
    );
    let name = |folder: &Path| {
        let name = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if name.is_empty() {
            "Dossier".to_string()
        } else {
            name
        }
    };
    let (label, roots) = match folders {
        [folder] => (name(folder), vec![String::new()]),
        _ => {
            let names: Vec<String> = folders.iter().map(|folder| name(folder)).collect();
            ("Dossiers".to_string(), unique_roots(&names))
        }
    };
    let parent = folders[0].parent().unwrap_or(&folders[0]);
    let output = output_path(output, parent, &label, kind);
    let mut sources = Sources::default();
    for (folder, root) in folders.iter().zip(&roots) {
        sources.add(folder, root, &exclusions);
    }
    // Une ancienne archive placée dans la source ne s'inclut pas elle-même.
    sources.remove(&output);
    say!(
        "\n[Analyse] {label} : {} ({} fichiers)",
        format_size(sources.size),
        sources.entries.len()
    );
    if !sources.skipped.is_empty() {
        say!(
            "[Attention] {} élément(s) illisible(s), absents de l'archive :",
            sources.skipped.len()
        );
        for (path, error) in sources.skipped.iter().take(5) {
            say!("  - {} : {error}", path.display());
        }
    }
    if sources.entries.is_empty() {
        say!("[Erreur] Aucun fichier à archiver.");
        stage::deed(Way::Failed, &label, "Aucun fichier à compresser", 0);
        return Ok(false);
    }

    let workers = args.workers();
    title(&format!("COMPRESSION {}", kind.label()));
    say!("[Sortie] {}", output.display());
    say!("[Threads] {workers}");
    let started = Instant::now();
    let size = match compress::create(&sources, kind, &output, workers, args.verify, !args.quiet) {
        Ok(size) => size,
        Err(_) if interrupt::requested() => return Ok(false),
        Err(error) => {
            say!("\n[Erreur] {error}");
            stage::deed(Way::Failed, &label, &reason(&error), 0);
            return Ok(false);
        }
    };
    let seconds = started.elapsed().as_secs_f64();
    let sizes = [sources.size, size].map(format_size_short);
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let note = format!("{} → {}", sizes[0], sizes[1]);
    stage::deed(Way::Done, &name, &note, 0);
    title("COMPRESSION TERMINÉE");
    say!("Temps total         : {seconds:.2} s");
    say!(
        "Débit source        : {}/s",
        format_size((sources.size as f64 / seconds.max(0.001)) as u64)
    );
    say!("Taille source       : {}", format_size(sources.size));
    say!("Taille finale       : {}", format_size(size));
    let change = 100.0 * (sources.size as f64 - size as f64) / sources.size.max(1) as f64;
    let label = if change >= 0.0 {
        "Gain d'espace"
    } else {
        "Augmentation"
    };
    say!("{label:<20}: {:.2} %", change.abs());
    say!("Fichiers            : {}", sources.entries.len());
    say!("Emplacement         : {}\n{LINE}", output.display());
    Ok(true)
}

fn compress(args: &Cli) -> io::Result<u8> {
    let answers = steps(|| {
        let folders = args.paths(
            Question::new("Dossiers")
                .hint("Glissez ici un ou plusieurs dossiers à compresser.")
                .place(Place::Folders)
                .check(&|answer| {
                    let paths = split_paths(answer);
                    if paths.is_empty() {
                        return is_folder("");
                    }
                    paths.iter().try_for_each(|path| is_folder(path))
                }),
            "📂 Dossier à compresser (glissez-déposez ou nom) : ",
        )?;
        if folders.is_empty() {
            return usage_error("Aucun dossier indiqué.").map(Err);
        }
        if let Some(folder) = folders.iter().find(|folder| !folder.is_dir()) {
            return usage_error(format!(
                "'{}' n'est pas un dossier valide.",
                folder.display()
            ))
            .map(Err);
        }
        let mode = match &args.mode {
            Some(mode) => mode.clone(),
            None => {
                plain!("\n1. CLASSIQUE - ZIP Deflate, priorité à la vitesse");
                plain!("2. MEDIUM    - ZIP BZip2, meilleur gain d'espace");
                plain!("3. ULTRA     - TAR.XZ, gain d'espace maximal");
                Question::new("Niveau").choose(
                    "\nVotre choix (1, 2 ou 3) : ",
                    &[
                        ("1", "Rapide", "ZIP, lisible partout."),
                        ("2", "Compact", "ZIP BZip2, plus petit et plus lent."),
                        ("3", "Maximal", "TAR.XZ, le plus petit et le plus lent."),
                    ],
                )?
            }
        };
        let Some(kind) = Kind::from_mode(&mode) else {
            return usage_error("Choix invalide.").map(Err);
        };
        let batch = match args.batch_archive {
            Some(batch) => batch,
            None if folders.len() < 2 => Batch::Single,
            None => {
                plain!("\nPlusieurs dossiers détectés :");
                plain!("1. Une seule archive contenant tous les dossiers");
                plain!("2. Une archive par dossier");
                let options = [
                    ("1", "Une seule archive", "Contient tous les dossiers."),
                    ("2", "Une par dossier", ""),
                ];
                match &*Question::new("Plusieurs dossiers")
                    .choose("\nVotre choix (1 ou 2) : ", &options)?
                {
                    "1" => Batch::Single,
                    "2" => Batch::Separate,
                    _ => return usage_error("Choix invalide.").map(Err),
                }
            }
        };
        let output = args.ask_output(
            "Archives",
            "à côté du dossier",
            "Chemin de sortie (Entrée = à côté du dossier source) : ",
        )?;
        Ok(Ok((folders, kind, batch, output)))
    })?;
    let (folders, kind, batch, output) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    let groups: Vec<&[PathBuf]> = match batch {
        Batch::Single => vec![&folders],
        Batch::Separate => folders.chunks(1).collect(),
    };
    if groups.len() > 1 {
        if let Some(output) = &output {
            if output.is_file() {
                return usage_error("Pour plusieurs archives, choisissez un dossier de sortie.");
            }
            fs::create_dir_all(output)?;
        }
    }
    let _guard = interrupt::guard();
    let mut failed = false;
    for group in groups {
        failed |= !compress_one(args, group, kind, output.as_deref())?;
        if interrupt::requested() {
            say!("\n[Interruption] Opération annulée. Archive partielle supprimée.");
            return Ok(130);
        }
    }
    Ok(u8::from(failed))
}

fn find_archives(folder: &Path, recursive: bool) -> io::Result<Vec<PathBuf>> {
    let mut archives: Vec<PathBuf> = if recursive {
        collect_files(&[folder.to_path_buf()])
    } else {
        fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<_>>()?
    };
    archives.retain(|path| detect(path).is_some() && path.is_file());
    archives.sort();
    Ok(archives)
}

fn decompress(args: &Cli) -> io::Result<u8> {
    let paths = args.paths(
        Question::new("Archive")
            .hint("Glissez ici une archive, ou un dossier qui en contient.")
            .place(Place::Any)
            .check(&exists),
        "📦 Archive ou dossier d'archives à décompresser : ",
    )?;
    let [input] = &paths[..] else {
        return usage_error("Indiquez une seule archive ou un seul dossier d'archives.");
    };
    if !input.exists() {
        return usage_error(format!("'{}' n'existe pas.", input.display()));
    }
    let batch = input.is_dir();
    let archives = if batch {
        let mut archives = find_archives(input, args.recursive)?;
        if archives.is_empty()
            && !args.recursive
            && args.interactive()
            && ask_yes_no(
                "Chercher plus loin",
                "Aucune archive au 1er niveau. Chercher dans les sous-dossiers ?",
                false,
            )?
        {
            archives = find_archives(input, true)?;
        }
        if archives.is_empty() {
            say!(
                "[Info] Aucune archive (.zip, .tar.xz, .txz) dans '{}'.",
                input.display()
            );
            return Ok(0);
        }
        say!("[Analyse] {} archive(s) détectée(s).", archives.len());
        archives
    } else if detect(input).is_some() {
        vec![input.clone()]
    } else {
        return usage_error(
            "Format non pris en charge. Utilisez une archive .zip, .tar.xz ou .txz.",
        );
    };
    let output = args.ask_output(
        "Archives extraites",
        "à côté de l'archive",
        "Dossier de destination (Entrée = à côté des archives) : ",
    )?;
    let subfolder = !args.no_subfolder
        && (!batch
            || !args.interactive()
            || ask_yes_no(
                "Un dossier par archive",
                "Créer un sous-dossier pour chaque archive ?",
                true,
            )?);
    let parent = if batch {
        input
    } else {
        input.parent().unwrap_or(input)
    };
    let root = output.as_deref().unwrap_or(parent);
    fs::create_dir_all(root)?;

    let _guard = interrupt::guard();
    let started = Instant::now();
    title("DÉCOMPRESSION");
    let mut total = Outcome::default();
    let mut failures = 0;
    for archive in &archives {
        let target = if subfolder {
            root.join(base_name(archive))
        } else {
            root.to_path_buf()
        };
        say!("[Archive] {}", archive.display());
        let name = archive.file_name().unwrap_or_default().to_string_lossy();
        match extract::extract(archive, root, &target, args.workers(), !args.quiet) {
            Ok(outcome) if outcome.already_extracted => {
                say!("  -> Déjà extraite à l'identique dans {}", target.display());
                stage::deed(Way::Skipped, &name, "Déjà décompressée ici", 0);
            }
            Ok(outcome) => {
                say!("  -> Extraite dans {}", target.display());
                total.add(&outcome);
                let folder = target.file_name().unwrap_or_default().to_string_lossy();
                let note = format!(
                    "{} fichiers, {}, dans {folder}",
                    outcome.created + outcome.identical,
                    format_size_short(outcome.size)
                );
                stage::deed(Way::Done, &name, &note, 0);
            }
            Err(_) if interrupt::requested() => {
                say!("\n[Interruption] Opération annulée. Extraction partielle supprimée.");
                return Ok(130);
            }
            Err(error) => {
                failures += 1;
                say!("  -> [Erreur] {error}");
                stage::deed(Way::Failed, &name, &reason(&error), 0);
            }
        }
    }
    title("BILAN DE LA DÉCOMPRESSION");
    say!(
        "Archives traitées   : {}/{}",
        archives.len() - failures,
        archives.len()
    );
    say!("Nouveaux fichiers   : {}", total.created);
    if total.identical > 0 {
        say!("Fichiers identiques : {} (non dupliqués)", total.identical);
    }
    if total.renamed > 0 {
        say!("Fichiers renommés   : {} (conflits évités)", total.renamed);
    }
    say!("Taille extraite     : {}", format_size(total.size));
    say!(
        "Temps total         : {:.2} s",
        started.elapsed().as_secs_f64()
    );
    say!("Emplacement         : {}\n{LINE}", root.display());
    Ok(u8::from(failures > 0))
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudArchive");
    let args = match parse_args::<Cli>("archive", arguments) {
        Ok(args) => args,
        Err(code) => return Ok(code),
    };
    let action = if args.decompress {
        Some(Action::Decompress)
    } else {
        args.action
    };
    let action = match (action, &args.input[..]) {
        (Some(action), _) => action,
        (None, []) => {
            plain!("1. Compresser un dossier");
            plain!("2. Décompresser une archive ou un dossier d'archives");
            let options = [
                ("1", "Compresser", "Un dossier ou plusieurs."),
                (
                    "2",
                    "Décompresser",
                    "Une archive, ou un dossier d'archives.",
                ),
            ];
            match &*Question::new("Action").choose("\nVotre choix (1 ou 2) : ", &options)? {
                "1" => Action::Compress,
                "2" => Action::Decompress,
                _ => return usage_error("Choix invalide."),
            }
        }
        (None, [input]) if expand_user(&clean_input_path(input)).is_file() => Action::Decompress,
        (None, _) => Action::Compress,
    };
    match action {
        Action::Compress => compress(&args),
        Action::Decompress => decompress(&args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemin_de_sortie() {
        let folder = std::env::temp_dir();
        let path = |output: &str, kind| output_path(Some(&folder.join(output)), &folder, "x", kind);
        assert_eq!(path("a.zip", Kind::ZipFast), folder.join("a.zip"));
        assert_eq!(path("a.TAR", Kind::TarXz), folder.join("a.TAR.xz"));
        assert_eq!(path("a.rar", Kind::TarXz), folder.join("a.tar.xz"));
        for output in [None, Some(&*folder)] {
            let path = output_path(output, &folder, "Projet", Kind::TarXz);
            assert_eq!(path.parent(), Some(&*folder));
            assert_eq!(base_name(&path), "Projet");
        }
        assert_eq!(
            path("dossier", Kind::ZipSmall).parent(),
            Some(&*folder.join("dossier"))
        );
    }
}

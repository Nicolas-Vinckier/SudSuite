//! Sud Weight : analyse le poids d'un dossier.

mod cli;
mod report;
mod scan;

use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::core::console::{ask, ask_yes_no, print_banner};
use crate::core::files::{clean_input_path, expand_user, resolve};
use cli::Args;

// Même liste que EXCLUDE_PATTERNS dans SudMedia/folder_weight.py.
const EXCLUDED: [&str; 10] = [
    ".DS_Store",
    ".git",
    ".idea",
    ".next",
    ".venv",
    ".vscode",
    "Thumbs.db",
    "__pycache__",
    "node_modules",
    "venv",
];
const MAX_THREADS: usize = 8;

fn ask_optional_number(prompt: &str) -> io::Result<Option<usize>> {
    loop {
        let answer = ask(prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
        match answer.parse() {
            Ok(number) => return Ok(Some(number)),
            Err(_) => println!("[Erreur] Veuillez entrer un nombre entier supérieur ou égal à 0."),
        }
    }
}

fn resolve_folder(args: &Args) -> io::Result<Result<PathBuf, String>> {
    let input = match &args.folder {
        Some(folder) => folder.clone(),
        None if args.no_interactive => String::new(),
        None => clean_input_path(&ask("📂 Dossier à analyser (chemin absolu ou relatif) : ")?),
    };
    if input.is_empty() {
        return Ok(Err("Aucun dossier indiqué.".into()));
    }

    let path = resolve(&expand_user(&input))?;
    Ok(match path.metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(path),
        Ok(_) => Err(format!(
            "Ce chemin n'est pas un dossier : {}",
            path.display()
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(format!("Le chemin n'existe pas : {}", path.display()))
        }
        Err(error) => Err(format!("{} : {error}", path.display())),
    })
}

/// Lance l'analyse en affichant un compteur si la sortie est un terminal.
fn scan_with_progress(root: &Path, excluded: &[&str], top: usize) -> scan::Report {
    let threads = thread::available_parallelism()
        .map_or(1, |count| count.get())
        .min(MAX_THREADS);
    let files_seen = AtomicU64::new(0);
    let (done, finished) = mpsc::channel::<()>();

    thread::scope(|scope| {
        if io::stdout().is_terminal() {
            let files_seen = &files_seen;
            scope.spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    finished.recv_timeout(Duration::from_millis(120))
                {
                    print!(
                        "\r⏳ {} fichier(s) analysé(s)",
                        files_seen.load(Ordering::Relaxed)
                    );
                    let _ = io::stdout().flush();
                }
                print!("\r{}\r", " ".repeat(50));
            });
        }
        let report = scan::scan(root, excluded, top, threads, &files_seen);
        drop(done);
        report
    })
}

fn analyze(args: Args) -> io::Result<u8> {
    print_banner("SudWeight");
    let folder = match resolve_folder(&args)? {
        Ok(folder) => folder,
        Err(message) => {
            println!("[Erreur] {message}");
            return Ok(1);
        }
    };

    let interactive = !args.no_interactive;
    let max_depth = if interactive && args.depth.is_none() && !args.no_depth_limit {
        ask_optional_number(
            "Nombre max de descente (Entrée = aucune limite, 1 = dossiers directs seulement) : ",
        )?
    } else {
        args.depth
    };
    let top = if interactive && args.top.is_none() {
        ask_optional_number(
            "Afficher le top X des fichiers les plus lourds (Entrée ou 0 = ne pas afficher) : ",
        )?
    } else {
        args.top
    }
    .unwrap_or(0);
    let exclude = match args.exclude {
        Some(exclude) => exclude,
        None if interactive => ask_yes_no(
            &format!(
                "Ignorer les dossiers/fichiers techniques ({}...)",
                EXCLUDED[..4].join(", ")
            ),
            false,
        )?,
        None => false,
    };
    let excluded: &[&str] = if exclude { &EXCLUDED } else { &[] };

    let mut out = BufWriter::new(io::stdout());
    report::title(&mut out, "🔎 ANALYSE EN COURS")?;
    writeln!(out, "[Dossier] {}", folder.display())?;
    match max_depth {
        Some(depth) => writeln!(out, "[Descente] {depth}")?,
        None => writeln!(out, "[Descente] Aucune limite")?,
    }
    match top {
        0 => writeln!(out, "[Top fichiers] Désactivé")?,
        limit => writeln!(out, "[Top fichiers] Top {limit}")?,
    }
    match excluded {
        [] => writeln!(out, "[Exclusions] Aucune")?,
        names => writeln!(out, "[Exclusions] {}", names.join(", "))?,
    }
    out.flush()?;

    let started = Instant::now();
    let result = scan_with_progress(&folder, excluded, top);
    let elapsed = started.elapsed().as_secs_f64();
    report::write_report(&mut out, &result, max_depth, top, elapsed)?;
    Ok(0)
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    let args = match cli::parse(arguments.iter().cloned()) {
        Ok(args) if args.help => {
            println!("{}", cli::HELP);
            return Ok(0);
        }
        Ok(args) => args,
        Err(message) => {
            eprintln!("[Erreur] {message}\nAide : sudsuite media weight --help");
            return Ok(2);
        }
    };

    // La pile du thread principal est trop petite pour les dossiers très profonds.
    thread::Builder::new()
        .stack_size(scan::STACK_SIZE)
        .spawn(move || analyze(args))?
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("arrêt inattendu")))
}

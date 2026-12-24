//! Sud Weight : analyse le poids d'un dossier.

mod cli;
mod report;
mod scan;

use std::env;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cli::Args;

const BANNER: &str = r"
 ____            ___        __   _       _     _
/ ___| _   _  __| \ \      / /__(_) __ _| |__ | |_
\___ \| | | |/ _` |\ \ /\ / / _ \ |/ _` | '_ \| __|
 ___) | |_| | (_| | \ V  V /  __/ | (_| | | | | |_
|____/ \__,_|\__,_|  \_/\_/ \___|_|\__, |_| |_|\__|
                                   |___/
";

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

fn ask(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(answer.trim().to_string())
}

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

fn ask_yes_no(prompt: &str) -> io::Result<bool> {
    loop {
        match ask(prompt)?.to_lowercase().as_str() {
            "" | "n" | "non" | "no" => return Ok(false),
            "o" | "oui" | "y" | "yes" => return Ok(true),
            _ => println!("[Erreur] Répondez par oui ou non."),
        }
    }
}

fn resolve_folder(args: &Args) -> io::Result<Result<PathBuf, String>> {
    let input = match &args.folder {
        Some(folder) => folder.clone(),
        None if args.no_interactive => String::new(),
        None => cli::clean_path(&ask("📂 Dossier à analyser (chemin absolu ou relatif) : ")?),
    };
    if input.is_empty() {
        return Ok(Err("Aucun dossier indiqué.".into()));
    }

    let mut path = PathBuf::from(&input);
    if let Ok(rest) = path.strip_prefix("~") {
        let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
        if let Some(home) = home {
            path = PathBuf::from(home).join(rest);
        }
    }
    let path = std::path::absolute(path)?;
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

fn run(args: Args) -> io::Result<ExitCode> {
    println!("{BANNER}");
    let folder = match resolve_folder(&args)? {
        Ok(folder) => folder,
        Err(message) => {
            println!("[Erreur] {message}");
            return Ok(ExitCode::FAILURE);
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
        None if interactive => ask_yes_no(&format!(
            "Ignorer les dossiers/fichiers techniques ({}...) (o/N) : ",
            EXCLUDED[..4].join(", ")
        ))?,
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
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let arguments = env::args_os()
        .skip(1)
        .map(|value| value.to_string_lossy().into_owned());
    let args = match cli::parse(arguments) {
        Ok(args) if args.help => {
            println!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        Ok(args) => args,
        Err(message) => {
            eprintln!("[Erreur] {message}\nAide : sud_weight --help");
            return ExitCode::from(2);
        }
    };

    // La pile du thread principal est trop petite pour les dossiers très profonds.
    let worker = thread::Builder::new()
        .stack_size(scan::STACK_SIZE)
        .spawn(move || run(args));
    let result = match worker {
        Ok(handle) => handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("arrêt inattendu"))),
        Err(error) => Err(error),
    };
    match result {
        Ok(code) => code,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            println!("\n⏹️  Interrompu.");
            ExitCode::from(130)
        }
        // La sortie a été fermée par le programme suivant (ex. « | more »).
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[Erreur] {error}");
            ExitCode::FAILURE
        }
    }
}

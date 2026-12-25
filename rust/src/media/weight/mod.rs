//! Sud Weight : analyse le poids d'un dossier.

mod cli;
mod report;
mod scan;

use crate::core::progress::StatusLine;
use crate::core::screen::live;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::core::console::{ask_yes_no, print_banner};
use crate::core::files::{clean_input_path, expand_user, resolve};
use crate::core::format::format_size_short;
use crate::core::question::{between, is_folder, steps, Question};
use crate::core::screen::interactive as interactive_terminal;
use crate::core::stage::{self, Place, Share};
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

fn ask_optional_number(
    label: &str,
    hint: &str,
    default: &str,
    prompt: &str,
) -> io::Result<Option<usize>> {
    loop {
        let answer = Question::new(label)
            .hint(hint)
            .default(default)
            .check(&between(0, u32::MAX))
            .text(prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
        match answer.parse() {
            Ok(number) => return Ok(Some(number)),
            Err(_) => say!("[Erreur] Veuillez entrer un nombre entier supérieur ou égal à 0."),
        }
    }
}

fn resolve_folder(args: &Args) -> io::Result<Result<PathBuf, String>> {
    let input = match &args.folder {
        Some(folder) => folder.clone(),
        None if args.no_interactive => String::new(),
        None => clean_input_path(
            &Question::new("Dossier")
                .hint("Glissez ici le dossier à analyser.")
                .place(Place::Folder)
                .check(&is_folder)
                .text("📂 Dossier à analyser (chemin absolu ou relatif) : ")?,
        ),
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
        if live() {
            let files_seen = &files_seen;
            scope.spawn(move || {
                let mut line = StatusLine::default();
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    finished.recv_timeout(Duration::from_millis(120))
                {
                    let count = files_seen.load(Ordering::Relaxed);
                    line.render(&format!("⏳ {count} fichier(s) analysé(s)"));
                }
                line.clear();
            });
        }
        let report = scan::scan(root, excluded, top, threads, &files_seen);
        drop(done);
        report
    })
}

/// Donne le résultat à la fenêtre, qui le dessine.
fn show(report: &scan::Report, max_depth: Option<usize>) {
    fn add(shares: &mut Vec<Share>, node: &scan::FolderNode, depth: usize, limit: usize) {
        shares.push(share(&node.path, node.size, depth, Some(node.file_count)));
        if depth < limit {
            for child in &node.children {
                add(shares, child, depth + 1, limit);
            }
        }
    }
    fn share(path: &Path, size: u64, depth: usize, files: Option<u64>) -> Share {
        let name = path.file_name().map(|name| name.to_string_lossy().into());
        Share {
            depth,
            name: name.unwrap_or_else(|| path.display().to_string()),
            path: path.into(),
            size,
            files,
        }
    }
    if !stage::windowed() {
        return;
    }
    let mut folders = Vec::new();
    add(
        &mut folders,
        &report.root,
        0,
        max_depth.unwrap_or(usize::MAX),
    );
    let files = report.top_files.iter();
    let files = files.map(|file| share(&file.path, file.size, 0, None));
    stage::shares([folders, files.collect()]);
    let root = &report.root;
    let title = format!("{} en tout", format_size_short(root.size));
    let mut detail = format!(
        "{} fichiers dans {} dossiers.",
        root.file_count, root.dir_count
    );
    if !report.errors.is_empty() {
        detail += &format!(" Éléments illisibles : {}.", report.errors.len());
    }
    stage::verdict(&title, &detail);
}

fn analyze(args: Args) -> io::Result<u8> {
    print_banner("SudWeight");
    let answers = steps(|| {
        let folder = match resolve_folder(&args)? {
            Ok(folder) => folder,
            Err(message) => {
                say!("[Erreur] {message}");
                return Ok(Err(1));
            }
        };

        let interactive = !args.no_interactive;
        let max_depth = if interactive && args.depth.is_none() && !args.no_depth_limit {
            ask_optional_number(
            "Niveaux affichés",
            "1 : dossiers directs seulement. Vide : toute l'arborescence.",
            "aucune limite",
            "Nombre max de descente (Entrée = aucune limite, 1 = dossiers directs seulement) : ",
        )?
        } else {
            args.depth
        };
        let top = if interactive && args.top.is_none() {
            ask_optional_number(
                "Plus gros fichiers",
                "Combien en montrer ? Vide ou 0 : aucun.",
                "aucun",
                "Afficher le top X des fichiers les plus lourds (Entrée ou 0 = ne pas afficher) : ",
            )?
        } else {
            args.top
        }
        .unwrap_or(0);
        let exclude = match args.exclude {
            Some(exclude) => exclude,
            None if interactive => ask_yes_no(
                "Ignorer .git, venv...",
                &format!(
                    "Ignorer les dossiers/fichiers techniques ({}...)",
                    EXCLUDED[..4].join(", ")
                ),
                false,
            )?,
            None => false,
        };
        Ok(Ok((folder, max_depth, top, exclude)))
    })?;
    let (folder, max_depth, top, exclude) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    let excluded: &[&str] = if exclude { &EXCLUDED } else { &[] };

    if interactive_terminal() {
        let started = Instant::now();
        let result = scan_with_progress(&folder, excluded, top);
        let elapsed = started.elapsed().as_secs_f64();
        let mut text = Vec::new();
        report::write_report(&mut text, &result, max_depth, top, elapsed)?;
        say!("{}", String::from_utf8_lossy(&text).trim_end());
        show(&result, max_depth);
        return Ok(0);
    }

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
            eprintln!("[Erreur] {message}\nAide : weight --help");
            return Ok(2);
        }
    };

    // La pile du thread principal est trop petite pour les dossiers très profonds.
    thread::Builder::new()
        .stack_size(scan::STACK_SIZE)
        .spawn(move || analyze(args))?
        .join()
        .unwrap_or_else(|_| {
            // L'arrêt demandé depuis la fenêtre n'est pas une panne.
            if stage::is_stopping() {
                stage::leave();
            }
            Err(io::Error::other("arrêt inattendu"))
        })
}

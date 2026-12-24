//! Menu et lancement communs aux points d'entrée de SudSuite.

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::console::{ask, run_cli};
use super::files::expand_user;

pub type Run = fn(&[String]) -> io::Result<u8>;

#[derive(Clone, Copy)]
pub enum Tool {
    Rust(Run),
    Python(&'static str),
    Menu(&'static [Entry]),
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub tool: Tool,
}

fn find_entry<'a>(entries: &'a [Entry], token: &str) -> Option<&'a Entry> {
    let token = token.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .find(|(index, entry)| token == entry.key || token == (index + 1).to_string())
        .map(|(_, entry)| entry)
}

fn print_catalog(title: &str, entries: &[Entry]) {
    println!("\n=== {title} ===");
    for (index, entry) in entries.iter().enumerate() {
        let origin = if matches!(entry.tool, Tool::Python(_)) {
            " [Python]"
        } else {
            ""
        };
        println!(
            "  {:>2}. {:<12} {} - {}{origin}",
            index + 1,
            entry.key,
            entry.title,
            entry.description
        );
    }
}

fn find_python_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|folder| folder.join("sudsuite.py").is_file())
        .map(PathBuf::from)
}

/// Dossier contenant `sudsuite.py`, cherché depuis le programme puis le dossier courant.
fn python_root() -> Option<PathBuf> {
    [env::current_exe().ok(), env::current_dir().ok()]
        .into_iter()
        .flatten()
        .find_map(|start| find_python_root(&start))
}

/// Dossier où un package Python garde ses réglages et son état.
///
/// Il est partagé avec la version Python. Il ne dépend jamais du dossier
/// courant : l'historique d'une synchronisation doit rester retrouvable.
/// Hors du dépôt, `~/.sudsuite` est utilisé.
pub fn data_folder(package: &str) -> PathBuf {
    if let Some(folder) = env::var_os("SUDSUITE_DATA_DIR") {
        return PathBuf::from(folder).join(package);
    }
    let program = env::current_exe().ok();
    let root = program.as_deref().and_then(find_python_root);
    root.unwrap_or_else(|| expand_user("~/.sudsuite"))
        .join(package)
}

fn run_python(module: &str, arguments: &[String]) -> io::Result<u8> {
    let Some(root) = python_root() else {
        println!("❌ Cet outil n'est pas encore porté en Rust et sudsuite.py est introuvable.");
        return Ok(1);
    };
    // Le dossier courant est conservé : les chemins relatifs restent valables.
    let mut search_path = vec![root];
    if let Some(existing) = env::var_os("PYTHONPATH") {
        search_path.extend(env::split_paths(&existing));
    }
    let search_path = env::join_paths(search_path).map_err(io::Error::other)?;
    let program = if cfg!(windows) { "python" } else { "python3" };
    match Command::new(program)
        .args(["-m", module])
        .args(arguments)
        .env("PYTHONPATH", search_path)
        .status()
    {
        Ok(status) => Ok(status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            println!("❌ Cet outil n'est pas encore porté en Rust et Python est introuvable.");
            Ok(1)
        }
        Err(error) => Err(error),
    }
}

fn run_entry(entry: &Entry, arguments: &[String]) -> io::Result<u8> {
    match entry.tool {
        Tool::Rust(run) => Ok(run_cli(|| run(arguments))),
        Tool::Python(module) => run_python(module, arguments),
        Tool::Menu(entries) => launch(entry.title, entries, arguments),
    }
}

/// Sans argument : menu interactif. Avec `<outil> [args...]` : lancement direct.
pub fn launch(title: &str, entries: &[Entry], arguments: &[String]) -> io::Result<u8> {
    if let Some((first, rest)) = arguments.split_first() {
        if matches!(first.as_str(), "-l" | "--list" | "-h" | "--help") {
            println!("Usage : sudsuite [package] [outil [arguments...]]   |   --list");
            print_catalog(title, entries);
            return Ok(0);
        }
        let Some(entry) = find_entry(entries, first) else {
            println!("❌ Outil inconnu : {first}");
            print_catalog(title, entries);
            return Ok(2);
        };
        return run_entry(entry, rest);
    }

    loop {
        print_catalog(title, entries);
        println!("   0. Quitter");
        let choice = match ask("\n👉 Votre choix : ") {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => String::new(),
            other => other?,
        };
        if matches!(
            choice.to_lowercase().as_str(),
            "" | "0" | "q" | "quit" | "exit"
        ) {
            println!("👋 À bientôt !");
            return Ok(0);
        }
        let Some(entry) = find_entry(entries, &choice) else {
            println!("❌ Choix invalide.");
            continue;
        };
        run_entry(entry, &[])?;
        if !matches!(entry.tool, Tool::Menu(_)) {
            let _ = ask("\n↩️  Entrée pour revenir au menu... ");
        }
    }
}

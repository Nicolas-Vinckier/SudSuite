//! Menu et lancement communs aux points d'entrée de SudSuite.

use std::env;
use std::io;
use std::path::{Path, PathBuf};

use super::browser::{announce, browse};
use super::console::{ask, run_cli};
use super::files::expand_user;
use super::screen::interactive;

pub type Run = fn(&[String]) -> io::Result<u8>;

#[derive(Clone, Copy)]
pub enum Tool {
    Run(Run),
    Menu(&'static [Entry]),
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Nom de la tâche, forme courte, détail et rubrique, pour le menu du terminal.
    pub label: &'static str,
    pub short: &'static str,
    pub detail: &'static str,
    pub group: &'static str,
    pub tool: Tool,
}

fn find_entry(entries: &'static [Entry], token: &str) -> Option<&'static Entry> {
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
        println!(
            "  {:>2}. {:<12} {} - {}",
            index + 1,
            entry.key,
            entry.title,
            entry.description
        );
    }
}

/// Dossier du dépôt, reconnu à `sudsuite.py`.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|folder| folder.join("sudsuite.py").is_file())
        .map(PathBuf::from)
}

/// Dossier de `SudGit` où la synchronisation de dossiers garde son état et,
/// dans `trash`, les fichiers de l'utilisateur mis de côté.
pub const STATE_FOLDER: &str = ".sud_folder_sync_state";

/// Dossier où un package garde ses réglages et son état.
///
/// Il est partagé avec la version Python. Il ne dépend jamais du dossier
/// courant : l'historique d'une synchronisation doit rester retrouvable.
/// Hors du dépôt, `~/.sudsuite` est utilisé.
pub fn data_folder(package: &str) -> PathBuf {
    if let Some(folder) = env::var_os("SUDSUITE_DATA_DIR") {
        return PathBuf::from(folder).join(package);
    }
    let program = env::current_exe().ok();
    let root = program.as_deref().and_then(find_root);
    root.unwrap_or_else(|| expand_user("~/.sudsuite"))
        .join(package)
}

fn run_entry(entry: &'static Entry, program: &'static str, arguments: &[String]) -> io::Result<u8> {
    match entry.tool {
        Tool::Run(run) => {
            announce(entry);
            Ok(run_cli(|| run(arguments)))
        }
        Tool::Menu(entries) => launch(entry.title, entries, program, arguments),
    }
}

/// Sans argument : menu interactif. Avec `<outil> [args...]` : lancement direct.
pub fn launch(
    title: &str,
    entries: &'static [Entry],
    program: &'static str,
    arguments: &[String],
) -> io::Result<u8> {
    if let Some((first, rest)) = arguments.split_first() {
        if matches!(first.as_str(), "-l" | "--list" | "-h" | "--help") {
            let categories = entries
                .iter()
                .any(|entry| matches!(entry.tool, Tool::Menu(_)));
            let category = if categories { "[catégorie] " } else { "" };
            println!("Usage : {category}[outil [arguments...]]   |   --list");
            print_catalog(title, entries);
            println!("\nLe programme : install, uninstall, update, --version");
            return Ok(0);
        }
        let Some(entry) = find_entry(entries, first) else {
            println!("❌ Outil inconnu : {first}");
            print_catalog(title, entries);
            return Ok(2);
        };
        return run_entry(entry, program, rest);
    }
    if interactive() {
        return browse(title, entries, program);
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
        run_entry(entry, program, &[])?;
        if !matches!(entry.tool, Tool::Menu(_)) {
            let _ = ask("\n↩️  Entrée pour revenir au menu... ");
        }
    }
}

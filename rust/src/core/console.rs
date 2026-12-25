//! Saisies, bandeaux et gestion de fin commune aux outils.

use std::io::{self, Write};

use clap::Parser;

use super::question::{exists, is_cancel, Question};
use super::screen::interactive;
use super::stage::{self, Place};
use super::style::print_header;

/// Pose une question ; la fin de saisie est une erreur `UnexpectedEof`.
pub fn ask(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(answer.trim().to_string())
}

/// Demande un chemin existant ; `0`, Échap ou une saisie vide annule.
pub fn ask_path(label: &str, prompt: &str, place: Place) -> io::Result<Option<String>> {
    let question = Question::new(label)
        .hint("Glissez l'élément ici ou tapez son chemin.")
        .place(place)
        .check(&exists);
    let answer = match question.text(&format!("{prompt} (0 = retour) : ")) {
        Err(error) if is_cancel(&error) => return Ok(None),
        answer => answer?,
    };
    let path = answer.trim_matches(['"', '\'']).trim();
    Ok((!path.is_empty() && path != "0").then(|| path.to_string()))
}

/// Question fermée ; `label` est sa forme courte pour le terminal.
pub fn ask_yes_no(label: &str, prompt: &str, default: bool) -> io::Result<bool> {
    if interactive() {
        let default = if default { "o" } else { "n" };
        return Ok(Question::new(label).default(default).yes_no("")? == "o");
    }
    let suffix = if default { "O/n" } else { "o/N" };
    loop {
        match ask(&format!("{prompt} ({suffix}) : "))?
            .to_lowercase()
            .as_str()
        {
            "" => return Ok(default),
            "o" | "oui" | "y" | "yes" => return Ok(true),
            "n" | "non" | "no" => return Ok(false),
            _ => println!("[Erreur] Répondez par oui ou non."),
        }
    }
}

pub fn print_banner(text: &str) {
    if stage::windowed() || interactive() && print_header() {
        return;
    }
    let art = figlet_rs::FIGfont::standard()
        .ok()
        .and_then(|font| font.convert(text).map(|figure| figure.to_string()));
    match art {
        Some(art) => {
            println!();
            for line in art.lines().filter(|line| !line.trim().is_empty()) {
                println!("{}", line.trim_end());
            }
            println!();
        }
        None => println!("\n=== {text} ===\n"),
    }
}

/// Analyse les arguments ; `Err` contient le code de sortie (aide ou erreur).
pub fn parse_args<T: Parser>(name: &'static str, arguments: &[String]) -> Result<T, u8> {
    let line = std::iter::once(name.to_string()).chain(arguments.iter().cloned());
    T::try_parse_from(line).map_err(|error| {
        let _ = error.print();
        error.exit_code() as u8
    })
}

/// Exécute un outil et traduit ses erreurs en code de sortie.
pub fn run_cli(main: impl FnOnce() -> io::Result<u8>) -> u8 {
    match main() {
        Ok(code) => code,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            say!("\n⏹️  Interrompu.");
            130
        }
        Err(error) if is_cancel(&error) => 0,
        // La sortie a été fermée par le programme suivant (ex. « | more »).
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(error) if interactive() => {
            say!("❌ {error}");
            1
        }
        Err(error) => {
            eprintln!("❌ {error}");
            1
        }
    }
}

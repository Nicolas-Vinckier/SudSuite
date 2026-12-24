//! Saisies, bandeaux et gestion de fin commune aux outils.

use std::io::{self, Write};

use clap::Parser;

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

/// Demande un chemin ; `0` ou une saisie vide annule.
pub fn ask_path(prompt: &str) -> io::Result<Option<String>> {
    let answer = ask(&format!("{prompt} (0 = retour) : "))?;
    let path = answer.trim_matches(['"', '\'']).trim();
    Ok((!path.is_empty() && path != "0").then(|| path.to_string()))
}

/// Demande un numéro, à partir de 1, et renvoie l'option correspondante.
pub fn ask_choice<T: Copy>(prompt: &str, options: &[T]) -> io::Result<T> {
    loop {
        let number = ask(prompt)?.parse::<usize>().unwrap_or(0);
        if let Some(option) = number.checked_sub(1).and_then(|index| options.get(index)) {
            return Ok(*option);
        }
        println!("❌ Choix invalide.");
    }
}

pub fn ask_yes_no(prompt: &str, default: bool) -> io::Result<bool> {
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
            println!("\n⏹️  Interrompu.");
            130
        }
        // La sortie a été fermée par le programme suivant (ex. « | more »).
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(error) => {
            eprintln!("❌ {error}");
            1
        }
    }
}

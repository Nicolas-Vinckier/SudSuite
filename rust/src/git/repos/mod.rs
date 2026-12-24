//! SudGit Sync : met à jour plusieurs dépôts sans perdre le travail en cours.

mod command;
mod config;
mod symbols;
mod sync;

use std::io;
use std::path::Path;
use std::time::Duration;

use clap::Parser;

use crate::core::console::{ask, ask_path, parse_args, print_banner};
use crate::core::files::expand_user;
use crate::core::interrupt;
use command::{detect_branch, is_git_repo};
use config::{scan_parent, Config, Repo};
use symbols::*;

const MINIMUM_INTERVAL: u64 = 10;

#[derive(Parser)]
#[command(about = "Synchronise plusieurs dépôts Git en préservant les modifications locales.")]
struct Cli {}

fn error(message: impl std::fmt::Display) {
    println!("{ERROR} \x1b[91m{message}\x1b[0m");
}

fn warn(message: impl std::fmt::Display) {
    println!("{WARN}  \x1b[93m{message}\x1b[0m");
}

fn success(message: impl std::fmt::Display) {
    println!("{SUCCESS} \x1b[92m{message}\x1b[0m");
}

fn path_cell(path: &str) -> String {
    let characters: Vec<char> = path.chars().collect();
    if characters.len() <= 48 {
        return path.to_string();
    }
    let end: String = characters[characters.len() - 45..].iter().collect();
    format!("...{end}")
}

/// Cellule de 18 caractères visibles, couleurs non comprises.
fn branch_cell(repo: &Repo) -> String {
    let (mut branch, suffix) = if repo.branch.is_empty() {
        (detect_branch(Path::new(&repo.path)), " (auto)")
    } else {
        (repo.branch.clone(), "")
    };
    let width = 18 - suffix.len();
    if branch.chars().count() > width {
        branch = branch
            .chars()
            .take(width - 3)
            .chain("...".chars())
            .collect();
    }
    let padding = " ".repeat(width - branch.chars().count());
    format!("\x1b[96m{branch}\x1b[90m{suffix}\x1b[0m{padding}")
}

fn print_repos(repos: &[Repo]) {
    let line = |left: &str, middle: &str, right: &str| {
        let dashes = |count| "─".repeat(count);
        println!(
            "\x1b[96m{left}{}{middle}{}{middle}{}{right}\x1b[0m",
            dashes(4),
            dashes(50),
            dashes(20)
        );
    };
    let bar = "\x1b[96m│\x1b[0m";
    println!();
    line("┌", "┬", "┐");
    println!(
        "{bar} ID {bar} {:<48} {bar} {:<18} {bar}",
        "Dossier / Chemin", "Branche"
    );
    line("├", "┼", "┤");
    for (index, repo) in repos.iter().enumerate() {
        let (path, branch) = (path_cell(&repo.path), branch_cell(repo));
        println!(
            "{bar} {:<2} {bar} {path:<48} {bar} {branch} {bar}",
            index + 1
        );
    }
    line("└", "┴", "┘");
}

fn print_config_menu(config: &Config) {
    println!("\n\x1b[93m--- {GEAR}  Configuration des dépôts ---\x1b[0m");
    if config.repos.is_empty() {
        println!("{FOLDER} Aucun dépôt configuré pour le moment.");
    } else {
        print_repos(&config.repos);
    }
    println!(
        "{STOPWATCH}  Intervalle actuel : \x1b[93m{} secondes\x1b[0m",
        config.interval
    );
    println!(
        "{LIGHTNING} Dépôts traités en parallèle : \x1b[93m{}\x1b[0m",
        config.workers
    );
    let emojis = if config.emojis {
        "\x1b[92mActivés\x1b[0m"
    } else {
        "\x1b[91mDésactivés (Mode Texte)\x1b[0m"
    };
    println!("{SHUFFLE} Émojis : {emojis}");
    println!("\nOptions :");
    println!("1. {PLUS} Ajouter un dossier");
    println!("2. {MINUS} Supprimer un dossier");
    println!("3. {SEARCH} Scan de dossier parent");
    println!("4. {PENCIL}  Modifier la branche d'un dossier");
    println!("5. {STOPWATCH}  Modifier l'intervalle de sync (Mode Continu)");
    println!("6. {LIGHTNING} Modifier le nombre de dépôts en parallèle");
    println!("7. {SHUFFLE} Basculer Émojis / Texte seul");
    println!("0. {RETURN} Retour au menu principal");
}

/// Demande un entier ; `None` si la saisie est annulée (0) ou invalide.
fn ask_number(prompt: &str) -> io::Result<Option<i64>> {
    let number = ask(prompt)?.parse::<i64>().ok();
    if number.is_none() {
        error("Entrée invalide, veuillez saisir un nombre entier.");
    }
    Ok(number.filter(|number| *number != 0))
}

fn ask_repo(config: &Config, action: &str) -> io::Result<Option<usize>> {
    let count = config.repos.len();
    if count == 0 {
        warn(format!("Aucun dépôt à {action}."));
        return Ok(None);
    }
    let prompt = format!("Numéro du dépôt à {action} (1-{count}, 0 pour annuler) : ");
    let Some(number) = ask_number(&prompt)? else {
        return Ok(None);
    };
    let index = usize::try_from(number - 1)
        .ok()
        .filter(|index| *index < count);
    if index.is_none() {
        error("Numéro invalide.");
    }
    Ok(index)
}

fn ask_folder(prompt: &str) -> io::Result<Option<std::path::PathBuf>> {
    let Some(answer) = ask_path(prompt)? else {
        return Ok(None);
    };
    let path = std::path::absolute(expand_user(&answer))?;
    if !path.is_dir() {
        error("Ce chemin n'existe pas ou n'est pas un dossier valide.");
        return Ok(None);
    }
    Ok(Some(path))
}

fn add_repo(config: &mut Config) -> io::Result<()> {
    let Some(path) = ask_folder("Chemin absolu ou relatif du dépôt git")? else {
        return Ok(());
    };
    if !is_git_repo(&path) {
        warn("Ce dossier ne semble pas être un dépôt git valide (aucun dossier .git trouvé).");
        let answer = ask("Voulez-vous tout de même l'ajouter ? (o/n) : ")?.to_lowercase();
        if !matches!(answer.as_str(), "o" | "oui") {
            return Ok(());
        }
    }
    let branch = ask("Branche cible (laissez vide pour auto-détection) : ")?;
    if config.add_or_update(&path.to_string_lossy(), &branch) {
        warn("Ce chemin est déjà configuré, modification de la branche...");
    }
    config.save();
    success("Dépôt configuré.");
    Ok(())
}

fn scan(config: &mut Config) -> io::Result<()> {
    let Some(parent) = ask_folder("Dossier parent à scanner (ex: C:/Dev/Projets)")? else {
        return Ok(());
    };
    println!("{HOURGLASS} Scan de {} en cours...", parent.display());
    match scan_parent(&mut config.repos, &parent) {
        Ok(scan) => {
            if scan.added + scan.removed > 0 {
                config.save();
            }
            success("Scan terminé !");
            println!("   {SEARCH} Dépôts Git détectés : {}", scan.found);
            println!("   {PLUS} Nouveaux dépôts ajoutés : {}", scan.added);
            println!("   {MINUS} Dépôts retirés (non trouvés) : {}", scan.removed);
        }
        Err(cause) => error(format!("Erreur lors du scan : {cause}")),
    }
    Ok(())
}

fn configure() -> io::Result<()> {
    let mut config = Config::load()?;
    loop {
        print_config_menu(&config);
        match ask(&format!("\n{POINTER} Votre choix (0-7) : "))?.as_str() {
            "0" => return Ok(()),
            "1" => add_repo(&mut config)?,
            "2" => {
                if let Some(index) = ask_repo(&config, "supprimer")? {
                    let repo = config.repos.remove(index);
                    config.save();
                    success(format!("Dépôt retiré de la liste : {}", repo.path));
                }
            }
            "3" => scan(&mut config)?,
            "4" => {
                if let Some(index) = ask_repo(&config, "modifier")? {
                    config.repos[index].branch =
                        ask("Nouvelle branche cible (laissez vide pour auto-détection) : ")?;
                    config.save();
                    success("Branche mise à jour.");
                }
            }
            "5" => {
                let prompt = "Nouvel intervalle en secondes (min 10, 0 pour annuler) : ";
                if let Some(seconds) = ask_number(prompt)? {
                    config.interval = u64::try_from(seconds).unwrap_or(0).max(MINIMUM_INTERVAL);
                    config.save();
                    success(format!("Intervalle réglé à {}s.", config.interval));
                }
            }
            "6" => {
                let prompt = "Nombre de dépôts à traiter en parallèle (1 à 64, 0 pour annuler) : ";
                if let Some(workers) = ask_number(prompt)? {
                    config.workers = workers.clamp(1, 64) as usize;
                    config.save();
                    success(format!("{} dépôt(s) en parallèle.", config.workers));
                }
            }
            "7" => {
                config.emojis = !config.emojis;
                config.save();
                use_emojis(config.emojis);
                let mode = if config.emojis { "Émojis" } else { "Texte" };
                success(format!("Mode {mode} activé."));
            }
            _ => error("Option invalide."),
        }
    }
}

/// Renvoie `false` si aucun dépôt n'est configuré.
fn synchronize() -> io::Result<bool> {
    let config = Config::load()?;
    if config.repos.is_empty() {
        println!();
        warn("Aucun dépôt configuré. Ajoutez-en avec le choix 3 du menu.");
        return Ok(false);
    }
    let workers = config.workers.min(config.repos.len());
    println!(
        "\n\x1b[94m{ROCKET} Lancement de la synchronisation (GitSync) — {workers} dépôt(s) en parallèle...\x1b[0m"
    );
    let summary = sync::sync_all(&config.repos, workers);
    let line = "=".repeat(45);
    println!("\n{line}");
    println!("{CHART} \x1b[1mBilan final de la GitSync :\x1b[0m");
    println!(
        "  {SUCCESS} \x1b[92mDépôts à jour ou mis à jour : {}\x1b[0m",
        summary.succeeded
    );
    println!(
        "  {ERROR} \x1b[91mDépôts en échec ou ignorés  : {}\x1b[0m",
        summary.failed
    );
    println!(
        "  {STOPWATCH}  Durée totale : \x1b[93m{:.1}s\x1b[0m",
        summary.seconds
    );
    println!("{line}");
    Ok(true)
}

fn synchronize_continuously() -> io::Result<()> {
    let interval = Config::load()?.interval;
    println!(
        "\n\x1b[94m{SYNC} Mode de synchronisation continue activé (intervalle : {interval}s).\x1b[0m"
    );
    println!("\x1b[93mAppuyez sur Ctrl+C pour arrêter et quitter.\x1b[0m\n");
    let mut iteration = 1;
    while !interrupt::requested() {
        println!("\n\x1b[95m--- {SYNC} Itération n°{iteration} ---\x1b[0m");
        if !synchronize()? {
            return Ok(());
        }
        if !interrupt::requested() {
            println!("\n\x1b[90m[Attente de {interval} secondes avant la prochaine vérification...]\x1b[0m");
            interrupt::sleep(Duration::from_secs(interval));
        }
        iteration += 1;
    }
    Ok(())
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudGitSync");
    if let Err(code) = parse_args::<Cli>("git", arguments) {
        return Ok(code);
    }
    loop {
        let config = Config::load()?;
        println!("\n\x1b[95m--- {COMPASS} Menu Principal ---\x1b[0m");
        println!("1. {ROCKET} Lancement unique");
        println!("2. {SYNC} Lancement continu ({}s)", config.interval);
        println!("3. {GEAR}  Configurer les dossiers à vérifier");
        println!("0. {DOOR} Quitter");
        let choice = ask(&format!("\n{POINTER} Votre choix (0-3) : "))?;
        let result = match choice.as_str() {
            "1" | "2" => {
                let _guard = interrupt::guard();
                let result = if choice == "1" {
                    synchronize().map(|_| ())
                } else {
                    synchronize_continuously()
                };
                if interrupt::requested() {
                    println!();
                    warn("Interruption détectée (Ctrl+C). Fermeture de SudGit Sync.");
                    return Ok(0);
                }
                result
            }
            "3" => configure(),
            "0" => {
                println!("\n{BYE} \x1b[96mMerci d'avoir utilisé SudGit Sync. À bientôt !\x1b[0m\n");
                return Ok(0);
            }
            _ => {
                error("Choix invalide, veuillez réessayer.");
                Ok(())
            }
        };
        match result {
            Err(cause) if cause.kind() == io::ErrorKind::UnexpectedEof => return Err(cause),
            Err(cause) => error(cause),
            Ok(()) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cellules_du_tableau() {
        assert_eq!(path_cell("court"), "court");
        let long = format!("C:\\{}", "é".repeat(60));
        assert_eq!(path_cell(&long).chars().count(), 48);
        let visible = |branch: &str| {
            let cell = branch_cell(&Repo {
                path: "absent".into(),
                branch: branch.into(),
            });
            ["\x1b[96m", "\x1b[90m", "\x1b[0m"]
                .iter()
                .fold(cell, |text, code| text.replace(code, ""))
        };
        assert_eq!(
            visible("branche-configurée-très-longue"),
            "branche-configu..."
        );
        assert_eq!(visible(""), "Inaccess... (auto)");
        assert_eq!(visible("dev"), format!("{:<18}", "dev"));
    }
}

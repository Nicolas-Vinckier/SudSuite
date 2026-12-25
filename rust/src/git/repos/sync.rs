//! Synchronisation d'un dépôt avec sa branche cible.

use std::path::Path;
use std::time::Instant;

use super::command::{current_branch, detect_branch, git, is_git_repo, pop_stash, push_stash};
use super::config::Repo;
use super::symbols::*;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::stage::{self, Way};

type Logs = Vec<String>;

fn is_up_to_date(repo: &Path, branch: &str) -> bool {
    let local = git(repo, &["rev-parse", branch]);
    local.is_ok() && local == git(repo, &["rev-parse", &format!("origin/{branch}")])
}

fn checkout_target(repo: &Path, branch: &str, logs: &mut Logs) -> bool {
    logs.push(format!(
        "  {SHUFFLE} Passage sur la branche \x1b[96m{branch}\x1b[0m..."
    ));
    git(repo, &["checkout", branch])
        .inspect_err(|error| {
            logs.push(format!(
                "  {ERROR} \x1b[91mErreur lors du checkout vers {branch} : {error}\x1b[0m"
            ));
        })
        .is_ok()
}

fn pull(repo: &Path, branch: &str, logs: &mut Logs) -> bool {
    logs.push(format!(
        "  {SYNC} Synchronisation (git pull origin {branch})..."
    ));
    match git(repo, &["pull", "origin", branch]) {
        Ok(_) => {
            logs.push(format!(
                "  {SUCCESS} \x1b[92mBranche \x1b[96m{branch}\x1b[92m mise à jour avec succès.\x1b[0m"
            ));
            true
        }
        Err(error) => {
            logs.push(format!(
                "  {ERROR} \x1b[91mErreur lors du pull de {branch} : {error}\x1b[0m"
            ));
            false
        }
    }
}

fn checkout_back(repo: &Path, reference: &str, logs: &mut Logs) -> bool {
    logs.push(format!(
        "  {SHUFFLE} Retour à l'emplacement initial (\x1b[96m{reference}\x1b[0m)..."
    ));
    git(repo, &["checkout", reference])
        .inspect_err(|error| {
            logs.push(format!(
                "  {WARN}  \x1b[93mAvertissement lors du retour sur {reference} : {error}\x1b[0m"
            ));
        })
        .is_ok()
}

fn restore_stash(repo: &Path, tag: &str, logs: &mut Logs) -> bool {
    logs.push(format!(
        "  {OUTBOX} \x1b[93mRestauration du stash {tag}...\x1b[0m"
    ));
    match pop_stash(repo, tag) {
        Ok(_) => {
            logs.push(format!(
                "  {SUCCESS} \x1b[92mModifications locales restaurées avec succès.\x1b[0m"
            ));
            true
        }
        Err(error) => {
            logs.push(format!(
                "  {WARN}  \x1b[93mAvertissement lors du stash pop : {error}\x1b[0m"
            ));
            logs.push(format!(
                "  {WARN}  Vos modifications restent dans le stash {tag} (git stash list)."
            ));
            false
        }
    }
}

/// Met à jour la cible puis remet le dépôt dans son état de travail initial.
///
/// Après un Ctrl+C, la commande git en cours s'arrête mais la remise en état
/// a quand même lieu.
fn update(repo: &Path, current: &str, target: &str, logs: &mut Logs) -> bool {
    let original = if current == "HEAD" {
        match git(repo, &["rev-parse", "HEAD"]) {
            Ok(commit) => commit,
            Err(error) => {
                logs.push(format!(
                    "  {ERROR} Impossible de retrouver le commit initial : {error}"
                ));
                return false;
            }
        }
    } else {
        current.to_string()
    };
    let stash = match push_stash(repo) {
        Ok(stash) => stash,
        Err(error) => {
            logs.push(format!(
                "  {ERROR} \x1b[91mErreur lors du stash des modifications locales : {error}\x1b[0m"
            ));
            return false;
        }
    };
    if let Some(tag) = &stash {
        logs.push(format!(
            "  {BOX} \x1b[93mModifications locales sauvegardées (Stash ID: {tag})...\x1b[0m"
        ));
    }

    let switch = current != target;
    let updated = (!switch || checkout_target(repo, target, logs)) && pull(repo, target, logs);
    // Un checkout refusé laisse le dépôt sur sa branche : y revenir est sans effet.
    if switch && current_branch(repo) != current && !checkout_back(repo, &original, logs) {
        if let Some(tag) = &stash {
            logs.push(format!(
                "  {WARN} Modifications locales conservées dans le stash {tag}."
            ));
        }
        return false;
    }
    stash.is_none_or(|tag| restore_stash(repo, &tag, logs)) && updated
}

pub fn sync_repo(repo: &Repo) -> (bool, Logs) {
    let path = Path::new(&repo.path);
    let mut logs = vec![format!(
        "\n{FOLDER} \x1b[1mTraitement de : {}\x1b[0m",
        repo.path
    )];
    if !is_git_repo(path) {
        logs.push(format!(
            "  {ERROR} \x1b[91mErreur : Dossier non-Git ou inexistant.\x1b[0m"
        ));
        return (false, logs);
    }
    let current = current_branch(path);
    let target = if repo.branch.is_empty() {
        detect_branch(path)
    } else {
        repo.branch.clone()
    };
    logs.push(format!(
        "  {TARGET} Branche de travail : \x1b[96m{current}\x1b[0m | Branche cible : \x1b[96m{target}\x1b[0m"
    ));
    logs.push(format!(
        "  {HOURGLASS} Récupération de l'état distant (git fetch --prune)..."
    ));
    if let Err(error) = git(path, &["fetch", "--prune"]) {
        logs.push(format!(
            "  {ERROR} \x1b[91mErreur de fetch : {error}\x1b[0m"
        ));
        return (false, logs);
    }
    if is_up_to_date(path, &target) {
        logs.push(format!(
            "  {SUCCESS} \x1b[92mBranche \x1b[96m{target}\x1b[92m déjà à jour.\x1b[0m"
        ));
        return (true, logs);
    }
    if interrupt::requested() {
        return (false, logs);
    }
    logs.push(format!(
        "  {INBOX} \x1b[93mMises à jour distantes détectées sur \x1b[96m{target}\x1b[0m..."
    ));
    let updated = update(path, &current, &target, &mut logs);
    (updated, logs)
}

pub struct Summary {
    pub succeeded: usize,
    pub failed: usize,
    pub seconds: f64,
}

/// Nom du dépôt et de son dossier, assez pour le reconnaître.
fn short(path: &str) -> String {
    let parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

/// Message sans couleurs ni symbole en tête.
fn plain(log: &str) -> String {
    let mut text = String::new();
    let mut colored = false;
    for character in log.chars() {
        match character {
            '\x1b' => colored = true,
            'm' if colored => colored = false,
            _ if colored => {}
            '\n' => text.push(' '),
            character => text.push(character),
        }
    }
    text.trim_start_matches(|character: char| !character.is_alphanumeric())
        .trim_end()
        .into()
}

/// Synchronise les dépôts en parallèle ; chaque bilan s'affiche d'un bloc.
pub fn sync_all(repos: &[Repo], workers: usize) -> Summary {
    let started = Instant::now();
    stage::renew();
    stage::plan(repos.len(), 0, 0);
    let results = parallel::map(repos, workers, |repo| {
        if interrupt::requested() {
            return false;
        }
        stage::doing(&repo.path);
        let (succeeded, logs) = sync_repo(repo);
        let last = logs.last().map(|log| plain(log)).unwrap_or_default();
        let way = match succeeded {
            false => Way::Failed,
            true if last.contains("déjà à jour") => Way::Skipped,
            true => Way::Done,
        };
        // La cause de l'échec précède parfois le retour à la branche de travail.
        let cause = logs.iter().map(|log| plain(log));
        let cause = cause.rev().find(|log| log.contains("Erreur"));
        stage::deed(
            way,
            &short(&repo.path),
            &cause.filter(|_| !succeeded).unwrap_or(last),
            0,
        );
        say!("{}", logs.join("\n"));
        succeeded
    });
    let succeeded = results.iter().filter(|succeeded| **succeeded).count();
    Summary {
        succeeded,
        failed: results.len() - succeeded,
        seconds: started.elapsed().as_secs_f64(),
    }
}

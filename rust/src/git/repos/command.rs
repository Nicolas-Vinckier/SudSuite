//! Commandes git, détection de branche et stash dédié.

use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::files::sha256_hex;
use crate::core::process::command;

const PREFERRED_BRANCHES: [&str; 5] = ["SudBranch", "main", "master", "dev", "develop"];

/// Sortie de la commande, ou message d'erreur de git.
pub fn git(repo: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = command("git")
        .args(arguments)
        .current_dir(repo)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("git est introuvable ou inutilisable : {error}"))?;
    let text = |data: &[u8]| String::from_utf8_lossy(data).trim().to_string();
    if output.status.success() {
        Ok(text(&output.stdout))
    } else {
        Err(text(&output.stderr))
    }
}

/// Comme `git`, mais une sortie vide ou une erreur donne `None`.
fn query(repo: &Path, arguments: &[&str]) -> Option<String> {
    git(repo, arguments)
        .ok()
        .filter(|output| !output.is_empty())
}

pub fn is_git_repo(path: &Path) -> bool {
    path.join(".git").is_dir()
}

fn strip_origin(reference: &str) -> String {
    reference
        .strip_prefix("origin/")
        .unwrap_or(reference)
        .to_string()
}

/// Branche désignée par `origin/HEAD`.
fn remote_head_branch(repo: &Path) -> Option<String> {
    query(
        repo,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .or_else(|| {
        query(repo, &["rev-parse", "--abbrev-ref", "origin/HEAD"])
            .filter(|reference| reference != "origin/HEAD")
    })
    .map(|reference| strip_origin(&reference))
}

fn first_preferred(branches: &[String]) -> Option<String> {
    PREFERRED_BRANCHES
        .iter()
        .find(|name| branches.iter().any(|branch| branch == *name))
        .map(|name| name.to_string())
}

fn remote_branches(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("origin/") && !line.contains("->"))
        .map(strip_origin)
        .collect()
}

fn checked_out_branch(repo: &Path) -> Option<String> {
    query(repo, &["branch", "--show-current"])
}

/// Branche à synchroniser : celle du serveur, sinon une branche habituelle.
pub fn detect_branch(repo: &Path) -> String {
    if !is_git_repo(repo) {
        return "Inaccessible".to_string();
    }
    let local_branches = || {
        let output = query(repo, &["branch", "--format=%(refname:short)"])?;
        let branches: Vec<_> = output.lines().map(|line| line.trim().to_string()).collect();
        first_preferred(&branches)
    };
    remote_head_branch(repo)
        .or_else(|| first_preferred(&remote_branches(&query(repo, &["branch", "-r"])?)))
        .or_else(local_branches)
        .or_else(|| checked_out_branch(repo))
        .unwrap_or_else(|| "Inconnue".to_string())
}

/// Branche courante, ou `HEAD` si aucune branche n'est extraite.
pub fn current_branch(repo: &Path) -> String {
    checked_out_branch(repo).unwrap_or_else(|| "HEAD".to_string())
}

/// Référence `stash@{N}` du stash qui porte exactement ce nom.
fn find_stash(list: &str, tag: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (reference, subject) = line.split_once(": ")?;
        let (_, message) = subject.split_once(": ")?;
        (message == tag).then(|| reference.to_string())
    })
}

/// Met de côté toutes les modifications locales ; `None` s'il n'y en a pas.
pub fn push_stash(repo: &Path) -> Result<Option<String>, String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if git(repo, &["status", "--porcelain"])?.is_empty() {
        return Ok(None);
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let unique = sha256_hex(format!("{nanos}-{}-{count}", std::process::id()).as_bytes());
    let tag = format!("sudgit-stash-{}", &unique[..8]);
    git(repo, &["stash", "push", "-u", "-m", &tag])?;
    let list = git(repo, &["stash", "list"])?;
    match find_stash(&list, &tag) {
        Some(_) => Ok(Some(tag)),
        None => Err(format!("stash introuvable après sa création ({tag})")),
    }
}

pub fn pop_stash(repo: &Path, tag: &str) -> Result<String, String> {
    let list = git(repo, &["stash", "list"])?;
    let reference = find_stash(&list, tag).ok_or_else(|| format!("Stash introuvable ({tag})."))?;
    git(repo, &["stash", "pop", "--index", &reference])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_distantes_et_nom_exact_du_stash() {
        let output =
            "fork/SudBranch\n  origin/HEAD -> origin/main\n  origin/topic/main\n  origin/dev";
        assert_eq!(
            first_preferred(&remote_branches(output)).as_deref(),
            Some("dev")
        );
        assert_eq!(strip_origin("origin/feature/été"), "feature/été");
        let list = "stash@{0}: On main: autre sudgit-stash-ab\nstash@{1}: On main: sudgit-stash-ab";
        assert_eq!(
            find_stash(list, "sudgit-stash-ab").as_deref(),
            Some("stash@{1}")
        );
        assert_eq!(find_stash(list, "sudgit-stash-a"), None);
    }
}

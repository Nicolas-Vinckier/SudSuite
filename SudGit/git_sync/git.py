"""Exécution de commandes git, détection de branche et stashes dédiés."""

import os
import subprocess
import uuid

PREFERRED_BRANCHES = ["SudBranch", "main", "master", "dev", "develop"]


def run_git_command(repo_path, commande):
    """
    Exécute une commande git dans le dépôt spécifié et retourne (succès, sortie)
    """
    try:
        if isinstance(commande, str):
            commande = commande.split()

        result = subprocess.run(
            ["git"] + commande,
            cwd=repo_path,
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode == 0:
            return True, result.stdout.strip()
        return False, result.stderr.strip()
    except Exception as e:
        return False, str(e)


def is_git_repo(path):
    """Indique si le chemin est un dossier contenant un dossier .git."""
    return os.path.exists(path) and os.path.isdir(os.path.join(path, ".git"))


def _strip_origin(ref):
    return ref[7:] if ref.startswith("origin/") else ref


def _remote_head_branch(repo_path):
    """Branche pointée par origin/HEAD, ou None."""
    ok, out = run_git_command(
        repo_path, ["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]
    )
    if ok and out and out.strip():
        return _strip_origin(out.strip())

    ok, out = run_git_command(repo_path, ["rev-parse", "--abbrev-ref", "origin/HEAD"])
    if ok and out and out.strip() and out.strip() != "origin/HEAD":
        return _strip_origin(out.strip())
    return None


def _first_preferred(branches):
    for pref in PREFERRED_BRANCHES:
        if pref in branches:
            return pref
    return None


def _remote_preferred_branch(repo_path):
    """Première branche distante standard trouvée, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "-r"])
    if ok and out and out.strip():
        r_branches = [
            line.strip().split("/")[-1]
            for line in out.splitlines()
            if line.strip() and "->" not in line
        ]
        return _first_preferred(r_branches)
    return None


def _local_preferred_branch(repo_path):
    """Première branche locale standard trouvée, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "--format=%(refname:short)"])
    if ok and out and out.strip():
        l_branches = [b.strip() for b in out.splitlines() if b.strip()]
        return _first_preferred(l_branches)
    return None


def _checked_out_branch(repo_path):
    """Branche courante, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "--show-current"])
    if ok and out and out.strip():
        return out.strip()
    return None


def detect_repo_branch(repo_path):
    """
    Détecte la branche par défaut d'un dépôt Git local.
    Recherche d'abord la branche pointeur distante (origin/HEAD),
    puis les branches distantes/locales standards (SudBranch, main, master...),
    et enfin la branche courante.
    """
    if not is_git_repo(repo_path):
        return "Inaccessible"

    return (
        _remote_head_branch(repo_path)
        or _remote_preferred_branch(repo_path)
        or _local_preferred_branch(repo_path)
        or _checked_out_branch(repo_path)
        or "Inconnue"
    )


def detect_current_branch(repo_path):
    """Retourne la branche extraite, ou "HEAD" si la tête est détachée."""
    ok, branch = run_git_command(repo_path, ["branch", "--show-current"])
    if ok and branch:
        return branch
    ok_head, out_head = run_git_command(repo_path, ["rev-parse", "--abbrev-ref", "HEAD"])
    return out_head if (ok_head and out_head != "HEAD") else "HEAD"


def push_custom_stash(repo_path):
    """
    Met en stash les modifications locales (staged + unstaged + untracked)
    avec un identifiant unique pour ne pas impacter les autres stashes.
    Retourne (succès, stash_tag).
    """
    ok_status, out_status = run_git_command(repo_path, ["status", "--porcelain"])
    if not ok_status or not out_status.strip():
        # Rien à stasher
        return True, None

    stash_tag = f"sudgit-stash-{uuid.uuid4().hex[:8]}"
    ok_stash, _ = run_git_command(repo_path, ["stash", "push", "-u", "-m", stash_tag])
    if not ok_stash:
        return False, None

    ok_list, out_list = run_git_command(repo_path, ["stash", "list"])
    if ok_list and stash_tag in out_list:
        return True, stash_tag

    return False, None


def pop_custom_stash(repo_path, stash_tag):
    """
    Restaure exactement le stash correspondant à stash_tag par son index stash@{N}.
    """
    if not stash_tag:
        return True, "Aucun stash à restaurer."

    ok_list, out_list = run_git_command(repo_path, ["stash", "list"])
    if not ok_list or not out_list:
        return False, "Impossible d'obtenir la liste des stashes."

    target_ref = None
    for line in out_list.splitlines():
        if stash_tag in line:
            # Format classique: "stash@{0}: On branch: sudgit-stash-1a2b3c4d"
            target_ref = line.split(":")[0].strip()
            break

    if not target_ref:
        return False, f"Stash introuvable ({stash_tag})."

    return run_git_command(repo_path, ["stash", "pop", target_ref])

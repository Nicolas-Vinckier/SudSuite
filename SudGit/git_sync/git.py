"""Exécution de commandes git, détection de branche et stashes dédiés."""

import os
import subprocess
import uuid

PREFERRED_BRANCHES = ["SudBranch", "main", "master", "dev", "develop"]


def run_git_command(repo_path, command):
    """
    Exécute une commande git dans le dépôt spécifié et retourne (succès, sortie)
    """
    try:
        if isinstance(command, str):
            command = command.split()

        result = subprocess.run(
            ["git"] + command,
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
    return os.path.isdir(os.path.join(path, ".git"))


def _strip_origin(ref):
    return ref[7:] if ref.startswith("origin/") else ref


def _remote_head_branch(repo_path):
    """Branche pointée par origin/HEAD, ou None."""
    ok, out = run_git_command(
        repo_path, ["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]
    )
    if ok and out:
        return _strip_origin(out)

    ok, out = run_git_command(repo_path, ["rev-parse", "--abbrev-ref", "origin/HEAD"])
    if ok and out and out != "origin/HEAD":
        return _strip_origin(out)
    return None


def _first_preferred(branches):
    for pref in PREFERRED_BRANCHES:
        if pref in branches:
            return pref
    return None


def _remote_preferred_branch(repo_path):
    """Première branche distante standard trouvée, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "-r"])
    if ok and out:
        r_branches = [
            _strip_origin(line.strip())
            for line in out.splitlines()
            if line.strip().startswith("origin/") and "->" not in line
        ]
        return _first_preferred(r_branches)
    return None


def _local_preferred_branch(repo_path):
    """Première branche locale standard trouvée, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "--format=%(refname:short)"])
    if ok and out:
        l_branches = [b.strip() for b in out.splitlines() if b.strip()]
        return _first_preferred(l_branches)
    return None


def _checked_out_branch(repo_path):
    """Branche courante, ou None."""
    ok, out = run_git_command(repo_path, ["branch", "--show-current"])
    return out if ok and out else None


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
    """Retourne la branche courante, ou « HEAD » si la tête est détachée."""
    branch = _checked_out_branch(repo_path)
    if branch:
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
    if not ok_status:
        return False, None
    if not out_status.strip():
        return True, None

    stash_tag = f"sudgit-stash-{uuid.uuid4().hex[:8]}"
    ok_stash, _ = run_git_command(repo_path, ["stash", "push", "-u", "-m", stash_tag])
    if not ok_stash:
        return False, None

    ok_list, out_list = run_git_command(repo_path, ["stash", "list"])
    if ok_list and _find_stash_ref(out_list, stash_tag):
        return True, stash_tag

    return False, None


def _find_stash_ref(stash_list, stash_tag):
    for line in stash_list.splitlines():
        ref, _, subject = line.partition(": ")
        _, _, message = subject.partition(": ")
        if message == stash_tag:
            return ref
    return None


def pop_custom_stash(repo_path, stash_tag):
    """
    Restaure exactement le stash correspondant à stash_tag par son index stash@{N}.
    """
    if not stash_tag:
        return True, "Aucun stash à restaurer."

    ok_list, out_list = run_git_command(repo_path, ["stash", "list"])
    if not ok_list or not out_list:
        return False, "Impossible d'obtenir la liste des stashes."

    target_ref = _find_stash_ref(out_list, stash_tag)

    if not target_ref:
        return False, f"Stash introuvable ({stash_tag})."

    return run_git_command(repo_path, ["stash", "pop", "--index", target_ref])

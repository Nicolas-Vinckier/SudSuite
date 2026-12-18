"""Synchronisation d'un dépôt git avec sa branche cible."""

import time
from concurrent.futures import ThreadPoolExecutor, as_completed

from .emojis import E
from .git import (
    detect_current_branch,
    detect_repo_branch,
    is_git_repo,
    pop_custom_stash,
    push_custom_stash,
    run_git_command,
)


def _is_up_to_date(repo_path, target_branch):
    """True si la branche cible locale est identique à origin/<branche>."""
    ok_local, rev_local = run_git_command(repo_path, ["rev-parse", target_branch])
    ok_remote, rev_remote = run_git_command(
        repo_path, ["rev-parse", f"origin/{target_branch}"]
    )
    return ok_local and ok_remote and rev_local == rev_remote


def _checkout_target(repo_path, target_branch, logs):
    """Bascule sur la branche cible et signale tout échec du checkout."""
    logs.append(
        f"  {E['SHUFFLE']} Passage sur la branche \033[96m{target_branch}\033[0m..."
    )
    co_ok, co_out = run_git_command(repo_path, ["checkout", target_branch])
    if not co_ok:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du checkout vers {target_branch} : {co_out}\033[0m"
        )
    return co_ok


def _pull_target(repo_path, target_branch, logs):
    logs.append(f"  {E['SYNC']} Synchronisation (git pull origin {target_branch})...")
    pull_ok, pull_out = run_git_command(repo_path, ["pull", "origin", target_branch])
    if pull_ok:
        logs.append(
            f"  {E['SUCCESS']} \033[92mBranche \033[96m{target_branch}\033[92m mise à jour avec succès.\033[0m"
        )
    else:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du pull de {target_branch} : {pull_out}\033[0m"
        )
    return pull_ok


def _checkout_back(repo_path, current_branch, logs):
    logs.append(
        f"  {E['SHUFFLE']} Retour sur la branche initiale (\033[96m{current_branch}\033[0m)..."
    )
    co_back_ok, co_back_out = run_git_command(repo_path, ["checkout", current_branch])
    if not co_back_ok:
        logs.append(
            f"  {E['WARN']}  \033[93mAvertissement lors du retour sur {current_branch} : {co_back_out}\033[0m"
        )
    return co_back_ok


def _restore_stash(repo_path, stash_tag, logs):
    logs.append(f"  {E['OUTBOX']} \033[93mRestauration du stash {stash_tag}...\033[0m")
    pop_ok, pop_msg = pop_custom_stash(repo_path, stash_tag)
    if pop_ok:
        logs.append(
            f"  {E['SUCCESS']} \033[92mModifications locales restaurées avec succès.\033[0m"
        )
    else:
        logs.append(
            f"  {E['WARN']}  \033[93mAvertissement lors du stash pop : {pop_msg}\033[0m"
        )
    return pop_ok


def _update_target_branch(repo_path, current_branch, target_branch, logs):
    """Met à jour la cible puis restaure le dépôt dans son état de travail initial."""
    original_ref = current_branch
    if current_branch == "HEAD":
        ok, original_ref = run_git_command(repo_path, ["rev-parse", "HEAD"])
        if not ok:
            logs.append(f"  {E['ERROR']} Impossible de retrouver le commit initial : {original_ref}")
            return False

    stash_ok, stash_tag = push_custom_stash(repo_path)
    if not stash_ok:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du stash des modifications locales.\033[0m"
        )
        return False

    if stash_tag:
        logs.append(
            f"  {E['BOX']} \033[93mModifications locales sauvegardées (Stash ID: {stash_tag})...\033[0m"
        )

    switch_branch = current_branch != target_branch
    if switch_branch and not _checkout_target(repo_path, target_branch, logs):
        if stash_tag:
            _restore_stash(repo_path, stash_tag, logs)
        return False

    pull_ok = _pull_target(repo_path, target_branch, logs)

    if switch_branch and not _checkout_back(repo_path, original_ref, logs):
        if stash_tag:
            logs.append(f"  {E['WARN']} Modifications locales conservées dans le stash {stash_tag}.")
        return False
    if stash_tag:
        return _restore_stash(repo_path, stash_tag, logs) and pull_ok
    return pull_ok


def sync_repo(repo):
    """
    Synchronise un dépôt git avec sa branche cible (par défaut ou configurée) :
    1. Détecte la branche courante et la branche cible.
    2. Exécute git fetch --prune.
    3. Si la branche cible est déjà à jour avec origin/branche_cible, s'arrête là.
    4. Sinon : stash des modifications locales, checkout de la branche cible si
       nécessaire, pull, retour sur la branche d'origine puis restauration du stash.
    Retourne (succès, logs).
    """
    logs = []
    repo_path = repo["chemin"]
    logs.append(f"\n{E['FOLDER']} \033[1mTraitement de : {repo_path}\033[0m")

    if not is_git_repo(repo_path):
        logs.append(
            f"  {E['ERROR']} \033[91mErreur : Dossier non-Git ou inexistant.\033[0m"
        )
        return False, logs

    current_branch = detect_current_branch(repo_path)
    target_branch = repo.get("branche") or detect_repo_branch(repo_path)
    logs.append(
        f"  {E['TARGET']} Branche de travail : \033[96m{current_branch}\033[0m | Branche cible : \033[96m{target_branch}\033[0m"
    )

    logs.append(
        f"  {E['HOURGLASS']} Récupération de l'état distant (git fetch --prune)..."
    )
    fetch_ok, fetch_output = run_git_command(repo_path, ["fetch", "--prune"])
    if not fetch_ok:
        logs.append(f"  {E['ERROR']} \033[91mErreur de fetch : {fetch_output}\033[0m")
        return False, logs

    if _is_up_to_date(repo_path, target_branch):
        logs.append(
            f"  {E['SUCCESS']} \033[92mBranche \033[96m{target_branch}\033[92m déjà à jour.\033[0m"
        )
        return True, logs

    logs.append(
        f"  {E['INBOX']} \033[93mMises à jour distantes détectées sur \033[96m{target_branch}\033[0m..."
    )
    return _update_target_branch(repo_path, current_branch, target_branch, logs), logs


def sync_all(repos, workers, on_result):
    """
    Synchronise les dépôts en parallèle ; appelle on_result(ok, logs) à chaque fin.
    Retourne (succès, échecs, durée en secondes).
    """
    succeeded = 0
    failed = 0
    started = time.time()

    with ThreadPoolExecutor(max_workers=workers) as executor:
        futures = [executor.submit(sync_repo, repo) for repo in repos]
        for future in as_completed(futures):
            ok, logs = future.result()
            on_result(ok, logs)
            if ok:
                succeeded += 1
            else:
                failed += 1

    return succeeded, failed, time.time() - started

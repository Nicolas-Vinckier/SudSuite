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


def _is_up_to_date(chemin, branche_cible):
    """True si la branche cible locale est identique à origin/<branche>."""
    ok_local, rev_local = run_git_command(chemin, ["rev-parse", branche_cible])
    ok_remote, rev_remote = run_git_command(
        chemin, ["rev-parse", f"origin/{branche_cible}"]
    )
    return ok_local and ok_remote and rev_local == rev_remote


def _checkout_target(chemin, branche_courante, branche_cible, stash_tag, logs):
    """Bascule sur la branche cible. Retourne (succès, checkout_effectué)."""
    if branche_courante == branche_cible:
        return True, False

    logs.append(
        f"  {E['SHUFFLE']} Passage sur la branche \033[96m{branche_cible}\033[0m..."
    )
    co_ok, co_out = run_git_command(chemin, ["checkout", branche_cible])
    if not co_ok:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du checkout vers {branche_cible} : {co_out}\033[0m"
        )
        if stash_tag:
            pop_custom_stash(chemin, stash_tag)
        return False, False
    return True, True


def _pull_target(chemin, branche_cible, logs):
    logs.append(f"  {E['SYNC']} Synchronisation (git pull origin {branche_cible})...")
    pull_ok, pull_out = run_git_command(chemin, ["pull", "origin", branche_cible])
    if pull_ok:
        logs.append(
            f"  {E['SUCCESS']} \033[92mBranche \033[96m{branche_cible}\033[92m mise à jour avec succès.\033[0m"
        )
    else:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du pull de {branche_cible} : {pull_out}\033[0m"
        )
    return pull_ok


def _checkout_back(chemin, branche_courante, logs):
    logs.append(
        f"  {E['SHUFFLE']} Retour sur la branche initiale (\033[96m{branche_courante}\033[0m)..."
    )
    co_back_ok, co_back_out = run_git_command(chemin, ["checkout", branche_courante])
    if not co_back_ok:
        logs.append(
            f"  {E['WARN']}  \033[93mAvertissement lors du retour sur {branche_courante} : {co_back_out}\033[0m"
        )


def _restore_stash(chemin, stash_tag, logs):
    logs.append(f"  {E['OUTBOX']} \033[93mRestauration du stash {stash_tag}...\033[0m")
    pop_ok, pop_msg = pop_custom_stash(chemin, stash_tag)
    if pop_ok:
        logs.append(
            f"  {E['SUCCESS']} \033[92mModifications locales restaurées avec succès.\033[0m"
        )
    else:
        logs.append(
            f"  {E['WARN']}  \033[93mAvertissement lors du stash pop : {pop_msg}\033[0m"
        )


def _update_target_branch(chemin, branche_courante, branche_cible, logs):
    """Stash, checkout, pull, retour et restauration. Retourne le succès du pull."""
    stash_ok, stash_tag = push_custom_stash(chemin)
    if not stash_ok:
        logs.append(
            f"  {E['ERROR']} \033[91mErreur lors du stash des modifications locales.\033[0m"
        )
        return False

    if stash_tag:
        logs.append(
            f"  {E['BOX']} \033[93mModifications locales sauvegardées (Stash ID: {stash_tag})...\033[0m"
        )

    co_ok, checkout_effectue = _checkout_target(
        chemin, branche_courante, branche_cible, stash_tag, logs
    )
    if not co_ok:
        return False

    resultat_ok = _pull_target(chemin, branche_cible, logs)

    if checkout_effectue:
        _checkout_back(chemin, branche_courante, logs)
    if stash_tag:
        _restore_stash(chemin, stash_tag, logs)
    return resultat_ok


def sync_repo(d):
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
    chemin = d["chemin"]
    logs.append(f"\n{E['FOLDER']} \033[1mTraitement de : {chemin}\033[0m")

    if not is_git_repo(chemin):
        logs.append(
            f"  {E['ERROR']} \033[91mErreur : Dossier non-Git ou inexistant.\033[0m"
        )
        return False, logs

    branche_courante = detect_current_branch(chemin)
    branche_cible = d.get("branche") or detect_repo_branch(chemin)
    logs.append(
        f"  {E['TARGET']} Branche de travail : \033[96m{branche_courante}\033[0m | Branche cible : \033[96m{branche_cible}\033[0m"
    )

    logs.append(
        f"  {E['HOURGLASS']} Récupération de l'état distant (git fetch --prune)..."
    )
    f_succes, f_out = run_git_command(chemin, ["fetch", "--prune"])
    if not f_succes:
        logs.append(f"  {E['ERROR']} \033[91mErreur de fetch : {f_out}\033[0m")
        return False, logs

    if _is_up_to_date(chemin, branche_cible):
        logs.append(
            f"  {E['SUCCESS']} \033[92mBranche \033[96m{branche_cible}\033[92m déjà à jour.\033[0m"
        )
        return True, logs

    logs.append(
        f"  {E['INBOX']} \033[93mMises à jour distantes détectées sur \033[96m{branche_cible}\033[0m..."
    )
    return _update_target_branch(chemin, branche_courante, branche_cible, logs), logs


def sync_all(depots, workers, on_result):
    """
    Synchronise les dépôts en parallèle ; appelle on_result(ok, logs) à chaque fin.
    Retourne (succès, échecs, durée en secondes).
    """
    succes = 0
    echecs = 0
    debut = time.time()

    with ThreadPoolExecutor(max_workers=workers) as executor:
        futures = {executor.submit(sync_repo, d): d for d in depots}
        for future in as_completed(futures):
            ok, logs = future.result()
            on_result(ok, logs)
            if ok:
                succes += 1
            else:
                echecs += 1

    return succes, echecs, time.time() - debut

import os
import sys
import threading
import time

from SudCore.console import ask_path, safe_print

from .git_sync.config import load_config, save_config
from .git_sync.emojis import E, refresh_emojis
from .git_sync.git import detect_repo_branch, is_git_repo
from .git_sync.repos import add_or_update_repo, scan_parent_folder
from .git_sync.sync import sync_all

# Verrou global pour l'affichage (évite l'entrelacement entre threads)
_print_lock = threading.Lock()

_TABLE_BORDER_TOP = "┌────┬──────────────────────────────────────────────────┬────────────────────┐"
_TABLE_HEADER = "│ ID │ Dossier / Chemin                                 │ Branche            │"
_TABLE_BORDER_MID = "├────┼──────────────────────────────────────────────────┼────────────────────┤"
_TABLE_BORDER_BOTTOM = "└────┴──────────────────────────────────────────────────┴────────────────────┘"


def print_banner():
    safe_print(
        r"""
 ____            _  ____ _ _   ____                   
/ ___| _   _  __| |/ ___(_) |_/ ___| _   _ _ __   ___ 
\___ \| | | |/ _` | |  _| | __\___ \| | | | '_ \ / __|
 ___) | |_| | (_| | |_| | | |_ ___) | |_| | | | | (__ 
|____/ \__,_|\__,_|\____|_|\__|____/ \__, |_| |_|\___|
                                     |___/            
    """
    )


def _format_path_cell(chemin):
    return "..." + chemin[-45:] if len(chemin) > 48 else chemin


def _format_branch_cell(depot):
    """Cellule de branche (18 caractères visibles) avec couleurs ANSI."""
    branche_config = depot.get("branche")
    if branche_config:
        visible_text = branche_config
        if len(visible_text) > 18:
            visible_text = visible_text[:15] + "..."
        padding = " " * (18 - len(visible_text))
        return f"\033[96m{visible_text}\033[0m{padding}"

    branche_detectee = detect_repo_branch(depot["chemin"])
    visible_text = f"{branche_detectee} (auto)"
    if len(visible_text) > 18:
        max_b_len = 18 - 7
        if max_b_len > 3:
            branche_detectee = branche_detectee[: max_b_len - 3] + "..."
        else:
            branche_detectee = branche_detectee[:max_b_len]
        visible_text = f"{branche_detectee} (auto)"
    padding = " " * (18 - len(visible_text))
    return f"\033[96m{branche_detectee}\033[90m (auto)\033[0m{padding}"


def _print_repo_table(depots):
    safe_print(f"\033[96m{_TABLE_BORDER_TOP}")
    safe_print(_TABLE_HEADER)
    safe_print(f"{_TABLE_BORDER_MID}\033[0m")
    for i, d in enumerate(depots, 1):
        display_path = _format_path_cell(d["chemin"])
        display_branche = _format_branch_cell(d)
        safe_print(
            f"\033[96m│\033[0m {i:<2} \033[96m│\033[0m {display_path:<48} \033[96m│\033[0m {display_branche} \033[96m│\033[0m"
        )
    safe_print(f"\033[96m{_TABLE_BORDER_BOTTOM}\033[0m")


def _print_settings(config):
    safe_print(
        f"{E['STOPWATCH']}  Intervalle actuel : \033[93m{config.get('intervalle', 60)} secondes\033[0m"
    )
    safe_print(
        f"{E['LIGHTNING']} Parallélisme actuel : \033[93m{config.get('parallelisme', 5)} thread(s) simultané(s)\033[0m"
    )
    status_emojis = (
        "\033[92mActivés\033[0m"
        if config.get("use_emojis")
        else "\033[91mDésactivés (Mode Texte)\033[0m"
    )
    safe_print(f"{E['SHUFFLE']} Émojis : {status_emojis}")


def _print_config_menu(config):
    safe_print(f"\n\033[93m--- {E['GEAR']}  Configuration des dépôts ---\033[0m")
    depots = config.get("depots", [])
    if not depots:
        safe_print(f"{E['FOLDER']} Aucun dépôt configuré pour le moment.")
    else:
        _print_repo_table(depots)
        _print_settings(config)

    safe_print("\nOptions :")
    safe_print(f"1. {E['PLUS']} Ajouter un dossier")
    safe_print(f"2. {E['MINUS']} Supprimer un dossier")
    safe_print(f"3. {E['SEARCH']} Scan de dossier parent")
    safe_print(f"4. {E['PENCIL']}  Modifier la branche d'un dossier")
    safe_print(f"5. {E['STOPWATCH']}  Modifier l'intervalle de sync (Mode Continu)")
    safe_print(f"6. {E['LIGHTNING']} Modifier le nombre de dépôts en parallèle")
    safe_print(f"7. {E['SHUFFLE']} Basculer Émojis / Texte seul")
    safe_print(f"0. {E['RETURN']} Retour au menu principal")


def _ask_repo_index(depots, action):
    """Demande un numéro de dépôt ; retourne l'index, ou None si annulé ou invalide."""
    try:
        entree = input(
            f"Numéro du dépôt à {action} (1-{len(depots)}, 0 pour annuler) : "
        ).strip()
        if entree == "0":
            return None
        idx = int(entree) - 1
    except ValueError:
        safe_print(f"{E['ERROR']} \033[91mEntrée invalide.\033[0m")
        return None
    if not 0 <= idx < len(depots):
        safe_print(f"{E['ERROR']} \033[91mNuméro invalide.\033[0m")
        return None
    return idx


def _ask_int(prompt):
    """Demande un entier ; retourne None si annulé (0) ou invalide."""
    try:
        entree = input(prompt).strip()
        if entree == "0":
            return None
        return int(entree)
    except ValueError:
        safe_print(
            f"{E['ERROR']} \033[91mEntrée invalide, veuillez saisir un nombre entier.\033[0m"
        )
        return None


def _menu_add_repo(config):
    depots = config["depots"]
    chemin = ask_path("Chemin absolu ou relatif du dépôt git")
    if not chemin:
        return

    chemin_abs = os.path.abspath(chemin)
    if not os.path.exists(chemin_abs):
        safe_print(f"{E['ERROR']} \033[91mCe chemin n'existe pas.\033[0m")
        return
    if not is_git_repo(chemin_abs):
        safe_print(
            f"{E['WARN']}  \033[93mCe dossier ne semble pas être un dépôt git valide (aucun dossier .git trouvé).\033[0m\nVoulez-vous tout de même l'ajouter ? (o/n)"
        )
        if input("-> ").strip().lower() != "o":
            return

    branche = input("Branche cible (laissez vide pour auto-détection) : ").strip()

    if add_or_update_repo(depots, chemin_abs, branche):
        safe_print(
            f"{E['WARN']}  \033[93mCe chemin est déjà configuré, modification de la branche...\033[0m"
        )

    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mDépôt configuré avec succès.\033[0m")


def _menu_remove_repo(config):
    depots = config["depots"]
    if not depots:
        safe_print(f"{E['WARN']}  \033[93mAucun dépôt à supprimer.\033[0m")
        return
    idx = _ask_repo_index(depots, "supprimer")
    if idx is None:
        return
    supprime = depots.pop(idx)
    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mDépôt supprimé : {supprime['chemin']}\033[0m")


def _menu_scan_parent(config):
    parent = ask_path("Dossier parent à scanner (ex: C:/Dev/Projets)")
    if not parent:
        return

    parent_abs = os.path.abspath(parent)
    if not os.path.isdir(parent_abs):
        safe_print(
            f"{E['ERROR']} \033[91mLe chemin spécifié n'est pas un dossier valide.\033[0m"
        )
        return

    safe_print(f"{E['HOURGLASS']} Scan de {parent_abs} en cours...")
    try:
        depots, trouves, ajoutes, enleves = scan_parent_folder(
            config["depots"], parent_abs
        )
        config["depots"] = depots
        if ajoutes > 0 or enleves > 0:
            save_config(config)

        safe_print(f"{E['SUCCESS']} \033[92mScan terminé !\033[0m")
        safe_print(f"   {E['SEARCH']} Dépôts Git détectés : {trouves}")
        safe_print(f"   {E['PLUS']} Nouveaux dépôts ajoutés : {ajoutes}")
        safe_print(f"   {E['MINUS']} Dépôts retirés (non trouvés) : {enleves}")
    except Exception as e:
        safe_print(f"{E['ERROR']} \033[91mErreur lors du scan : {e}\033[0m")


def _menu_edit_branch(config):
    depots = config["depots"]
    if not depots:
        safe_print(f"{E['WARN']}  \033[93mAucun dépôt à modifier.\033[0m")
        return
    idx = _ask_repo_index(depots, "modifier")
    if idx is None:
        return
    nouvelle_branche = input(
        "Nouvelle branche cible (laissez vide pour auto-détection) : "
    ).strip()
    depots[idx]["branche"] = nouvelle_branche
    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mBranche mise à jour.\033[0m")


def _menu_set_interval(config):
    nouveau_temps = _ask_int(
        "Entrez le nouvel intervalle en secondes (min 10, 0 pour annuler) : "
    )
    if nouveau_temps is None:
        return
    if nouveau_temps < 10:
        safe_print(
            f"{E['WARN']}  \033[93mIntervalle trop court (min 10s pour éviter le spam).\033[0m"
        )
        nouveau_temps = 10
    config["intervalle"] = nouveau_temps
    save_config(config)
    safe_print(
        f"{E['SUCCESS']} \033[92mIntervalle mis à jour à {nouveau_temps}s.\033[0m"
    )


def _menu_set_parallelism(config):
    val = _ask_int(
        "Nombre de dépôts à traiter en parallèle (1 = séquentiel, défaut 5, 0 pour annuler) : "
    )
    if val is None:
        return
    if val < 1:
        safe_print(f"{E['WARN']}  \033[93mValeur trop basse, minimum 1.\033[0m")
        val = 1
    config["parallelisme"] = val
    save_config(config)
    safe_print(
        f"{E['SUCCESS']} \033[92mParallélisme mis à jour à {val} thread(s).\033[0m"
    )


def _menu_toggle_emojis(config):
    config["use_emojis"] = not config.get("use_emojis", True)
    save_config(config)
    refresh_emojis(config["use_emojis"])
    safe_print(
        f"{E['SUCCESS']} Mode {'Émojis' if config['use_emojis'] else 'Texte'} activé."
    )


_CONFIG_ACTIONS = {
    "1": _menu_add_repo,
    "2": _menu_remove_repo,
    "3": _menu_scan_parent,
    "4": _menu_edit_branch,
    "5": _menu_set_interval,
    "6": _menu_set_parallelism,
    "7": _menu_toggle_emojis,
}


def configure_repos():
    config = load_config()
    while True:
        _print_config_menu(config)
        choix = input(f"\n{E['POINTER']} Votre choix (0-7) : ").strip()

        if choix == "0":
            break
        action = _CONFIG_ACTIONS.get(choix)
        if action is None:
            safe_print(f"{E['ERROR']} \033[91mOption invalide.\033[0m")
        else:
            action(config)


def _print_locked(ok, logs):
    # Impression atomique : tous les logs du dépôt d'un seul coup
    with _print_lock:
        for ligne in logs:
            safe_print(ligne)


def run_sync():
    config = load_config()
    depots = config.get("depots", [])

    if not depots:
        safe_print(
            f"\n{E['WARN']}  \033[93mAucun dépôt configuré. Veuillez configure des dépôts dans le menu 2.\033[0m"
        )
        return

    parallelisme = config.get("parallelisme", 5)
    workers = min(parallelisme, len(depots))

    safe_print(
        f"\n\033[94m{E['ROCKET']} Lancement de la synchronisation (GitSync) — {workers} thread(s) en parallèle...\033[0m"
    )

    succes, echecs, duree = sync_all(depots, workers, _print_locked)

    safe_print("\n" + "=" * 45)
    safe_print(f"{E['CHART']} \033[1mBilan final de la GitSync :\033[0m")
    safe_print(
        f"  {E['SUCCESS']} \033[92mDépôts à jour ou mis à jour : {succes}\033[0m"
    )
    safe_print(f"  {E['ERROR']} \033[91mDépôts en échec ou ignorés  : {echecs}\033[0m")
    safe_print(f"  {E['STOPWATCH']}  Durée totale : \033[93m{duree:.1f}s\033[0m")
    safe_print("=" * 45)


def run_continuous_sync():
    config = load_config()
    depots = config.get("depots", [])

    if not depots:
        safe_print(
            f"\n{E['WARN']}  \033[93mAucun dépôt configuré. Veuillez configure des dépôts dans le menu 3.\033[0m"
        )
        return

    intervalle = config.get("intervalle", 60)
    safe_print(
        f"\n\033[94m{E['SYNC']} Mode de synchronisation continue activé (intervalle : {intervalle}s).\033[0m"
    )
    safe_print("\033[93mAppuyez sur Ctrl+C pour arrêter et quitter.\033[0m\n")

    # Ctrl+C remonte au main, qui ferme le programme.
    iteration = 1
    while True:
        safe_print(f"\n\033[95m--- {E['SYNC']} Itération n°{iteration} ---\033[0m")
        run_sync()
        safe_print(
            f"\n\033[90m[Attente de {intervalle} secondes avant la prochaine vérification...]\033[0m"
        )
        time.sleep(intervalle)
        iteration += 1


def _print_main_menu(config):
    intervalle = config.get("intervalle", 60)
    parallelisme = config.get("parallelisme", 5)
    safe_print(f"\n\033[95m--- {E['COMPASS']} Menu Principal ---\033[0m")
    safe_print(f"1. {E['ROCKET']} Lancement unique")
    safe_print(f"2. {E['SYNC']} Lancement continu ({intervalle}s)")
    safe_print(f"3. {E['GEAR']}  Configurer les dossiers à vérifier")
    safe_print(f"0. {E['DOOR']} Quitter")
    safe_print(f"\n\033[90m[Parallélisme : {parallelisme} thread(s)]\033[0m")


def main():
    # Activer les codes ANSI sur Windows
    if os.name == "nt":
        os.system("color")

    print_banner()

    while True:
        try:
            _print_main_menu(load_config())
            choix = input(f"\n{E['POINTER']} Votre choix (0-3) : ").strip()

            if choix == "1":
                run_sync()
            elif choix == "2":
                run_continuous_sync()
            elif choix == "3":
                configure_repos()
            elif choix == "0":
                safe_print(
                    f"\n{E['BYE']} \033[96mMerci d'avoir utilisé SudGit Sync. À bientôt !\033[0m\n"
                )
                break
            else:
                safe_print(
                    f"{E['ERROR']} \033[91mChoix invalide, veuillez réessayer.\033[0m"
                )

        except KeyboardInterrupt:
            safe_print(
                f"\n\n{E['WARN']}  \033[93mInterruption détectée (Ctrl+C). Fermeture de SudGit Sync.\033[0m\n"
            )
            sys.exit(0)
        except Exception as e:
            safe_print(
                f"\n{E['ERROR']} \033[91mUne erreur inattendue s'est produite : {e}\033[0m\n"
            )


if __name__ == "__main__":
    main()

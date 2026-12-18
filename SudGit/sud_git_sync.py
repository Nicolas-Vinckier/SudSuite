import os
import sys
import time

from SudCore.console import ask_path, safe_print, print_banner, run_cli

from .git_sync.config import load_config, save_config
from .git_sync.emojis import E, refresh_emojis
from .git_sync.git import detect_repo_branch, is_git_repo
from .git_sync.repos import add_or_update_repo, scan_parent_folder
from .git_sync.sync import sync_all

_TABLE_BORDER_TOP = "┌────┬──────────────────────────────────────────────────┬────────────────────┐"
_TABLE_HEADER = "│ ID │ Dossier / Chemin                                 │ Branche            │"
_TABLE_BORDER_MID = "├────┼──────────────────────────────────────────────────┼────────────────────┤"
_TABLE_BORDER_BOTTOM = "└────┴──────────────────────────────────────────────────┴────────────────────┘"


def _format_path_cell(repo_path):
    return "..." + repo_path[-45:] if len(repo_path) > 48 else repo_path


def _format_branch_cell(repo):
    """Cellule de branche (18 caractères visibles) avec couleurs ANSI."""
    configured_branch = repo.get("branche")
    suffix = "" if configured_branch else " (auto)"
    branch = configured_branch or detect_repo_branch(repo["chemin"])
    max_length = 18 - len(suffix)
    if len(branch) > max_length:
        branch = branch[:max_length - 3] + "..."
    padding = " " * (max_length - len(branch))
    colored_suffix = f"\033[90m{suffix}" if suffix else ""
    return f"\033[96m{branch}{colored_suffix}\033[0m{padding}"


def _print_repo_table(repos):
    safe_print(f"\033[96m{_TABLE_BORDER_TOP}")
    safe_print(_TABLE_HEADER)
    safe_print(f"{_TABLE_BORDER_MID}\033[0m")
    for i, repo in enumerate(repos, 1):
        display_path = _format_path_cell(repo["chemin"])
        display_branch = _format_branch_cell(repo)
        safe_print(
            f"\033[96m│\033[0m {i:<2} \033[96m│\033[0m {display_path:<48} \033[96m│\033[0m {display_branch} \033[96m│\033[0m"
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
    repos = config.get("depots", [])
    if not repos:
        safe_print(f"{E['FOLDER']} Aucun dépôt configuré pour le moment.")
    else:
        _print_repo_table(repos)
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


def _ask_repo_index(repos, action):
    """Demande un numéro de dépôt ; retourne l'index, ou None si annulé ou invalide."""
    try:
        answer = input(
            f"Numéro du dépôt à {action} (1-{len(repos)}, 0 pour annuler) : "
        ).strip()
        if answer == "0":
            return None
        index = int(answer) - 1
    except ValueError:
        safe_print(f"{E['ERROR']} \033[91mEntrée invalide.\033[0m")
        return None
    if not 0 <= index < len(repos):
        safe_print(f"{E['ERROR']} \033[91mNuméro invalide.\033[0m")
        return None
    return index


def _ask_int(prompt):
    """Demande un entier ; retourne None si annulé (0) ou invalide."""
    try:
        answer = input(prompt).strip()
        if answer == "0":
            return None
        return int(answer)
    except ValueError:
        safe_print(
            f"{E['ERROR']} \033[91mEntrée invalide, veuillez saisir un nombre entier.\033[0m"
        )
        return None


def _menu_add_repo(config):
    repos = config["depots"]
    repo_path = ask_path("Chemin absolu ou relatif du dépôt git")
    if not repo_path:
        return

    absolute_path = os.path.abspath(repo_path)
    if not os.path.exists(absolute_path):
        safe_print(f"{E['ERROR']} \033[91mCe chemin n'existe pas.\033[0m")
        return
    if not is_git_repo(absolute_path):
        safe_print(
            f"{E['WARN']}  \033[93mCe dossier ne semble pas être un dépôt git valide (aucun dossier .git trouvé).\033[0m\nVoulez-vous tout de même l'ajouter ? (o/n)"
        )
        if input("-> ").strip().lower() != "o":
            return

    branch = input("Branche cible (laissez vide pour auto-détection) : ").strip()

    if add_or_update_repo(repos, absolute_path, branch):
        safe_print(
            f"{E['WARN']}  \033[93mCe chemin est déjà configuré, modification de la branche...\033[0m"
        )

    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mDépôt configuré avec succès.\033[0m")


def _menu_remove_repo(config):
    repos = config["depots"]
    if not repos:
        safe_print(f"{E['WARN']}  \033[93mAucun dépôt à supprimer.\033[0m")
        return
    index = _ask_repo_index(repos, "supprimer")
    if index is None:
        return
    removed_repo = repos.pop(index)
    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mDépôt supprimé : {removed_repo['chemin']}\033[0m")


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
        repos, found, added, removed = scan_parent_folder(
            config["depots"], parent_abs
        )
        config["depots"] = repos
        if added > 0 or removed > 0:
            save_config(config)

        safe_print(f"{E['SUCCESS']} \033[92mScan terminé !\033[0m")
        safe_print(f"   {E['SEARCH']} Dépôts Git détectés : {found}")
        safe_print(f"   {E['PLUS']} Nouveaux dépôts ajoutés : {added}")
        safe_print(f"   {E['MINUS']} Dépôts retirés (non trouvés) : {removed}")
    except Exception as e:
        safe_print(f"{E['ERROR']} \033[91mErreur lors du scan : {e}\033[0m")


def _menu_edit_branch(config):
    repos = config["depots"]
    if not repos:
        safe_print(f"{E['WARN']}  \033[93mAucun dépôt à modifier.\033[0m")
        return
    index = _ask_repo_index(repos, "modifier")
    if index is None:
        return
    new_branch = input(
        "Nouvelle branche cible (laissez vide pour auto-détection) : "
    ).strip()
    repos[index]["branche"] = new_branch
    save_config(config)
    safe_print(f"{E['SUCCESS']} \033[92mBranche mise à jour.\033[0m")


def _menu_set_interval(config):
    new_interval = _ask_int(
        "Entrez le nouvel intervalle en secondes (min 10, 0 pour annuler) : "
    )
    if new_interval is None:
        return
    if new_interval < 10:
        safe_print(
            f"{E['WARN']}  \033[93mIntervalle trop court (min 10s pour éviter le spam).\033[0m"
        )
        new_interval = 10
    config["intervalle"] = new_interval
    save_config(config)
    safe_print(
        f"{E['SUCCESS']} \033[92mIntervalle mis à jour à {new_interval}s.\033[0m"
    )


def _menu_set_parallelism(config):
    workers = _ask_int(
        "Nombre de dépôts à traiter en parallèle (1 = séquentiel, défaut 5, 0 pour annuler) : "
    )
    if workers is None:
        return
    if workers < 1:
        safe_print(f"{E['WARN']}  \033[93mValeur trop basse, minimum 1.\033[0m")
        workers = 1
    config["parallelisme"] = workers
    save_config(config)
    safe_print(
        f"{E['SUCCESS']} \033[92mParallélisme mis à jour à {workers} thread(s).\033[0m"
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
        choice = input(f"\n{E['POINTER']} Votre choix (0-7) : ").strip()

        if choice == "0":
            break
        action = _CONFIG_ACTIONS.get(choice)
        if action is None:
            safe_print(f"{E['ERROR']} \033[91mOption invalide.\033[0m")
        else:
            action(config)


def _print_repo_logs(_ok, logs):
    """Affiche les messages d'un dépôt depuis le thread qui collecte les résultats."""
    for line in logs:
        safe_print(line)


def run_sync():
    config = load_config()
    repos = config.get("depots", [])

    if not repos:
        safe_print(
            f"\n{E['WARN']}  \033[93mAucun dépôt configuré. Veuillez configure des dépôts dans le menu 2.\033[0m"
        )
        return

    parallelism = config.get("parallelisme", 5)
    workers = min(parallelism, len(repos))

    safe_print(
        f"\n\033[94m{E['ROCKET']} Lancement de la synchronisation (GitSync) — {workers} thread(s) en parallèle...\033[0m"
    )

    succeeded, failed, elapsed = sync_all(repos, workers, _print_repo_logs)

    safe_print("\n" + "=" * 45)
    safe_print(f"{E['CHART']} \033[1mBilan final de la GitSync :\033[0m")
    safe_print(
        f"  {E['SUCCESS']} \033[92mDépôts à jour ou mis à jour : {succeeded}\033[0m"
    )
    safe_print(f"  {E['ERROR']} \033[91mDépôts en échec ou ignorés  : {failed}\033[0m")
    safe_print(f"  {E['STOPWATCH']}  Durée totale : \033[93m{elapsed:.1f}s\033[0m")
    safe_print("=" * 45)


def run_continuous_sync():
    config = load_config()
    repos = config.get("depots", [])

    if not repos:
        safe_print(
            f"\n{E['WARN']}  \033[93mAucun dépôt configuré. Veuillez configure des dépôts dans le menu 3.\033[0m"
        )
        return

    interval = config.get("intervalle", 60)
    safe_print(
        f"\n\033[94m{E['SYNC']} Mode de synchronisation continue activé (intervalle : {interval}s).\033[0m"
    )
    safe_print("\033[93mAppuyez sur Ctrl+C pour arrêter et quitter.\033[0m\n")

    # Ctrl+C remonte au main, qui ferme le programme.
    iteration = 1
    while True:
        safe_print(f"\n\033[95m--- {E['SYNC']} Itération n°{iteration} ---\033[0m")
        run_sync()
        safe_print(
            f"\n\033[90m[Attente de {interval} secondes avant la prochaine vérification...]\033[0m"
        )
        time.sleep(interval)
        iteration += 1


def _print_main_menu(config):
    interval = config.get("intervalle", 60)
    parallelism = config.get("parallelisme", 5)
    safe_print(f"\n\033[95m--- {E['COMPASS']} Menu Principal ---\033[0m")
    safe_print(f"1. {E['ROCKET']} Lancement unique")
    safe_print(f"2. {E['SYNC']} Lancement continu ({interval}s)")
    safe_print(f"3. {E['GEAR']}  Configurer les dossiers à vérifier")
    safe_print(f"0. {E['DOOR']} Quitter")
    safe_print(f"\n\033[90m[Parallélisme : {parallelism} thread(s)]\033[0m")


def main():
    # Activer les codes ANSI sur Windows
    if os.name == "nt":
        os.system("color")

    print_banner("SudGitSync")

    while True:
        try:
            _print_main_menu(load_config())
            choice = input(f"\n{E['POINTER']} Votre choix (0-3) : ").strip()

            if choice == "1":
                run_sync()
            elif choice == "2":
                run_continuous_sync()
            elif choice == "3":
                configure_repos()
            elif choice == "0":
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
        except EOFError:
            raise
        except Exception as e:
            safe_print(
                f"\n{E['ERROR']} \033[91mUne erreur inattendue s'est produite : {e}\033[0m\n"
            )


if __name__ == "__main__":
    sys.exit(run_cli(main))

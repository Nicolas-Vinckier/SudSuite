"""Gestion de la liste des dépôts configurés."""

import os

from .git import is_git_repo


def add_or_update_repo(repos, absolute_path, branch):
    """Ajoute un dépôt, ou met à jour sa branche s'il existe déjà. Retourne True si déjà présent."""
    for repo in repos:
        if repo["chemin"] == absolute_path:
            repo["branche"] = branch
            return True
    repos.append({"chemin": absolute_path, "branche": branch})
    return False


def find_git_subfolders(parent_abs):
    """Liste les sous-dossiers directs de parent_abs qui sont des dépôts git."""
    found = []
    for item in os.listdir(parent_abs):
        item_path = os.path.abspath(os.path.join(parent_abs, item))
        if is_git_repo(item_path):
            found.append(item_path)
    return found


def scan_parent_folder(repos, parent_abs):
    """
    Synchronise la liste des dépôts avec les dépôts git présents sous parent_abs.
    Retourne (nouvelle_liste, trouvés, ajoutés, retirés).
    """
    parent_norm = os.path.normcase(parent_abs)
    found_paths = find_git_subfolders(parent_abs)
    found_normalized = {os.path.normcase(p) for p in found_paths}

    existing_norm = {os.path.normcase(os.path.abspath(repo["chemin"])) for repo in repos}
    added = 0
    for item_path in found_paths:
        if os.path.normcase(item_path) not in existing_norm:
            repos.append({"chemin": item_path, "branche": ""})
            added += 1

    remaining_repos = []
    removed = 0
    for repo in repos:
        repo_absolute = os.path.abspath(repo["chemin"])
        if os.path.normcase(os.path.dirname(repo_absolute)) == parent_norm and (
            os.path.normcase(repo_absolute) not in found_normalized
        ):
            removed += 1
        else:
            remaining_repos.append(repo)

    return remaining_repos, len(found_paths), added, removed

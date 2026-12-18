"""Gestion de la liste des dépôts configurés."""

import os

from .git import is_git_repo


def add_or_update_repo(depots, chemin_abs, branche):
    """Ajoute un dépôt, ou met à jour sa branche s'il existe déjà. Retourne True si déjà présent."""
    for d in depots:
        if d["chemin"] == chemin_abs:
            d["branche"] = branche
            return True
    depots.append({"chemin": chemin_abs, "branche": branche})
    return False


def find_git_subfolders(parent_abs):
    """Liste les sous-dossiers directs de parent_abs qui sont des dépôts git."""
    found = []
    for item in os.listdir(parent_abs):
        item_path = os.path.abspath(os.path.join(parent_abs, item))
        if os.path.isdir(item_path) and is_git_repo(item_path):
            found.append(item_path)
    return found


def scan_parent_folder(depots, parent_abs):
    """
    Synchronise la liste des dépôts avec les dépôts git présents sous parent_abs.
    Retourne (nouvelle_liste, trouvés, ajoutés, retirés).
    """
    parent_norm = os.path.normcase(parent_abs)
    presents = find_git_subfolders(parent_abs)
    presents_norm = {os.path.normcase(p) for p in presents}

    existing_norm = {os.path.normcase(os.path.abspath(d["chemin"])) for d in depots}
    ajoutes = 0
    for item_path in presents:
        if os.path.normcase(item_path) not in existing_norm:
            depots.append({"chemin": item_path, "branche": ""})
            ajoutes += 1

    nouveaux = []
    enleves = 0
    for d in depots:
        d_abs = os.path.abspath(d["chemin"])
        if os.path.normcase(os.path.dirname(d_abs)) == parent_norm and (
            os.path.normcase(d_abs) not in presents_norm
        ):
            enleves += 1
        else:
            nouveaux.append(d)

    return nouveaux, len(presents), ajoutes, enleves

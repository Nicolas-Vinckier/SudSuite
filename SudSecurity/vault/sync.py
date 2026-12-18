"""Logique de Sud Vault Sync : parcours, état et passes de synchronisation.

Ce module ne contient aucun affichage : les événements sont transmis à un
rappel ``report(event, rel_path, error=None)`` fourni par l'appelant.
"""

from __future__ import annotations

import os
from collections.abc import Callable, Iterator

from SudCore.files import atomic_write_json, read_json

from .crypto import VaultError, decrypt_file, encrypt_file

STATE_FILE = ".sudvault_state.json"
EXTENSION = ".sud"
IGNORED_DIRS = {".git", "node_modules", "__pycache__"}

DELETE_LOCAL = "delete_local"
DELETE_CLOUD = "delete_cloud"
ADD_ENCRYPTED = "add_encrypted"
ADD_DECRYPTED = "add_decrypted"
UPDATE_ENCRYPTED = "update_encrypted"
UPDATE_DECRYPTED = "update_decrypted"
SYNC_ERROR = "sync_error"

Report = Callable[..., None]


def is_temporary(filename: str) -> bool:
    """Fichiers temporaires des écritures atomiques, à ne jamais synchroniser."""
    return filename.startswith(".") and filename.endswith(".tmp")


def _walk_files(root: str, *, encrypted: bool) -> Iterator[tuple[str, str]]:
    """Produit les chemins relatifs et complets des fichiers à traiter."""
    for current, directories, filenames in os.walk(root):
        directories[:] = [name for name in directories if name not in IGNORED_DIRS]
        for filename in filenames:
            if is_temporary(filename):
                continue
            if encrypted:
                if not filename.endswith(EXTENSION):
                    continue
            elif filename == STATE_FILE:
                continue
            full_path = os.path.join(current, filename)
            yield os.path.relpath(full_path, root), full_path


# --- Chiffrement / déchiffrement de dossiers complets ---


def iter_encrypt_jobs(local_dir: str, cloud_dir: str) -> Iterator[tuple[str, str, str]]:
    """Produit (chemin relatif affiché, source claire, destination chiffrée)."""
    for rel_path, src_path in _walk_files(local_dir, encrypted=False):
        yield rel_path, src_path, os.path.join(cloud_dir, rel_path + EXTENSION)


def iter_decrypt_jobs(cloud_dir: str, local_dir: str) -> Iterator[tuple[str, str, str]]:
    """Produit (chemin relatif chiffré affiché, source chiffrée, destination claire)."""
    for rel_path_with_ext, src_path in _walk_files(cloud_dir, encrypted=True):
        dst_path = os.path.join(local_dir, rel_path_with_ext[: -len(EXTENSION)])
        yield rel_path_with_ext, src_path, dst_path


def run_jobs(action, fernet, jobs, on_start, on_error) -> tuple[int, int]:
    """Exécute ``action(fernet, src, dst)`` pour chaque tâche ; retourne (nombre, taille)."""
    files_processed = 0
    total_size = 0
    for rel_path, src_path, dst_path in jobs:
        on_start(rel_path)
        try:
            size = action(fernet, src_path, dst_path)
        except (OSError, VaultError) as e:
            on_error(e)
            continue
        files_processed += 1
        total_size += size
    return files_processed, total_size


def encrypt_tree(fernet, local_dir, cloud_dir, on_start, on_error) -> tuple[int, int]:
    return run_jobs(encrypt_file, fernet, iter_encrypt_jobs(local_dir, cloud_dir), on_start, on_error)


def decrypt_tree(fernet, cloud_dir, local_dir, on_start, on_error) -> tuple[int, int]:
    return run_jobs(decrypt_file, fernet, iter_decrypt_jobs(cloud_dir, local_dir), on_start, on_error)


# --- État de synchronisation ---


def get_state_path(local_dir: str) -> str:
    return os.path.join(local_dir, STATE_FILE)


def load_state(local_dir: str) -> dict:
    state = read_json(get_state_path(local_dir), {})
    return state if isinstance(state, dict) else {}


def save_state(local_dir: str, state: dict) -> None:
    atomic_write_json(get_state_path(local_dir), state)


# --- Synchronisation bidirectionnelle ---


def scan_local_files(local_dir: str) -> dict[str, float]:
    """Fichiers clairs : chemin relatif (``/``) -> date de modification."""
    if not os.path.exists(local_dir):
        return {}
    return {
        rel_path.replace("\\", "/"): os.path.getmtime(full_path)
        for rel_path, full_path in _walk_files(local_dir, encrypted=False)
    }


def scan_cloud_files(cloud_dir: str) -> dict[str, float]:
    """Fichiers chiffrés : chemin relatif clair (``/``) -> date de modification."""
    if not os.path.exists(cloud_dir):
        return {}
    return {
        rel_path[: -len(EXTENSION)].replace("\\", "/"): os.path.getmtime(full_path)
        for rel_path, full_path in _walk_files(cloud_dir, encrypted=True)
    }


def _record(state, rel_path, local_target, cloud_target) -> None:
    state[rel_path] = {
        "local_mtime": os.path.getmtime(local_target),
        "cloud_mtime": os.path.getmtime(cloud_target),
    }


def _sync_one_side(fernet, rel_path, local_target, cloud_target, state, report, *, is_local) -> bool:
    """Propage la suppression d'une copie connue ou transfère le nouveau fichier."""
    if is_local:
        source, destination = local_target, cloud_target
        missing_key = "cloud_mtime"
        delete_event, add_event = DELETE_LOCAL, ADD_ENCRYPTED
        transfer = encrypt_file
    else:
        source, destination = cloud_target, local_target
        missing_key = "local_mtime"
        delete_event, add_event = DELETE_CLOUD, ADD_DECRYPTED
        transfer = decrypt_file

    if state.get(rel_path, {}).get(missing_key) is not None:
        report(delete_event, rel_path)
        os.remove(source)
        state.pop(rel_path, None)
        return True
    report(add_event, rel_path)
    transfer(fernet, source, destination)
    _record(state, rel_path, local_target, cloud_target)
    return True


def _sync_both(fernet, rel_path, local_mtime, cloud_mtime, local_target, cloud_target, state, report) -> bool:
    known = state.get(rel_path, {})
    known_local_mtime = known.get("local_mtime")
    known_cloud_mtime = known.get("cloud_mtime")
    if known_local_mtime and local_mtime > known_local_mtime:
        report(UPDATE_ENCRYPTED, rel_path)
        encrypt_file(fernet, local_target, cloud_target)
    elif known_cloud_mtime and cloud_mtime > known_cloud_mtime:
        report(UPDATE_DECRYPTED, rel_path)
        decrypt_file(fernet, cloud_target, local_target)
    elif rel_path not in state:
        state[rel_path] = {"local_mtime": local_mtime, "cloud_mtime": cloud_mtime}
        return True
    else:
        return False
    _record(state, rel_path, local_target, cloud_target)
    return True


def _sync_path(fernet, rel_path, local_mtime, cloud_mtime, local_dir, cloud_dir, state, report) -> bool:
    native_path = os.path.normpath(rel_path)
    local_target = os.path.join(local_dir, native_path)
    cloud_target = os.path.join(cloud_dir, native_path + EXTENSION)
    if local_mtime and cloud_mtime:
        return _sync_both(fernet, rel_path, local_mtime, cloud_mtime, local_target, cloud_target, state, report)
    if local_mtime or cloud_mtime:
        return _sync_one_side(
            fernet, rel_path, local_target, cloud_target, state, report, is_local=bool(local_mtime)
        )
    return False


def sync_step(fernet, local_dir: str, cloud_dir: str, state: dict, report: Report) -> bool:
    """Passe de synchronisation bidirectionnelle ; retourne True si l'état a changé."""
    changed = False
    local_files = scan_local_files(local_dir)
    cloud_files = scan_cloud_files(cloud_dir)

    current_paths = set(local_files) | set(cloud_files)
    removed_paths = state.keys() - current_paths

    for rel_path in current_paths:
        try:
            if _sync_path(
                fernet,
                rel_path,
                local_files.get(rel_path),
                cloud_files.get(rel_path),
                local_dir,
                cloud_dir,
                state,
                report,
            ):
                changed = True
        except (OSError, VaultError) as e:
            report(SYNC_ERROR, rel_path, e)

    for rel_path in removed_paths:
        state.pop(rel_path, None)

    return changed or bool(removed_paths)

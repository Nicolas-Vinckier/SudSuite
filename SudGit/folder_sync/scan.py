import os
from pathlib import Path

from SudGit.folder_sync.models import FileInfo


def _raise_scan_error(exc):
    raise exc


def _walk_files(root, excluded_dirs):
    """Parcourt ``root`` en ignorant les dossiers exclus ; toute erreur est levée."""
    for current_root, dirnames, filenames in os.walk(root, onerror=_raise_scan_error):
        dirnames[:] = [d for d in dirnames if d not in excluded_dirs]
        current_path = Path(current_root)
        for filename in filenames:
            yield current_path / filename


def scan_folder(root, excluded_dirs):
    """Indexe les métadonnées des fichiers par chemin relatif au dossier."""
    files = {}
    for absolute_path in _walk_files(root, excluded_dirs):
        stat = absolute_path.stat()
        relative_path = absolute_path.relative_to(root)
        files[relative_path] = FileInfo(
            relative_path=relative_path,
            size=stat.st_size,
            created_ns=stat.st_ctime_ns,
            modified_ns=stat.st_mtime_ns,
        )
    return files


def ensure_root_available(root):
    if not root.is_dir():
        raise OSError(f"Dossier inaccessible pendant la synchronisation : {root}")


def quick_signature(root, excluded_dirs):
    """Résume les métadonnées pour éviter une passe complète en mode live."""
    file_count = 0
    total_size = 0
    newest_mtime = 0
    newest_ctime = 0

    ensure_root_available(root)
    for path in _walk_files(root, excluded_dirs):
        stat = path.stat()
        file_count += 1
        total_size += stat.st_size
        newest_mtime = max(newest_mtime, stat.st_mtime_ns)
        newest_ctime = max(newest_ctime, stat.st_ctime_ns)

    return file_count, total_size, newest_mtime, newest_ctime

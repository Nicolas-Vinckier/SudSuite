"""Contrôle et fusion des fichiers extraits d'une archive."""

from __future__ import annotations

import os
import shutil
import zipfile
from pathlib import Path

from SudCore.files import unique_path
from SudMedia.utils.filesystem import detect_archive_format, safe_member_path
from SudMedia.utils.hashing import content_hash, file_crc32


def check_archive_already_extracted(
    archive_path: Path, destination_folder: Path
) -> tuple[bool, int, int]:
    """Vérifie si tous les fichiers de l'archive sont déjà présents avec un CRC32 identique."""
    if not destination_folder.exists() or not destination_folder.is_dir():
        return False, 0, 0
    try:
        format_name = detect_archive_format(archive_path)
        if format_name == "zip":
            with zipfile.ZipFile(archive_path, "r", allowZip64=True) as archive:
                infolist = [info for info in archive.infolist() if not info.is_dir()]
                if not infolist:
                    return False, 0, 0
                total_size = 0
                for info in infolist:
                    target = safe_member_path(destination_folder, info.filename)
                    if not target.is_file():
                        return False, 0, 0
                    if target.stat().st_size != info.file_size:
                        return False, 0, 0
                    if file_crc32(target) != info.CRC:
                        return False, 0, 0
                    total_size += info.file_size
                return True, len(infolist), total_size
    except Exception:
        return False, 0, 0
    return False, 0, 0


def _files_are_identical(first: Path, second: Path) -> bool:
    if first.stat().st_size != second.stat().st_size:
        return False
    return content_hash(first) == content_hash(second)


def smart_merge_extracted(
    staging_folder: Path,
    destination_folder: Path,
) -> tuple[int, int, int, int]:
    """Fusionne le dossier d'étape vers la destination en vérifiant les sommes de contrôle.

    - Si le fichier n'existe pas : extrait normalement.
    - Si le fichier existe avec le même checksum (SHA256) : ignoré (économie de puissance et pas de doublon).
    - Si le fichier existe avec un checksum différent : renommé avec un index unique pour préserver les deux.
    """
    new_count = 0
    skipped_count = 0
    renamed_count = 0
    total_extracted_size = 0

    destination_folder.mkdir(parents=True, exist_ok=True)

    for root, _, filenames in os.walk(staging_folder):
        for filename in filenames:
            staged_file = Path(root) / filename
            rel_path = staged_file.relative_to(staging_folder)
            target_file = destination_folder / rel_path

            if not target_file.exists():
                final_target = target_file
                new_count += 1
            elif _files_are_identical(staged_file, target_file):
                skipped_count += 1
                continue
            else:
                final_target = unique_path(target_file)
                renamed_count += 1

            final_target.parent.mkdir(parents=True, exist_ok=True)
            file_size = staged_file.stat().st_size
            shutil.move(str(staged_file), str(final_target))
            total_extracted_size += file_size

    shutil.rmtree(staging_folder, ignore_errors=True)
    return new_count, skipped_count, renamed_count, total_extracted_size

"""Module filesystem : chemins d'archives, scans et quarantaine."""

from .collector import collect_target_files, find_archive_files
from .paths import (
    archive_base_name,
    detect_archive_format,
    make_staging_folder,
    reserve_free_path,
    reserve_output_path,
    resolve_archive_output_path,
    resolve_extraction_paths,
    safe_member_path,
    unique_available_path,
)
from .quarantine import QuarantineResult, quarantine_files
from .scanner import ScannedEntry, remove_output_from_entries, scan_folder, walk_filtered

__all__ = [
    "QuarantineResult",
    "ScannedEntry",
    "archive_base_name",
    "collect_target_files",
    "detect_archive_format",
    "find_archive_files",
    "make_staging_folder",
    "quarantine_files",
    "remove_output_from_entries",
    "reserve_free_path",
    "reserve_output_path",
    "resolve_archive_output_path",
    "resolve_extraction_paths",
    "safe_member_path",
    "scan_folder",
    "unique_available_path",
    "walk_filtered",
]

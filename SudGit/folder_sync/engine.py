import os
import shutil
import time
from dataclasses import dataclass
from pathlib import Path

from SudCore.console import safe_print
from SudCore.format import format_elapsed
from SudGit.folder_sync.models import (
    DEFAULT_LABELS,
    DEFAULT_TRASH_RETENTION_DAYS,
    DIRECTION_SOURCES,
    E,
    SyncStats,
)
from SudGit.folder_sync.scan import ensure_root_available, scan_folder
from SudGit.folder_sync.state import load_state, save_state
from SudGit.folder_sync.trash import (
    archive_file,
    cleanup_expired_trash,
    deletion_plan,
    write_deletion_manifest,
)

_OTHER_SIDE = {"left": "right", "right": "left"}
_COPY_COUNTER = {"left": "copied_left_to_right", "right": "copied_right_to_left"}
_DELETE_COUNTER = {"left": "deleted_left", "right": "deleted_right"}


@dataclass
class _RunContext:
    roots: dict
    labels: tuple
    source: str | None
    prefer: str
    dry_run: bool
    verbose: bool
    deleted_paths: set
    trash_dir: Path | None

    def log(self, message):
        if self.verbose:
            safe_print(message)

    def label(self, side):
        return self.labels[0] if side == "left" else self.labels[1]


def choose_source(left_info, right_info, prefer):
    if left_info.sync_key == right_info.sync_key:
        return None

    # shutil.copy2 preserve la date de modification, mais Windows ne permet pas
    # de restaurer simplement la date de création. Sans cette tolérance, un
    # fichier fraîchement copié pourrait être recopié en boucle au passage suivant.
    if (
        left_info.modified_ns == right_info.modified_ns
        and left_info.size == right_info.size
    ):
        return None

    if prefer in {"left", "right"}:
        return prefer

    left_score = (left_info.modified_ns, left_info.created_ns, left_info.size)
    right_score = (right_info.modified_ns, right_info.created_ns, right_info.size)

    if left_score > right_score:
        return "left"
    if right_score > left_score:
        return "right"
    return "conflict"


def copy_file(source, destination, dry_run=False):
    if dry_run:
        return
    destination.parent.mkdir(parents=True, exist_ok=True)
    temp_path = destination.with_name(f".{destination.name}.sudsync_tmp")
    shutil.copy2(source, temp_path)
    os.replace(temp_path, destination)


def _transfer(ctx, stats, from_side, relative_path, emoji_key):
    to_side = _OTHER_SIDE[from_side]
    prefix = E["TEST"] if ctx.dry_run else E[emoji_key]
    ctx.log(f"{prefix} {ctx.label(from_side)} -> {ctx.label(to_side)} : {relative_path}")
    copy_file(
        ctx.roots[from_side] / relative_path,
        ctx.roots[to_side] / relative_path,
        dry_run=ctx.dry_run,
    )
    counter = _COPY_COUNTER[from_side]
    setattr(stats, counter, getattr(stats, counter) + 1)


def _propagate_delete(ctx, stats, side, info):
    prefix = E["TEST"] if ctx.dry_run else E["WARN"]
    ctx.log(f"{prefix} Suppression propagée sur {ctx.label(side)} : {info.relative_path}")
    if not ctx.dry_run:
        archive_file(info, ctx.roots[side], side, ctx.trash_dir)
    counter = _DELETE_COUNTER[side]
    setattr(stats, counter, getattr(stats, counter) + 1)


def _sync_single_side(ctx, stats, side, info):
    """Fichier présent d'un seul côté : suppression propagée ou copie."""
    if info.relative_path in ctx.deleted_paths:
        _propagate_delete(ctx, stats, side, info)
    elif ctx.source != _OTHER_SIDE[side]:
        _transfer(ctx, stats, side, info.relative_path, "COPY")


def _sync_both_sides(ctx, stats, left_info, right_info):
    source_side = choose_source(left_info, right_info, ctx.source or ctx.prefer)
    if source_side is None:
        stats.unchanged += 1
    elif source_side in _OTHER_SIDE:
        _transfer(ctx, stats, source_side, left_info.relative_path, "SYNC")
    else:
        ctx.log(
            f"{E['WARN']}  Conflit ignoré (dates identiques, contenu metadata différent) : "
            f"{left_info.relative_path}"
        )
        stats.conflicts += 1


def _sync_path(ctx, stats, relative_path, left_info, right_info):
    try:
        if left_info and not right_info:
            _sync_single_side(ctx, stats, "left", left_info)
        elif right_info and not left_info:
            _sync_single_side(ctx, stats, "right", right_info)
        elif left_info and right_info:
            _sync_both_sides(ctx, stats, left_info, right_info)
    except OSError as exc:
        ctx.log(f"{E['ERROR']} Erreur sur {relative_path} : {exc}")
        stats.errors += 1


def _plan_deletions(left_root, right_root, left_files, right_files, source, propagate_deletes, dry_run, labels):
    planned = []
    if propagate_deletes:
        previous_state = load_state(left_root, right_root)
        planned = deletion_plan(left_files, right_files, previous_state)
    planned = [(side, info) for side, info in planned if side != source]
    manifest_path, trash_dir = write_deletion_manifest(
        left_root, right_root, planned, dry_run, labels
    )
    return planned, manifest_path, trash_dir


def _check_total_deletion(planned, left_files, right_files, manifest_path, labels):
    for side, files in (("left", left_files), ("right", right_files)):
        count = sum(planned_side == side for planned_side, _ in planned)
        if files and count == len(files):
            raise RuntimeError(
                f"Suppression totale bloquée côté {labels[0] if side == 'left' else labels[1]} ({count} fichiers). "
                f"Vérifiez la connexion et les deux dossiers. Liste : {manifest_path}. "
                "Aucun état mis à jour."
            )


def _print_scan_header(left_root, right_root, labels):
    safe_print(f"{E['SEARCH']} Scan metadata :")
    safe_print(f"   {labels[0]} : {left_root}")
    safe_print(f"   {labels[1]} : {right_root}")


def _print_manifest_info(planned, manifest_path, trash_dir, dry_run):
    safe_print(f"{E['WARN']}  {len(planned)} suppression(s) prévue(s) : {manifest_path}")
    if not dry_run:
        safe_print(f"{E['FOLDER']} Tampon de restauration : {trash_dir}")


def _save_final_state(left_root, right_root, excluded_dirs, source):
    ensure_root_available(left_root)
    ensure_root_available(right_root)
    # En sens unique, seuls les fichiers connus de la source permettent
    # d'identifier ses suppressions lors des passages suivants.
    save_state(
        left_root,
        right_root,
        scan_folder(left_root, excluded_dirs) if source != "right" else {},
        scan_folder(right_root, excluded_dirs) if source != "left" else {},
    )


def _scan_both(left_root, right_root, excluded_dirs):
    ensure_root_available(left_root)
    ensure_root_available(right_root)
    left_files = scan_folder(left_root, excluded_dirs)
    right_files = scan_folder(right_root, excluded_dirs)
    ensure_root_available(left_root)
    ensure_root_available(right_root)
    return left_files, right_files


def sync_once(
    left_root,
    right_root,
    excluded_dirs,
    prefer="newer",
    dry_run=False,
    propagate_deletes=False,
    verbose=True,
    trash_retention_days=DEFAULT_TRASH_RETENTION_DAYS,
    direction="both",
    labels=DEFAULT_LABELS,
):
    if direction not in DIRECTION_SOURCES:
        raise ValueError(f"Sens de synchronisation invalide : {direction}")
    source = DIRECTION_SOURCES[direction]
    stats = SyncStats()
    if verbose:
        _print_scan_header(left_root, right_root, labels)

    left_files, right_files = _scan_both(left_root, right_root, excluded_dirs)
    all_paths = sorted(set(left_files) | set(right_files), key=lambda p: str(p).lower())
    planned, manifest_path, trash_dir = _plan_deletions(
        left_root, right_root, left_files, right_files,
        source, propagate_deletes, dry_run, labels,
    )
    if manifest_path and verbose:
        _print_manifest_info(planned, manifest_path, trash_dir, dry_run)
    _check_total_deletion(planned, left_files, right_files, manifest_path, labels)
    if not dry_run:
        cleanup_expired_trash(left_root, right_root, trash_retention_days)

    ctx = _RunContext(
        roots={"left": left_root, "right": right_root},
        labels=labels,
        source=source,
        prefer=prefer,
        dry_run=dry_run,
        verbose=verbose,
        deleted_paths={info.relative_path for _, info in planned},
        trash_dir=trash_dir,
    )
    for relative_path in all_paths:
        _sync_path(
            ctx, stats, relative_path,
            left_files.get(relative_path), right_files.get(relative_path),
        )

    if not dry_run and not stats.errors:
        _save_final_state(left_root, right_root, excluded_dirs, source)
    return stats


def print_stats(stats, elapsed, labels=DEFAULT_LABELS):
    safe_print("\n" + "=" * 52)
    safe_print(f"{E['CHART']} Bilan SudFolder Sync")
    safe_print(f"  {E['COPY']} {labels[0]} -> {labels[1]} : {stats.copied_left_to_right}")
    safe_print(f"  {E['COPY']} {labels[1]} -> {labels[0]} : {stats.copied_right_to_left}")
    safe_print(f"  {E['WARN']}  Supprimés {labels[0]} : {stats.deleted_left}")
    safe_print(f"  {E['WARN']}  Supprimés {labels[1]} : {stats.deleted_right}")
    safe_print(f"  {E['SUCCESS']} Inchangés       : {stats.unchanged}")
    safe_print(f"  {E['WARN']}  Conflits ignorés  : {stats.conflicts}")
    safe_print(f"  {E['ERROR']} Erreurs          : {stats.errors}")
    safe_print(f"  {E['HOURGLASS']} Durée           : {format_elapsed(elapsed)}")
    safe_print("=" * 52)


def run_once(
    left_root,
    right_root,
    excluded_dirs,
    prefer,
    dry_run,
    propagate_deletes,
    verbose=True,
    trash_retention_days=DEFAULT_TRASH_RETENTION_DAYS,
    direction="both",
    labels=DEFAULT_LABELS,
):
    started = time.time()
    stats = sync_once(
        left_root,
        right_root,
        excluded_dirs,
        prefer,
        dry_run,
        propagate_deletes,
        verbose,
        trash_retention_days,
        direction,
        labels,
    )
    elapsed = time.time() - started
    if verbose:
        print_stats(stats, elapsed, labels)
    return stats

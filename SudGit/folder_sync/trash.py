import os
import shutil
import stat
import uuid
from datetime import datetime, timedelta, timezone

from SudCore.files import atomic_write_bytes

from SudGit.folder_sync import state
from SudGit.folder_sync.models import DEFAULT_LABELS


def deletion_plan(left_files, right_files, previous_state):
    planned = []
    for relative_path in sorted(set(left_files) ^ set(right_files), key=lambda p: str(p).lower()):
        if str(relative_path) not in previous_state:
            continue
        if relative_path in left_files:
            planned.append(("left", left_files[relative_path]))
        else:
            planned.append(("right", right_files[relative_path]))
    return planned


def write_deletion_manifest(left_root, right_root, planned, dry_run, labels=DEFAULT_LABELS):
    if not planned:
        return None, None
    run_id = datetime.now().strftime("%Y-%m-%d-%H-%M-%S") + "-" + uuid.uuid4().hex[:8]
    pair_id = state.state_file_for(left_root, right_root).stem
    manifest_dir = state.STATE_DIR / "deletion_plans" / pair_id
    manifest_path = manifest_dir / f"{run_id}.txt"
    trash_dir = state.STATE_DIR / "trash" / pair_id / run_id
    if dry_run:
        return manifest_path, trash_dir
    timestamp = datetime.now().strftime("%Y-%m-%d-%H-%M-%S")
    if manifest_path.exists():
        raise FileExistsError(manifest_path)

    def write_manifest(stream):
        lines = (
            f"# Suppressions prévues : {timestamp}",
            f"# {labels[0]} : {left_root}",
            f"# {labels[1]} : {right_root}",
            f"# Tampon : {trash_dir}",
        )
        for line in lines:
            stream.write((line + os.linesep).encode("utf-8"))
        for side, info in planned:
            stream.write(f"{side} | {info.relative_path} | {timestamp}{os.linesep}".encode("utf-8"))

    atomic_write_bytes(manifest_path, write_manifest)
    return manifest_path, trash_dir


def cleanup_expired_trash(left_root, right_root, retention_days):
    trash_root = state.STATE_DIR / "trash" / state.state_file_for(left_root, right_root).stem
    if not trash_root.exists():
        return
    cutoff = datetime.now(timezone.utc) - timedelta(days=retention_days)
    for run_dir in trash_root.iterdir():
        if not run_dir.is_dir():
            continue
        created = datetime.fromtimestamp(run_dir.stat().st_mtime, timezone.utc)
        if created < cutoff:
            shutil.rmtree(run_dir)


def cleanup_empty_parents(path, root):
    current = path.parent
    while current != root and root in current.parents:
        try:
            current.rmdir()
        except OSError:
            break
        current = current.parent


def archive_file(info, root, side, trash_dir):
    source = root / info.relative_path
    try:
        metadata = source.stat()
    except OSError as exc:
        raise OSError(f"Fichier modifié ou inaccessible depuis le scan : {source}") from exc
    if (
        not stat.S_ISREG(metadata.st_mode)
        or metadata.st_size != info.size
        or metadata.st_ctime_ns != info.created_ns
        or metadata.st_mtime_ns != info.modified_ns
    ):
        raise OSError(f"Fichier modifié ou inaccessible depuis le scan : {source}")
    destination = trash_dir / side / info.relative_path
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists():
        raise FileExistsError(destination)
    shutil.move(str(source), str(destination))
    cleanup_empty_parents(source, root)

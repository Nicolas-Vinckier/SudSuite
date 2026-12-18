import hashlib
import time
from pathlib import Path

from SudCore.console import safe_print
from SudCore.files import atomic_write_json, read_json
from SudGit.folder_sync.models import E

STATE_DIR = Path(__file__).resolve().parent.parent / ".sud_folder_sync_state"


def state_file_for(left_root, right_root):
    pair_id = hashlib.sha256(
        f"{left_root}|{right_root}".encode("utf-8", errors="replace")
    ).hexdigest()[:16]
    return STATE_DIR / f"{pair_id}.json"


def load_state(left_root, right_root):
    state_path = state_file_for(left_root, right_root)
    if not state_path.exists():
        return {}
    data = read_json(state_path)
    files = data.get("files", {}) if isinstance(data, dict) else None
    if not isinstance(files, dict):
        safe_print(f"{E['WARN']}  État de synchro illisible, ignoré : {state_path}")
        return {}
    return files


def save_state(left_root, right_root, left_files, right_files, dry_run=False):
    if dry_run:
        return

    files = {}
    for relative_path in set(left_files) | set(right_files):
        info = left_files.get(relative_path) or right_files.get(relative_path)
        files[str(relative_path)] = {
            "size": info.size,
            "created_ns": info.created_ns,
            "modified_ns": info.modified_ns,
        }

    payload = {
        "left": str(left_root),
        "right": str(right_root),
        "updated_at": time.strftime("%Y-%m-%d %H:%M:%S"),
        "files": files,
    }

    atomic_write_json(state_file_for(left_root, right_root), payload)

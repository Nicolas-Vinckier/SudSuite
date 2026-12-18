from dataclasses import dataclass
from pathlib import Path

from SudCore.console import console_supports_utf8, get_emojis

E = get_emojis(console_supports_utf8())

DEFAULT_LABELS = ("Gauche", "Droite")
DEFAULT_TRASH_RETENTION_DAYS = 30
DIRECTION_SOURCES = {"both": None, "left-to-right": "left", "right-to-left": "right"}

DEFAULT_EXCLUDED_DIRS = {
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
    ".sud_folder_sync_state",
}


@dataclass(frozen=True)
class FileInfo:
    relative_path: Path
    absolute_path: Path
    size: int
    created_ns: int
    modified_ns: int

    @property
    def sync_key(self):
        return (self.created_ns, self.modified_ns, self.size)


@dataclass
class SyncStats:
    copied_left_to_right: int = 0
    copied_right_to_left: int = 0
    deleted_left: int = 0
    deleted_right: int = 0
    unchanged: int = 0
    conflicts: int = 0
    errors: int = 0

    @property
    def changes(self):
        return (
            self.copied_left_to_right
            + self.copied_right_to_left
            + self.deleted_left
            + self.deleted_right
        )


def add_stats(total, current):
    total.copied_left_to_right += current.copied_left_to_right
    total.copied_right_to_left += current.copied_right_to_left
    total.deleted_left += current.deleted_left
    total.deleted_right += current.deleted_right
    total.unchanged += current.unchanged
    total.conflicts += current.conflicts
    total.errors += current.errors

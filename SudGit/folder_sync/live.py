import shutil
import time
from dataclasses import dataclass, field
from functools import partial

from SudCore.console import safe_print
from SudCore.format import format_elapsed
from SudGit.folder_sync.engine import run_once
from SudGit.folder_sync.models import (
    DEFAULT_LABELS,
    DEFAULT_TRASH_RETENTION_DAYS,
    E,
    SyncStats,
    add_stats,
)
from SudGit.folder_sync.scan import quick_signature


class CompactRenderer:
    def __init__(self):
        self.line_length = 0
        self.width = shutil.get_terminal_size((100, 24)).columns

    def render(self, line):
        width = shutil.get_terminal_size((self.width, 24)).columns
        self.width = max(20, width)
        clean_line = line.replace("\n", " ")
        visible = clean_line[: self.width - 1]
        padding = max(0, self.line_length - len(visible))
        safe_print("\r" + visible + (" " * padding), end="", flush=True)
        self.line_length = len(visible)

    def close(self):
        if self.line_length:
            safe_print("")


def compact_status_line(
    iteration,
    last_status,
    last_stats,
    total_stats,
    last_duration,
    interval,
    remaining,
    labels=DEFAULT_LABELS,
):
    return (
        f"{E['SYNC']} Pass {iteration} | next {remaining}/{interval}s | "
        f"total chg:{total_stats.changes} err:{total_stats.errors} conf:{total_stats.conflicts} | "
        f"last chg:{last_stats.changes} err:{last_stats.errors} conf:{last_stats.conflicts} | "
        f"{labels[0]}>{labels[1]}:{total_stats.copied_left_to_right} "
        f"{labels[1]}>{labels[0]}:{total_stats.copied_right_to_left} "
        f"del:{total_stats.deleted_left}/{total_stats.deleted_right} | "
        f"scan:{format_elapsed(last_duration)} | {last_status}"
    )


@dataclass
class _LiveState:
    previous_signature: tuple | None = None
    iteration: int = 1
    total_stats: SyncStats = field(default_factory=SyncStats)
    last_stats: SyncStats = field(default_factory=SyncStats)
    last_status: str = "Initialisation"
    last_duration: float = 0.0


def _status_for(stats):
    if stats.errors:
        return "Terminé avec erreur(s)"
    if stats.conflicts:
        return "Terminé avec conflit(s)"
    if stats.changes:
        return "Changements synchronisés"
    return "Scan complet, aucun changement"


def _signature(left_root, right_root, excluded_dirs):
    return (
        quick_signature(left_root, excluded_dirs),
        quick_signature(right_root, excluded_dirs),
    )


def _live_pass(state, compact, read_signature, synchronize):
    """Un passage : synchronise uniquement si la signature des dossiers a changé."""
    if not compact:
        safe_print(f"\n--- {E['SYNC']} Passage n°{state.iteration} ---")
    current_signature = read_signature()
    if state.previous_signature == current_signature:
        state.last_stats = SyncStats()
        state.last_status = "Aucun changement metadata détecté"
        if not compact:
            safe_print(f"{E['SUCCESS']} Aucun changement metadata détecté, synchro ignorée.")
        return
    state.last_stats = synchronize()
    add_stats(state.total_stats, state.last_stats)
    state.last_status = _status_for(state.last_stats)
    state.previous_signature = None if state.last_stats.errors else read_signature()


def _wait(state, compact, renderer, interval, labels):
    if not compact:
        safe_print(f"{E['HOURGLASS']} Attente de {interval}s...")
        time.sleep(interval)
        return
    for remaining in range(interval, 0, -1):
        renderer.render(
            compact_status_line(
                state.iteration - 1,
                state.last_status,
                state.last_stats,
                state.total_stats,
                state.last_duration,
                interval,
                remaining,
                labels,
            )
        )
        time.sleep(1)


def run_live(
    left_root,
    right_root,
    excluded_dirs,
    prefer,
    dry_run,
    interval,
    propagate_deletes,
    compact=False,
    trash_retention_days=DEFAULT_TRASH_RETENTION_DAYS,
    direction="both",
    labels=DEFAULT_LABELS,
):
    if not compact:
        safe_print(
            f"\n{E['SYNC']} Mode live actif : vérification toutes les {interval}s."
        )
        safe_print("Appuyez sur Ctrl+C pour arrêter.\n")

    state = _LiveState()
    renderer = CompactRenderer() if compact else None
    read_signature = partial(_signature, left_root, right_root, excluded_dirs)
    synchronize = partial(
        run_once,
        left_root,
        right_root,
        excluded_dirs,
        prefer,
        dry_run,
        propagate_deletes,
        verbose=not compact,
        trash_retention_days=trash_retention_days,
        direction=direction,
        labels=labels,
    )

    try:
        while True:
            started = time.time()
            _live_pass(state, compact, read_signature, synchronize)
            state.last_duration = time.time() - started
            state.iteration += 1
            _wait(state, compact, renderer, interval, labels)
    finally:
        if renderer:
            renderer.close()

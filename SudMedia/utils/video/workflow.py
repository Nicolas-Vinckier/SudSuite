"""Déroulement commun aux outils vidéo et audio."""

from __future__ import annotations

import os
import sys
from collections.abc import Callable
from dataclasses import dataclass

from SudCore.console import print_banner

from ..batch import process_batch
from ..cli import paths_or_prompt
from ..filesystem import collect_target_files, reserve_free_path, reserve_output_path
from ..metrics import print_processing_summary
from .ffmpeg import Engine, Target

VIDEOS = (
    ".mp4", ".avi", ".mov", ".mkv", ".flv", ".wmv",
    ".webm", ".m4v", ".mpg", ".mpeg", ".3gp", ".mts", ".m2ts",
)
SOUNDS = (".mp3", ".m4a", ".aac", ".wav", ".flac", ".ogg", ".opus", ".wma", ".aiff")


@dataclass(frozen=True)
class Tool:
    """Ce qui distingue les trois outils."""

    banner: str
    extensions: tuple[str, ...]
    suffix: str  # dossier de sortie, à côté d'un dossier
    neighbour: str  # dossier de sortie, à côté d'un fichier
    progress: str
    done: str
    ask: Callable[[list[str]], Target]


def is_sound(path: str) -> bool:
    return path.lower().endswith(SOUNDS)


def ask_choice(title: str, names: tuple[str, ...], default: str = "") -> str:
    """Demande un numéro parmi ``names`` et le renvoie."""
    print(f"\n--- {title} ---")
    for number, name in enumerate(names, 1):
        print(f"{number}. {name}")
    proposed = f" (par défaut {default})" if default else ""
    choice = input(f"Votre choix{proposed} : ").strip() or default
    if choice not in map(str, range(1, len(names) + 1)):
        print("❌ Choix invalide.")
        raise SystemExit(1)
    return choice


def ask_format(names: tuple[str, ...]) -> Target:
    return Target(names[int(ask_choice("🎯 FORMAT CIBLE", names)) - 1])


def target_for(path: str, target: Target) -> Target:
    """Dans un lot à alléger, un son reste un son."""
    if target.quality and is_sound(path):
        return Target("M4A", target.quality)
    return target


def _process(engine, path, output, target, progress):
    same = not target.quality and path.lower().endswith(target.extension)
    if same and engine.is_ready(path, target):
        print(f"\n⏩ {os.path.basename(path)} : déjà dans ce format")
        return "skipped", 0, 0
    if os.path.exists(output):
        return "skipped", 0, 0
    original = os.path.getsize(path)
    size = engine.convert(
        path,
        output,
        target,
        accept=lambda size: not target.quality or size < original,
        tell=lambda part: progress.update_item(step=100 * part),
    )
    if size is None:
        print(f"\n⏩ {os.path.basename(path)} : déjà léger, aucun gain")
        return "skipped", 0, 0
    return True, original, size


def run_tool(tool: Tool) -> int:
    print_banner(tool.banner)
    paths = paths_or_prompt(sys.argv[1:], "Glissez un fichier ou un dossier (ou entrez le chemin)")
    if not paths:
        return 0
    files = collect_target_files(paths, tool.extensions, item_label="pris en charge")
    if not files:
        print("❌ Aucun fichier pris en charge à traiter.")
        return 1
    print(f"✅ {len(files)} fichier(s) détecté(s).")
    engine = Engine.find()
    if engine is None:
        print("❌ FFmpeg est introuvable. Installez-le, puis ouvrez un nouveau terminal :")
        print("   winget install Gyan.FFmpeg.Essentials")
        return 2
    target = tool.ask(files)

    first = os.path.abspath(paths[0])
    folder = (
        first + tool.suffix
        if os.path.isdir(first)
        else os.path.join(os.path.dirname(first), tool.neighbour)
    )
    print(f"\n📂 Dossier de sortie : {folder}")
    if input("🚀 Lancer le traitement ? (O/n) : ").strip().lower() in ("n", "non"):
        print("🚫 Opération annulée.")
        return 0
    os.makedirs(folder, exist_ok=True)

    # Une conversion relancée reprend où elle s'était arrêtée ; un allègement
    # peut être refait avec d'autres réglages.
    reserve = reserve_free_path if target.quality else reserve_output_path
    names: set[str] = set()
    outputs = []
    for path in files:
        stem = os.path.splitext(os.path.basename(path))[0]
        extension = target_for(path, target).extension
        outputs.append(reserve(os.path.join(folder, stem + extension), names))

    def process(path, index, *, reserved_paths, progress):
        progress.set_item(path)
        return _process(engine, path, outputs[index], target_for(path, target), progress)

    # FFmpeg occupe déjà tous les cœurs : un fichier à la fois.
    stats = process_batch(
        files,
        process,
        label=tool.progress,
        success_status="Terminé",
        interrupt_message="\n⚠️  Interruption : les fichiers restants n'ont pas été traités.",
        report_error=lambda path, error: print(f"\n❌ {os.path.basename(path)} : {error}"),
    )
    print_processing_summary(stats, item_label=tool.done, output_path=folder)
    return 1 if stats.error_count else 0

"""Choix du nombre d'images à traiter en parallèle."""

from __future__ import annotations

import os
from collections.abc import Iterable
from pathlib import Path

from .svg import is_svg

MAX_WORKERS = 8
MEMORY_BUDGET = 2 * 1024**3
# 4 octets par pixel (RGBA) et environ trois copies simultanées par image.
BYTES_PER_PIXEL = 12


def image_workers(files: Iterable[str | Path], target_pixels: int = 0) -> int:
    """Nombre de threads adapté au processeur et à la plus grande image du lot.

    Pillow libère le GIL pendant le décodage et l'encodage : des threads
    suffisent. Le budget mémoire évite de décoder trop de très grandes images
    en même temps. ``target_pixels`` est la taille de sortie, si elle est connue.
    """
    from PIL import Image

    files = list(files)
    workers = min(MAX_WORKERS, os.cpu_count() or 1, len(files))
    if workers <= 1:
        return 1

    largest = target_pixels
    for path in files:
        if is_svg(path):
            continue
        try:
            with Image.open(path) as image:  # Lit seulement l'en-tête
                largest = max(largest, image.width * image.height)
        except (OSError, ValueError, SyntaxError):
            continue  # Le traitement signalera lui-même l'image illisible
    if largest:
        workers = min(workers, MEMORY_BUDGET // (largest * BYTES_PER_PIXEL))
    return max(1, workers)

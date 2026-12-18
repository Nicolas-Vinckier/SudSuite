"""Aides CLI communes aux outils d'images : collecte et affichage des dimensions."""

from __future__ import annotations

import os
import sys
from collections.abc import Iterable

from SudMedia.utils.filesystem import collect_target_files

from .svg import missing_svg_renderer, open_image


def print_image_size(label: str, path: str, *, suffix: str = "") -> None:
    """Affiche les dimensions d'une image, en ignorant les erreurs de lecture."""
    try:
        with open_image(path) as image:
            width, height = image.size
            if image.getexif().get(274) in {5, 6, 7, 8}:
                width, height = height, width
            print(f"{label}{width} × {height} px{suffix}")
    except Exception:
        pass


def print_original_dimensions(files: list[str]) -> None:
    """Affiche les dimensions d'origine (détail jusqu'à 5 images, sinon un exemple)."""
    print("📐 Dimensions d'origine (en pixels) :")
    if len(files) > 5:
        print_image_size(
            "   • Exemple (1ère image) : ",
            files[0],
            suffix=f" ({len(files)} images au total)",
        )
        return
    for path in files:
        print_image_size(f"   • {os.path.basename(path)} : ", path)


def collect_image_inputs(paths: Iterable[str], extensions: Iterable[str]) -> list[str]:
    """Collecte les images à traiter ; quitte le programme si aucune ou si SVG non rendable."""
    files = collect_target_files(
        paths,
        extensions,
        item_label="une image supportée",
    )
    if not files:
        print("❌ Aucun fichier image valide trouvé.")
        sys.exit(0)

    if message := missing_svg_renderer(files):
        print(f"❌ {message}")
        sys.exit(1)

    print(f"✅ {len(files)} image(s) détectée(s).")
    if len(files) == 1:
        print_image_size("📐 Taille actuelle : ", files[0])
    return files

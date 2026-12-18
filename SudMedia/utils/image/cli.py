"""Aides CLI communes aux outils d'images : collecte et affichage des dimensions."""

from __future__ import annotations

import os
import sys
from collections.abc import Iterable

from SudMedia.utils.filesystem import collect_target_files

from .svg import missing_svg_renderer, open_image


def print_image_size(label: str, path: str) -> None:
    """Affiche les dimensions d'une image, en ignorant les erreurs de lecture."""
    try:
        with open_image(path) as image:
            print(f"{label}{image.width} × {image.height} px")
    except Exception:
        pass


def print_original_dimensions(files: list[str]) -> None:
    """Affiche les dimensions d'origine (détail jusqu'à 5 images, sinon un exemple)."""
    print("📐 Dimensions d'origine (en pixels) :")
    if len(files) == 1:
        print_image_size(f"   • {os.path.basename(files[0])} : ", files[0])
    elif len(files) <= 5:
        for path in files:
            print_image_size(f"   • {os.path.basename(path)} : ", path)
    else:
        try:
            with open_image(files[0]) as image:
                print(
                    f"   • Exemple (1ère image) : {image.width} × {image.height} px "
                    f"({len(files)} images au total)"
                )
        except Exception:
            pass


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

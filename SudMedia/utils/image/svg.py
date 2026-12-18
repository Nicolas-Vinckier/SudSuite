"""Lecture des images, avec rastérisation des SVG (que Pillow ne sait pas lire)."""

from __future__ import annotations

import io
import math
from collections.abc import Iterable
from pathlib import Path

SVG_INSTALL_MESSAGE = (
    "La bibliothèque 'resvg-py' est requise pour lire les SVG. "
    "Installez-la avec : pip install resvg-py"
)


def is_svg(path: str | Path) -> bool:
    return Path(path).suffix.lower() == ".svg"


def _load_renderer():
    try:
        import resvg_py
    except ImportError as error:
        raise RuntimeError(SVG_INSTALL_MESSAGE) from error
    return resvg_py


def missing_svg_renderer(paths: Iterable[str | Path]) -> str | None:
    """Retourne le message d'installation si un SVG du lot ne peut pas être lu."""
    if any(is_svg(path) for path in paths):
        try:
            _load_renderer()
        except RuntimeError as error:
            return str(error)
    return None


def _render(path: str | Path, width: int | None = None):
    from PIL import Image

    options = {"svg_path": str(path)}
    if width is not None:
        options["width"] = width
    try:
        data = bytes(_load_renderer().svg_to_bytes(**options))
    except ValueError as error:
        raise ValueError(f"SVG invalide : {error}") from error
    image = Image.open(io.BytesIO(data))
    image.load()
    return image


def open_image(
    path: str | Path,
    target_width: int | None = None,
    target_height: int | None = None,
):
    """Équivalent de ``Image.open`` qui accepte aussi les SVG.

    Un SVG est rendu à sa taille déclarée. Si les dimensions visées sont plus
    grandes, il est rendu directement à une taille suffisante pour rester net.
    """
    from PIL import Image

    if not is_svg(path):
        return Image.open(path)

    image = _render(path)
    scales = [
        target / size
        for target, size in ((target_width, image.width), (target_height, image.height))
        if target
    ]
    scale = max(scales, default=1)
    if scale > 1:
        width = math.ceil(image.width * scale)
        image.close()
        return _render(path, width)
    return image

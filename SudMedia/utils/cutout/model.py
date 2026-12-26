"""Modèle de détourage : téléchargement et calcul, sur ce PC.

ISNet (« isnet-general-use », licence Apache 2.0) sépare le sujet du décor. Il
est téléchargé une fois, au même endroit que pour le programme Windows.
"""

from __future__ import annotations

import hashlib
import os
import urllib.request
from pathlib import Path

from SudCore.files import atomic_write_bytes

from ..progress import Progress

MODEL_NAME = "isnet-general-use.onnx"
MODEL_ADDRESS = (
    "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx"
)
MODEL_SHA256 = "60920e99c45464f2ba57bee2ad08c919a52bbf852739e96947fbb4358c0d964a"
MODEL_SIZE = 178_648_008
# Côté des images vues par le modèle.
SIDE = 1024
# Le modèle est sûr de lui à 1 ; en dessous, il n'a vu aucun sujet.
SEEN = 0.5


def missing_engine() -> str | None:
    """Message d'installation si le moteur de calcul manque."""
    try:
        import numpy  # noqa: F401
        import onnxruntime  # noqa: F401
    except ImportError:
        return (
            "La bibliothèque 'onnxruntime' est requise pour détourer. "
            "Installez-la avec : pip install onnxruntime"
        )
    return None


def model_path() -> Path:
    settings = os.environ.get("SUDSUITE_DATA_DIR") or Path.home() / ".sudsuite"
    return Path(settings) / "models" / MODEL_NAME


def is_ready() -> bool:
    path = model_path()
    return path.is_file() and path.stat().st_size == MODEL_SIZE


def download_model(address: str = MODEL_ADDRESS) -> None:
    """Télécharge le modèle ; il n'est mis en place qu'une fois contrôlé."""
    progress = Progress(None, MODEL_SIZE, label="Téléchargement").start()

    def write(stream):
        digest = hashlib.sha256()
        received = 0
        with urllib.request.urlopen(address, timeout=60) as source:
            while received <= MODEL_SIZE and (data := source.read(1 << 16)):
                stream.write(data)
                digest.update(data)
                received += len(data)
                progress.update_bytes(len(data))
        if digest.hexdigest() != MODEL_SHA256:
            raise ValueError("le fichier reçu ne correspond pas à son empreinte.")

    try:
        atomic_write_bytes(model_path(), write)
    except BaseException:
        progress.abort()
        raise
    progress.finish()


class Cutter:
    """Modèle chargé, prêt à détourer."""

    def __init__(self):
        import onnxruntime

        self.session = onnxruntime.InferenceSession(
            str(model_path()), providers=["CPUExecutionProvider"]
        )

    def mask(self, image):
        """Opacité de chaque pixel d'une image RVB ; ``None`` sans sujet."""
        import numpy
        from PIL import Image

        small = numpy.asarray(image.resize((SIDE, SIDE), Image.Resampling.LANCZOS), "float32")
        pixels = small / max(1.0, float(small.max())) - 0.5
        source = {self.session.get_inputs()[0].name: pixels.transpose(2, 0, 1)[None]}
        result = self.session.run([self.session.get_outputs()[0].name], source)[0][0, 0]
        low, high = float(result.min()), float(result.max())
        if high < SEEN:
            return None
        mask = Image.fromarray(((result - low) * (255 / (high - low))).round().astype("uint8"))
        return mask.resize(image.size, Image.Resampling.LANCZOS)

    def cut(self, image):
        """Image RVBA sans son décor ; ``None`` si aucun sujet n'est trouvé."""
        from PIL import Image, ImageChops

        result = image.convert("RGBA")
        already = result.getchannel("A")
        flat = Image.new("RGB", result.size, "white")
        flat.paste(result, mask=already)
        mask = self.mask(flat)
        if mask is None:
            return None
        # Ce qui était déjà transparent le reste.
        result.putalpha(ImageChops.multiply(already, mask))
        return result

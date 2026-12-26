"""Tests du détourage ; les essais réels demandent le modèle déjà téléchargé."""

import os
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import patch

from PIL import Image, ImageDraw

from SudMedia import background_remover
from SudMedia.utils.cutout import download_model, is_ready, missing_engine, model_path


class FakeCutter:
    """Garde la moitié gauche ; ne voit rien dans une image d'une seule couleur."""

    def cut(self, image):
        if len(image.convert("RGB").getcolors(1 << 24)) == 1:
            return None
        result = image.convert("RGBA")
        result.paste((0, 0, 0, 0), (result.width // 2, 0, result.width, result.height))
        return result


class CutoutTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        self.photos = self.folder / "photos"
        self.photos.mkdir()
        photo = Image.new("RGB", (320, 240), (120, 130, 125))
        ImageDraw.Draw(photo).ellipse((90, 50, 230, 190), fill=(200, 30, 40))
        photo.save(self.photos / "balle.png")
        Image.new("RGB", (64, 64), (120, 130, 125)).save(self.photos / "vide.png")

    def run_tool(self, answers):
        output = StringIO()
        with (
            patch("sys.argv", ["outil", str(self.photos)]),
            patch("builtins.input", side_effect=answers),
            redirect_stdout(output),
        ):
            return background_remover.main(), output.getvalue()

    def check_results(self, answers):
        code, text = self.run_tool(answers("1"))
        self.assertEqual(code, 0, text)
        self.assertIn("vide.png : aucun sujet trouvé", text)
        results = self.folder / "photos_cutout"
        with Image.open(results / "balle.png") as image:
            self.assertEqual((image.mode, image.size), ("RGBA", (320, 240)))
            self.assertEqual(image.getpixel((310, 120))[3], 0)
            self.assertEqual(image.getpixel((130, 120)), (200, 30, 40, 255))
        code, text = self.run_tool(answers("2"))
        self.assertEqual(code, 0, text)
        with Image.open(results / "balle.jpg") as image:
            self.assertEqual(image.getpixel((310, 120)), (255, 255, 255))
        self.assertFalse((results / "vide.png").exists())

    def test_results(self):
        with (
            patch.object(background_remover, "missing_engine", return_value=None),
            patch.object(background_remover, "is_ready", return_value=True),
            patch.object(background_remover, "Cutter", FakeCutter),
        ):
            self.check_results(lambda background: [background, "o"])

    def test_model_is_never_downloaded_without_consent(self):
        with (
            patch.dict(os.environ, {"SUDSUITE_DATA_DIR": str(self.folder / "données")}),
            patch.object(background_remover, "missing_engine", return_value=None),
            patch.object(background_remover, "download_model") as download,
        ):
            code, text = self.run_tool(["1", "n"])
        self.assertEqual(code, 0)
        self.assertIn("170 Mo", text)
        download.assert_not_called()

    def test_altered_model_is_refused(self):
        fake = self.folder / "faux.onnx"
        fake.write_bytes(b"autre chose")
        with (
            patch.dict(os.environ, {"SUDSUITE_DATA_DIR": str(self.folder / "données")}),
            redirect_stdout(StringIO()),
        ):
            with self.assertRaisesRegex(ValueError, "empreinte"):
                download_model(fake.as_uri())
            self.assertFalse(is_ready())
            self.assertEqual(list(model_path().parent.iterdir()), [])

    @unittest.skipUnless(is_ready() and not missing_engine(), "modèle non téléchargé")
    def test_real_model(self):
        self.check_results(lambda background: [background, "o"])


if __name__ == "__main__":
    unittest.main()

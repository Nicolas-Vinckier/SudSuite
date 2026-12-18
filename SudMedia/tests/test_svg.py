"""Prise en charge des SVG, avec un moteur de rendu simulé."""

import io
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

try:
    from ._path_setup import add_project_root
except ImportError:
    from _path_setup import add_project_root

add_project_root()

from PIL import Image

from SudMedia.image_convertissor import convert_image
from SudMedia.utils.image import missing_svg_renderer, open_image


def fake_renderer(calls):
    def svg_to_bytes(svg_path, width=100):
        calls.append(width)
        buffer = io.BytesIO()
        Image.new("RGBA", (width, width // 2), (0, 0, 0, 0)).save(buffer, "PNG")
        return buffer.getvalue()

    return types.SimpleNamespace(svg_to_bytes=svg_to_bytes)


class SvgTests(unittest.TestCase):
    def setUp(self):
        self.calls = []
        patcher = mock.patch.dict(sys.modules, {"resvg_py": fake_renderer(self.calls)})
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_natural_size_when_target_is_smaller(self):
        with open_image("logo.svg", 40) as image:
            self.assertEqual(image.size, (100, 50))
        self.assertEqual(self.calls, [100])

    def test_renders_large_enough_for_enlargement(self):
        with open_image("logo.SVG", 200, 200) as image:
            self.assertEqual(image.size, (400, 200))

    def test_converts_svg_to_webp_and_jpeg(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "logo.svg"
            source.write_text("<svg/>", encoding="utf-8")
            for target_format, extension in (("WEBP", ".webp"), ("JPEG", ".jpg")):
                result = convert_image(str(source), target_format, extension, folder)
                self.assertIs(result[0], True)
                with Image.open(source.with_suffix(extension)) as output:
                    self.assertEqual(output.size, (100, 50))

    def test_missing_renderer_message(self):
        with mock.patch.dict(sys.modules, {"resvg_py": None}):
            self.assertIn("pip install resvg-py", missing_svg_renderer(["a.svg"]))
            self.assertIsNone(missing_svg_renderer(["a.png"]))


if __name__ == "__main__":
    unittest.main()

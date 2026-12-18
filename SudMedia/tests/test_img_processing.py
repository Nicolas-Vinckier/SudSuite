"""Exercices des commandes de transformation avec de vraies images."""

import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia import image_compressor, image_converter, image_master, image_resizer


class TransformationsTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.output = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))

    def image(self, name, mode="RGBA", color=(230, 15, 5, 96), **options):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        with Image.new(mode, (24, 12), color) as image:
            image.save(path, **options)
        return path

    def commande(self, module, paths=(), answers=(), exit_code=None):
        with (
            patch.object(sys, "argv", [module.__name__, *map(str, paths)]),
            patch("builtins.input", side_effect=answers),
        ):
            if exit_code is None:
                module.main()
            else:
                with self.assertRaises(SystemExit) as error:
                    module.main()
                self.assertEqual(error.exception.code, exit_code)

    def test_conversion_formats_et_transparence(self):
        source = self.image("source.png", color=(200, 30, 20, 0))
        for fmt, extension in image_converter.IMAGE_OUTPUT_FORMATS.values():
            with self.subTest(format=fmt):
                directory = self.root / fmt
                directory.mkdir()
                result, before, after = image_converter.convert_image(
                    source, fmt, extension, directory
                )
                self.assertIs(result, True)
                target = directory / f"source{extension}"
                self.assertEqual((before, after), (source.stat().st_size, target.stat().st_size))
                with Image.open(target) as converted:
                    self.assertEqual((converted.format, converted.size), (fmt, (24, 12)))
                    if fmt == "JPEG":
                        self.assertEqual(converted.getpixel((0, 0)), (255, 255, 255))
                    if fmt in {"PNG", "WEBP", "GIF", "TIFF"}:
                        self.assertEqual(converted.convert("RGBA").getpixel((0, 0))[3], 0)

    def test_conversion_lot_collision_corruption_et_relance(self):
        source = self.image("photos/a/vue.png", color=(220, 0, 0, 255))
        self.image("photos/b/vue.png", color=(0, 220, 0, 255))
        corrupt = source.parent / "illisible.png"
        corrupt.write_bytes(b"PNG invalide")
        folder = self.root / "photos"
        self.commande(image_converter, [folder], ["3", ""])
        destination = self.root / "photos_convert"
        files = sorted(destination.glob("*.webp"))
        self.assertEqual({path.name for path in files}, {"vue.webp", "vue_2.webp"})
        with Image.open(files[0]) as first, Image.open(files[1]) as second:
            self.assertEqual(
                {first.getpixel((0, 0)), second.getpixel((0, 0))},
                {(220, 0, 0), (0, 220, 0)},
            )
        self.assertIn("Images converties : 2/3", self.output.getvalue())
        original = {path: path.read_bytes() for path in files}
        self.commande(image_converter, [folder], ["3", ""])
        self.assertIn("Fichiers ignorés : 2", self.output.getvalue())
        self.assertEqual(self.output.getvalue().count("Erreurs : 1"), 2)
        self.assertEqual({path: path.read_bytes() for path in files}, original)

    def test_conversion_cmyk_vers_png(self):
        source = self.image("impression.jpg", "CMYK", (0, 255, 255, 0))
        self.commande(image_converter, answers=[str(source), "1", ""])
        with Image.open(self.root / "converted/impression.png") as converted:
            self.assertEqual(converted.mode, "RGB")
            self.assertEqual(converted.getpixel((0, 0)), (255, 0, 0))

    def test_conversion_absence_refus_format_et_svg_sans_moteur(self):
        self.commande(image_converter, answers=[""])
        self.commande(image_converter, [self.root], exit_code=1)
        source = self.image("photo.png")
        self.commande(image_converter, [source], ["7"], 1)
        self.commande(image_converter, [source], ["1", "n"], 0)
        self.assertFalse((self.root / "converted").exists())
        svg = self.root / "image.SVG"
        svg.write_text("<svg/>", encoding="utf-8")
        with patch.dict(sys.modules, {"resvg_py": None}):
            self.commande(image_converter, [svg], exit_code=1)
        self.assertIn("pip install resvg-py", self.output.getvalue())

    def test_redimensionnement_exif_et_ratio_visuel(self):
        orientation = Image.Exif()
        orientation[274] = 6
        source = self.image("portrait.jpg", "RGB", "red", exif=orientation)
        self.commande(image_resizer, answers=[str(source), "6", "", ""])
        with Image.open(self.root / "portrait_resized.png") as resized:
            self.assertEqual(resized.size, (6, 12))
            self.assertEqual(resized.getexif().get(274, 1), 1)
        with Image.open(source) as original:
            self.assertEqual(original.getexif()[274], 6)

    def test_redimensionnement_png_cmyk(self):
        source = self.image("impression.jpg", "CMYK", (0, 255, 255, 0))
        self.commande(image_resizer, [source], ["12", "", ""])
        with Image.open(self.root / "impression_resized.png") as resized:
            self.assertEqual((resized.mode, resized.size), ("RGB", (12, 6)))

    def test_redimensionnement_selection_methodes_et_valeur_par_defaut(self):
        for index, (method, alpha) in enumerate((("?", 96), ("2", 0), ("3", 96), ("", 96))):
            with self.subTest(method=method):
                source = self.image(f"photo{index}.png")
                self.commande(image_resizer, [source], ["8", "8", method, ""])
                with Image.open(self.root / f"photo{index}_resized.png") as result:
                    self.assertEqual(result.size, (8, 8))
                    self.assertEqual(result.getpixel((0, 0))[3], alpha)
                    self.assertEqual(result.getpixel((4, 4))[3], 96)
        self.assertIn("Choix invalide", self.output.getvalue())

    def test_redimensionnement_lot_horodatage_et_erreur(self):
        first = self.image("photos/a/vue.png")
        second = self.image("photos/b/vue.png")
        bad = self.root / "photos/illisible.png"
        bad.write_bytes(b"invalide")
        self.commande(image_resizer, [self.root / "photos"], ["", "4", ""])
        destination = self.root / "photos_resized"
        outputs = sorted(destination.glob("*.png"))
        self.assertEqual(len(outputs), 2)
        for path in outputs:
            self.assertIsNotNone(re.fullmatch(r"vue_8x4_\d{8}_\d{6}(?:_2)?\.png", path.name))
            with Image.open(path) as result:
                self.assertEqual(result.size, (8, 4))
        self.assertIn("Erreurs : 1", self.output.getvalue())
        self.commande(image_resizer, [first, second], ["8", "", ""])
        self.assertEqual(len(list((first.parent / "resized").glob("*.png"))), 2)

    def test_redimensionnement_relance_conserve_la_sortie_precedente(self):
        source = self.image("photo.png")
        self.commande(image_resizer, [source], ["8", "", ""])
        self.commande(image_resizer, [source], ["12", "", ""])
        sizes = set()
        for path in self.root.glob("photo_resized*.png"):
            with Image.open(path) as result:
                sizes.add(result.size)
        self.assertEqual(sizes, {(8, 4), (12, 6)})

    def test_redimensionnement_annule_ou_dimensions_invalides(self):
        source = self.image("photo.png")
        self.commande(image_resizer, answers=[""], exit_code=0)
        self.commande(image_resizer, [self.root / "absent"], exit_code=0)
        for answers in (["abc", "8"], ["", ""], ["0", "8"], ["8", "-1"]):
            with self.subTest(answers=answers):
                self.commande(image_resizer, [source], answers, 1)
        self.commande(image_resizer, [source], ["8", "", "n"], 0)
        self.assertFalse((self.root / "photo_resized.png").exists())
        batch_source = self.image("lot/autre.png")
        self.image("lot/suite.png")
        self.commande(image_resizer, [batch_source.parent], ["8", "", "n"], 0)
        self.assertFalse((self.root / "lot_resized").exists())
        svg = self.root / "image.svg"
        svg.write_text("<svg/>", encoding="utf-8")
        with patch.dict(sys.modules, {"resvg_py": None}):
            self.commande(image_resizer, [svg], exit_code=1)

    def test_master_trois_operations(self):
        source = self.image("source.png")
        self.commande(image_master, [source], ["o", "o", "o", "8", "8", "", "2", "2", ""])
        with Image.open(self.root / "source_8x8_min.jpg") as result:
            self.assertEqual((result.format, result.size, result.mode), ("JPEG", (8, 8), "RGB"))
        self.assertIn("Images traitées : 1/1", self.output.getvalue())

    def test_master_conversion_meme_format_preserve_source_et_sortie_existante(self):
        source = self.image("source.png")
        existing = self.image("source_final.png", color=(1, 2, 3, 255))
        before = (source.read_bytes(), existing.read_bytes())
        self.commande(image_master, [source], ["", "o", "", "1"])
        self.assertEqual((source.read_bytes(), existing.read_bytes()), before)
        self.assertEqual(len(list(self.root.glob("*.png"))), 3)

    def test_master_lot_dossier_par_defaut_et_erreur(self):
        source = self.image("photos/vue.png")
        (source.parent / "illisible.png").write_bytes(b"invalide")
        self.commande(image_master, [source.parent], ["o", "", "o", "", "4", "1", ""])
        with Image.open(self.root / "photos_MASTER/vue.png") as result:
            self.assertEqual((result.size, result.getpixel((0, 0))[3]), ((8, 4), 96))
        self.assertIn("Erreur sur illisible.png", self.output.getvalue())
        explicit = self.root / "choisi"
        self.commande(image_master, [source.parent], ["", "o", "", "5", str(explicit)])
        with Image.open(explicit / "vue.tiff") as result:
            self.assertEqual(result.format, "TIFF")

    def test_master_sorties_anticipees(self):
        source = self.image("source.png")
        self.commande(image_master, answers=[""], exit_code=0)
        self.commande(image_master, [source], ["", "", ""], 0)
        self.commande(image_master, [source], ["", "o", "", "6"], 1)
        self.commande(image_master, [source], ["", "", "o", "3"], 1)
        self.assertEqual(list(self.root.iterdir()), [source])

    def test_compression_sans_perte_et_parametres_groupes(self):
        first = self.image("photos/a.png", compress_level=0)
        second = self.image("photos/b.png", compress_level=0)
        self.commande(image_compressor, [first.parent], ["o", "1"], 0)
        for source in (first, second):
            target = source.with_stem(source.stem + "_min")
            self.assertLess(target.stat().st_size, source.stat().st_size)
            with Image.open(source) as original, Image.open(target) as result:
                self.assertEqual(result.tobytes(), original.tobytes())

    def test_compression_avec_perte_annulation_et_webp_par_defaut(self):
        source = self.image("photo.png", compress_level=0)
        self.commande(image_compressor, [source], ["2", "55", "n", "n"])
        self.assertEqual(list(self.root.iterdir()), [source])
        self.assertIn("ANALYSE DES RISQUES ET BENEFICES", self.output.getvalue())
        self.commande(image_compressor, answers=[str(source), "2", "", "", "o"])
        with Image.open(self.root / "photo_min.webp") as result:
            self.assertEqual((result.format, result.size), ("WEBP", (24, 12)))
            self.assertEqual(result.convert("RGBA").getpixel((0, 0))[3], 96)

    def test_compression_ignore_image_deja_optimale_ou_sortie_plus_lourde(self):
        source = self.image("photo.png", optimize=True)
        self.commande(image_compressor, [source], ["1"])
        self.assertIn("n'a pas permis de réduire", self.output.getvalue())
        settings = {"choix": "2", "quality": 70, "use_webp": False}
        self.assertIsNone(image_compressor.compress_image(source, settings))
        self.assertIn("Taille augmentée", self.output.getvalue())
        result = image_compressor.compress_image(source, {**settings, "skip_if_larger": False})
        self.assertEqual(result, {"choix": "2", "quality": 70, "use_webp": False})
        with Image.open(self.root / "photo_min.png") as result:
            self.assertEqual(result.convert("RGBA").getpixel((0, 0))[3], 96)

    def test_compression_webp_respecte_orientation_exif(self):
        exif = Image.Exif()
        exif[274] = 8
        source = self.image("portrait.jpg", "RGB", "red", exif=exif)
        self.commande(image_compressor, [source], ["2", "55", "o", "o"])
        with Image.open(self.root / "portrait_min.webp") as result:
            self.assertEqual(result.size, (12, 24))
            self.assertEqual(result.getexif().get(274, 1), 1)

    def test_compression_erreurs_et_traitement_individuel(self):
        self.commande(image_compressor, answers=[""])
        self.commande(image_compressor, [self.root], exit_code=1)
        self.assertIsNone(image_compressor.compress_image(self.root / "absent.png"))
        bad = self.root / "a.png"
        bad.write_bytes(b"invalide")
        source = self.image("b.jpg", "RGB", "red")
        self.commande(image_compressor, [bad, source], ["o"], 0)
        self.assertIn("Abandon du traitement groupé", self.output.getvalue())
        self.commande(image_compressor, [bad, source], ["n", "3"])
        self.assertIn("Choix invalide", self.output.getvalue())

"""Vérification des utilitaires de saisie, d'encodage et de progression."""

import contextlib
import io
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia.utils import batch, cli, image, image_workflow
from SudMedia.utils.progress import Progress, ProgressReader


class UtilitairesImageTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.output = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))

    def test_saisies_invalides_et_valeurs_par_defaut(self):
        with patch("builtins.input", side_effect=["x", " 2 "]):
            self.assertEqual(cli.ask_menu_choice("Choix", ("1", "2")), "2")
        for default, numeric, answers, expected in (
            (True, False, [""], True),
            (False, False, [""], False),
            (False, False, ["1", "OUI"], True),
            (False, True, ["1"], True),
            (True, True, ["2"], False),
            (True, True, ["0"], False),
            (True, False, ["NON"], False),
        ):
            with self.subTest(answers=answers), patch("builtins.input", side_effect=answers):
                self.assertIs(
                    cli.ask_yes_no("Continuer", default, invalid_message="Réessayez", numeric=numeric),
                    expected,
                )
        self.assertIn("Réessayez", self.output.getvalue())
        with patch("builtins.input", side_effect=["", f'"{self.root}"']):
            self.assertEqual(cli.paths_or_prompt([], "Chemin"), [])
            self.assertEqual(cli.paths_or_prompt([], "Chemin"), [str(self.root)])
        with patch("builtins.input") as prompt:
            self.assertEqual(cli.paths_or_prompt(["argument"], "Chemin"), ["argument"])
            prompt.assert_not_called()
        cli.print_summary(iter(["Une image", "Un résultat"]), width=4)
        self.assertIn("====\nUne image\nUn résultat\n====", self.output.getvalue())

    def test_workflow_options_et_encodage_atomique(self):
        with patch("builtins.input", side_effect=["", "8", ""]):
            self.assertEqual(image_workflow.ask_dimensions(
                [], title="Dimensions", invalid_message="Entier attendu"), (None, 8))
            self.assertEqual(image_workflow.ask_output_format(
                image.IMAGE_OUTPUT_FORMATS, "Format", default="3"), ("WEBP", ".webp"))
        path = self.root / "sortie.png"
        with Image.new("RGB", (4, 2), "red") as source:
            image_workflow.save_image(source, path, "PNG", optimize=True)
            before = path.read_bytes()
            with self.assertRaises((KeyError, ValueError)):
                image_workflow.save_image(source, path, "FORMAT_INCONNU")
        self.assertEqual(path.read_bytes(), before)
        self.assertEqual(list(self.root.iterdir()), [path])
        with Image.open(path) as result:
            self.assertEqual(result.getpixel((0, 0)), (255, 0, 0))

    def test_dimensions_lot_et_fichier_invalide(self):
        good = self.root / "image.JPG"
        with Image.new("RGB", (4, 2), "red") as source:
            source.save(good)
        invalid = self.root / "invalide.png"
        invalid.write_bytes(b"fichier invalide")
        image.print_original_dimensions([str(good), str(invalid)])
        self.assertIn("image.JPG : 4 × 2 px", self.output.getvalue())
        self.assertNotIn(invalid.name, self.output.getvalue())
        image.print_original_dimensions([str(good)] * 6)
        self.assertIn("Exemple (1ère image) : 4 × 2 px (6 images au total)", self.output.getvalue())
        self.assertEqual(image.collect_image_inputs([good, good], image.IMAGE_EXTENSIONS), [str(good)])

    def test_svg_invalide_signale_par_le_moteur(self):
        path = self.root / "invalide.SvG"
        path.write_text("<svg>", encoding="utf-8")

        def render(**options):
            self.assertEqual(options, {"svg_path": str(path)})
            raise ValueError("balise non fermée")

        with patch.dict(sys.modules, {"resvg_py": types.SimpleNamespace(svg_to_bytes=render)}):
            self.assertIsNone(image.missing_svg_renderer([path]))
            with self.assertRaisesRegex(ValueError, "SVG invalide : balise non fermée"):
                image.open_image(path)

    def test_palette_transparente_et_qualite_originale(self):
        png = self.root / "palette.png"
        with Image.new("P", (2, 1)) as source:
            source.putpalette([255, 0, 0, 0, 255, 0] + [0] * 762)
            source.putpixel((1, 0), 1)
            source.save(png, transparency=0)
        with image.open_image(png) as source:
            self.assertEqual(image.get_original_image_quality(source, default=81), 81)
            source.info["quality"] = 64
            self.assertEqual(image.get_original_image_quality(source), 64)
            jpeg = image.prepare_image_for_format(source, "jpg")
            self.assertEqual([jpeg.getpixel((x, 0)) for x in range(2)],
                             [(255, 255, 255), (0, 255, 0)])
            self.assertIs(image.prepare_image_for_format(source, "GIF"), source)
            webp = image.prepare_image_for_format(source, "webp")
            self.assertEqual([webp.getpixel((x, 0)) for x in range(2)],
                             [(255, 0, 0, 0), (0, 255, 0, 255)])
        with Image.new("LA", (1, 1), (70, 40)) as source:
            self.assertEqual(image.prepare_image_for_format(source, "WEBP").getpixel((0, 0)),
                             (70, 70, 70, 40))
        with Image.new("L", (1, 1), 70) as source:
            self.assertEqual(image.prepare_image_for_format(source, "WEBP").mode, "RGB")

    def test_reglages_encodage(self):
        self.assertEqual(image.image_save_options("JPG"), {"quality": 95, "subsampling": 0})
        self.assertEqual(image.image_save_options("JPEG", compression_mode="lossless", original_quality=80),
                         {"optimize": True, "quality": 80, "subsampling": 0})
        self.assertEqual(image.image_save_options("WEBP", compression_mode="lossy", quality=30),
                         {"quality": 30, "method": 4})
        self.assertEqual(image.image_save_options("TIFF"), {})
        with self.assertRaisesRegex(ValueError, "Mode de compression inconnu"):
            image.image_save_options("PNG", compression_mode="inconnu")

    def test_geometrie_recadrage_et_dimension_minimale(self):
        with Image.new("RGB", (1, 64), "red") as source:
            self.assertIs(image.resize_image(source, None, None), source)
            self.assertEqual(image.resize_image(source, None, 1).size, (1, 1))
            self.assertEqual(image.resize_image(source, 2, 2).getpixel((1, 1)), (255, 0, 0))
        with Image.new("RGB", (32, 4), "red") as source:
            self.assertEqual(image.resize_image(source, 1, None).size, (1, 1))
            self.assertEqual(image.resize_image(source, 4, 4).getpixel((3, 3)), (255, 0, 0))

    def test_lot_bilan_ignore_echec_exception_et_succes(self):
        reported = []
        reservations = []

        def process(path, index, *, reserved_paths, progress):
            self.assertEqual(progress.completed_files, index)
            reservations.append(reserved_paths)
            if path == "illisible":
                raise OSError("lecture refusée")
            outcomes = {"photo-a.png": True, "convertie.png": "skipped",
                        "échec.png": False, "photo-b.png": True}
            return outcomes[path], 12, 8

        result = batch.process_batch(
            ["photo-a.png", "convertie.png", "échec.png", "illisible", "photo-b.png"],
            process, label="Lot",
            success_status="Traité", interrupt_message="Interruption",
            report_error=lambda path, error: reported.append((path, str(error))),
        )
        self.assertEqual((result.success_count, result.skipped_count, result.error_count), (2, 1, 2))
        self.assertEqual((result.original_size, result.final_size), (24, 16))
        self.assertEqual(reported, [("illisible", "lecture refusée")])
        self.assertTrue(all(paths is reservations[0] for paths in reservations))

    def test_lot_interruption_et_propagation_avec_arret_progression(self):
        options = dict(label="Lot", success_status="Traité", interrupt_message="Arrêt demandé")
        for error in (KeyboardInterrupt(), OSError("refus")):
            progress = Progress(1)

            def process(*args, **kwargs):
                raise error

            with patch.object(batch, "Progress", return_value=progress):
                if isinstance(error, KeyboardInterrupt):
                    stats = batch.process_batch(["image"], process, **options)
                    self.assertEqual(stats.success_count, 0)
                    self.assertIn("Arrêt demandé", self.output.getvalue())
                else:
                    with self.assertRaisesRegex(OSError, "refus"):
                        batch.process_batch(["image"], process, **options)
            self.assertEqual(progress.status, "Interrompu")
            self.assertFalse(progress.refresh_thread.is_alive())

    def test_progression_octets_et_etapes(self):
        progress = Progress(2, 8, label="Images").start()
        self.addCleanup(progress.abort)
        reader = ProgressReader(io.BytesIO(b"abcdefgh"), progress)
        self.assertEqual(reader.read(3), b"abc")
        progress.update_item(0, item=self.root / "photo.png", status="Encodage", step=50)
        self.assertAlmostEqual(progress._ratio(), 0.25)
        self.assertEqual((reader.bytes_read, progress.processed_bytes), (3, 3))
        progress.complete_file(missing_bytes=1, item=self.root / "photo.png")
        self.assertAlmostEqual(progress._ratio(), 0.5)
        progress.update_external(75)
        progress.update_external(20)
        self.assertAlmostEqual(progress._ratio(), 0.75)
        self.assertEqual(reader.read(), b"defgh")
        self.assertEqual(reader.read(), b"")
        self.assertEqual((reader.bytes_read, progress.processed_bytes), (8, 8))
        progress.finish()
        self.assertFalse(progress.refresh_thread.is_alive())
        self.assertIn("Encodage | photo.png", self.output.getvalue())
        self.assertIn("100.0%", self.output.getvalue())

    def test_progression_inconnue_ascii_et_desactivee(self):
        class SortieAscii(io.StringIO):
            encoding = "ascii"

        with contextlib.redirect_stdout(SortieAscii()) as output:
            progress = Progress(None, label="Analyse").start()
            try:
                progress.advance(item="photo.png", status="Lecture")
                progress.set_item("photo.png", "Lecture")
                self.assertIsNone(progress._ratio())
                self.assertEqual(progress.full_block, "#")
                progress.finish()
            finally:
                progress.abort()
            self.assertIn("1 élément(s)", output.getvalue())
            self.assertIn("Lecture | photo.png", output.getvalue())
            self.assertFalse(progress.refresh_thread.is_alive())
        disabled = Progress(enabled=False).start()
        disabled.finish()
        disabled.abort()
        self.assertIsNone(disabled.refresh_thread)

    def test_progression_positionnement_sans_etape_remplace_ancienne_fraction(self):
        progress = Progress(4, enabled=False)
        progress.update_item(0, step=50)
        self.assertAlmostEqual(progress._ratio(), 0.125)
        progress.update_item(2, status="Deux fichiers traités")
        self.assertAlmostEqual(progress._ratio(), 0.5)

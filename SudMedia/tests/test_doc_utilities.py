"""Tests de Sud Weight, Duplicate, QR et de leurs utilitaires."""

import hashlib
import io
import json
import os
import sys
import zlib
from contextlib import redirect_stderr
from dataclasses import replace
from itertools import product
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia import folder_weight, qr_code_generator as qr, sud_duplicate
from SudMedia.tests.test_doc_documents import DocumentTestCase
from SudMedia.utils.duplicate import quarantine_duplicates, scan_duplicates
from SudMedia.utils.filesystem import collect_target_files, scan_folder
from SudMedia.utils.filesystem.paths import make_staging_folder, resolve_archive_output_path
from SudMedia.utils.filesystem.scanner import remove_output_from_entries
from SudMedia.utils.hashing import content_hash, difference_hash, file_crc32, hamming_distance
from SudMedia.utils.hashing.index import HammingIndex
from SudMedia.utils.metrics import ProcessingStats, analyze_size_change, print_processing_summary
from SudMedia.utils.metrics.quality import analyze_quality, normalize_quality, print_quality_analysis


class FolderWeightTests(DocumentTestCase):
    def run_weight(self, *args):
        with patch.object(sys, "argv", ["weight", *map(str, args)]):
            folder_weight.analyze_folder_weights(folder_weight.parse_cli_args())

    def test_explicit_depth_exclusion_and_top_largest_file(self):
        child = self.root / "documents"
        grandchild = child / "profond"
        hidden = self.root / ".git"
        grandchild.mkdir(parents=True)
        hidden.mkdir()
        (self.root / "petit.txt").write_bytes(b"1")
        (grandchild / "grand.txt").write_bytes(b"2" * 10)
        (hidden / "cache.txt").write_bytes(b"3" * 20)
        with patch("builtins.input", side_effect=AssertionError("Question inattendue")):
            self.run_weight("--dossier", self.root, "--no-interactive", "-d", 1, "-t", 1, "--exclude")
        output = self.output.getvalue()
        self.assertIn("documents/", output)
        self.assertNotIn("profond/", output)
        top = output.split("TOP 1", 1)[1]
        self.assertIn("grand.txt", top)
        self.assertNotIn("petit.txt", top)
        self.assertNotIn("cache.txt", top)
        self.assertRegex(output, r"Nombre de fichiers\s+: 2")

    def test_interactive_retries_invalid_depth_then_disables_top(self):
        with patch("builtins.input", side_effect=[f'"{self.root}"', "invalide", "-1", "0", "0", "non"]):
            self.run_weight()
        output = self.output.getvalue()
        self.assertIn("nombre entier valide", output)
        self.assertIn("supérieure ou égale", output)
        self.assertNotIn("DES FICHIERS LES PLUS LOURDS", output)

    def test_no_interactive_defaults_and_invalid_arguments(self):
        self.run_weight(self.root, "--no-interactive")
        self.assertIn("Aucune limite", self.output.getvalue())
        self.run_weight("--no-interactive")
        self.assertIn("Aucun dossier indiqué", self.output.getvalue())
        for args in (["--top", "-1"], ["--depth", "texte"], [self.root, "-p", self.root / "autre"]):
            with self.subTest(args=args), redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
                self.run_weight(*args)
            self.assertEqual(error.exception.code, 2)

    def test_inaccessible_folder_is_reported_in_summary(self):
        with patch.object(folder_weight.os, "scandir", side_effect=PermissionError("accès refusé")):
            self.run_weight(self.root, "--no-interactive")
        self.assertIn("Accès refusé", self.output.getvalue())
        self.assertRegex(self.output.getvalue(), r"Erreurs rencontrées\s+: 1")


class DuplicateCommandTests(DocumentTestCase):
    def make_duplicates(self):
        keeper, copy = (self.root / name for name in ("original.txt", "copie.txt"))
        for path, timestamp in ((keeper, 1000000000), (copy, 1000000010)):
            path.write_bytes(b"texte")
            os.utime(path, (timestamp, timestamp))
        return keeper, copy

    def test_declining_keeps_both_files_then_explicit_quarantine_tracks_original(self):
        keeper, copy = self.make_duplicates()
        with patch("builtins.input", return_value="non") as confirm:
            self.assertEqual(sud_duplicate.main([str(self.root)]), 0)
        confirm.assert_called_once()
        self.assertTrue(copy.is_file())
        quarantine = self.root / "quarantaine"
        with patch("builtins.input", side_effect=AssertionError("Question inattendue")):
            self.assertEqual(sud_duplicate.main([
                str(self.root), "--quarantine", str(quarantine), "--yes",
            ]), 0)
        self.assertFalse(copy.exists())
        self.assertEqual(keeper.read_bytes(), b"texte")
        record, = json.loads((quarantine / "manifest.json").read_text(encoding="utf-8"))["files"]
        self.assertEqual(Path(record["origine"]), copy)
        self.assertEqual(Path(record["conserve"]), keeper)
        self.assertEqual(Path(record["quarantaine"]).read_bytes(), b"texte")

    def test_visually_similar_images_are_reported_but_not_quarantined(self):
        first, second = self.root / "a.png", self.root / "b.bmp"
        for path in (first, second):
            Image.new("RGB", (4, 4), "red").save(path)
        (self.root / "abime.png").write_bytes(b"image illisible")
        quarantine = self.root / "quarantaine"
        self.assertEqual(sud_duplicate.main([
            str(self.root), "--similar", "--threshold", "0", "--yes", "--quarantine", str(quarantine),
        ]), 0)
        self.assertIn("distance max 0", self.output.getvalue())
        self.assertIn("Fichiers non analysés : 1", self.output.getvalue())
        self.assertFalse(quarantine.exists())
        report = scan_duplicates([self.root], similar=True)
        result = quarantine_duplicates(report.similar_groups, quarantine)
        self.assertEqual(result.moved_files, ())
        self.assertTrue(first.is_file())
        self.assertTrue(second.is_file())


class QRTests(DocumentTestCase):
    def test_rounded_modules_respect_colors_transparency_and_logo(self):
        output = self.root / "qr.png"
        logo = self.root / "logo.png"
        Image.new("RGB", (10, 10), "blue").save(logo)
        self.assertEqual(qr.main([
            "SudSuite", "-o", str(output), "--version", "2", "--box-size", "4", "--border", "3",
            "--rounded", "--fill-color", "red", "--back-color", "yellow", "--transparent",
            "--logo", str(logo), "--error-correction", "H",
        ]), 0)
        with Image.open(output) as image:
            self.assertEqual(image.size, (124, 124))
            self.assertEqual(image.getpixel((0, 0)), (255, 255, 0, 0))
            self.assertEqual(image.getpixel((62, 62)), (0, 0, 255, 255))
            colors = image.getcolors(maxcolors=image.width * image.height)
            self.assertIn((255, 0, 0, 255), {color for _, color in colors})

    def test_existing_output_is_preserved_unless_overwrite_requested(self):
        output = self.root / "qr.jpg"
        output.write_bytes(b"original")
        config = qr.QRCodeConfig("un texte", output, output_format="jpeg")
        generated = qr.generate_qr_code(config)
        self.assertNotEqual(generated, output)
        self.assertEqual(output.read_bytes(), b"original")
        self.assertEqual(qr.generate_qr_code(replace(config, allow_overwrite=True)), output)
        with Image.open(output) as image:
            self.assertEqual((image.format, image.mode), ("JPEG", "RGB"))

    def test_invalid_render_options_and_small_version_report_errors(self):
        output = self.root / "qr.png"
        config = qr.QRCodeConfig("texte", output)
        for options, message in (
            ({"output_format": "jpeg", "transparent": True}, "transparence"),
            ({"border": -1}, "marge"),
            ({"box_size": 41}, "modules"),
            ({"logo_ratio": float("nan")}, "ratio logo"),
            ({"data": "A" * 200, "version": 1}, "version QR choisie est trop petite"),
        ):
            with self.subTest(options=options), self.assertRaisesRegex(ValueError, message):
                qr.generate_qr_code(replace(config, **options))
        self.assertFalse(output.exists())
        self.assertEqual(qr.main(["texte", "-o", str(output), "--logo", str(self.root / "absent")]), 2)
        self.assertIn("Logo introuvable", self.output.getvalue())


class SharedUtilitiesTests(DocumentTestCase):
    def test_scan_reports_unreadable_file_and_filters_previous_output(self):
        source = self.root / "source.txt"
        archive = self.root / "archive.zip"
        unreadable = self.root / "interdit.txt"
        for path in (source, archive, unreadable):
            path.write_bytes(b"123")
        getsize = os.path.getsize

        def guarded_size(path):
            if Path(path) == unreadable:
                raise PermissionError("accès refusé")
            return getsize(path)

        with patch("SudMedia.utils.filesystem.scanner.os.path.getsize", side_effect=guarded_size):
            entries, size, errors = scan_folder(self.root, quiet=True)
        filtered, removed_size = remove_output_from_entries(entries, archive)
        self.assertEqual([entry.arcname for entry in filtered], [source.name])
        self.assertEqual((size, removed_size), (6, 3))
        self.assertEqual(errors, [(str(unreadable), "accès refusé")])
        messages = []
        self.assertEqual(collect_target_files([archive, "", self.root / "absent"], [".txt"], reporter=messages.append), [])
        self.assertEqual(len(messages), 2)

    def test_archive_path_resolution_and_staging_collision(self):
        archive = resolve_archive_output_path(self.root / "export.tar", self.root, "default.tar.xz", ".tar.xz")
        self.assertEqual(archive, self.root / "export.tar.xz")
        self.assertEqual(resolve_archive_output_path(self.root, self.root, "default.zip", ".zip"),
                         self.root / "default.zip")
        with self.assertRaises(FileExistsError):
            make_staging_folder(self.root, self.root)
        stage = make_staging_folder(self.root, self.root, allow_existing_final=True)
        self.assertEqual(stage.parent, self.root)
        self.assertFalse(stage.exists())

    def test_binary_visual_and_indexed_hashes(self):
        payload = b"123456789" * 120
        path = self.root / "source.bin"
        path.write_bytes(payload)
        self.assertEqual(content_hash(path), hashlib.sha256(payload).hexdigest())
        self.assertEqual(file_crc32(path, chunk_size=7), zlib.crc32(payload))
        index = HammingIndex()
        self.assertEqual(index.neighbors(0, 3), [])
        values = [0, 1, 3, 5, 6, 7, 3, 8, 15, 23]
        for offset, value in enumerate(values):
            index.add(value, offset)
        for value, distance in product(range(16), range(4)):
            expected = [i for i, candidate in enumerate(values) if (value ^ candidate).bit_count() <= distance]
            self.assertCountEqual(index.neighbors(value, distance), expected)
        first, second = self.root / "a.png", self.root / "b.png"
        for path, pixels in ((first, [0, 127, 255] * 2), (second, [255, 127, 0] * 2)):
            image = Image.new("L", (3, 2))
            image.putdata(pixels)
            image.save(path)
        self.assertEqual(hamming_distance(difference_hash(first, 2), difference_hash(second, 2)), 4)

    def test_metrics_show_skips_errors_growth_and_quality_boundaries(self):
        self.assertEqual(analyze_size_change(-1, 4).reduction_percent, 0)
        stats = ProcessingStats(3)
        stats.add_success(4, 8)
        stats.add_skipped()
        stats.add_error()
        print_processing_summary(stats, show_duration=False)
        self.assertIn("Fichiers ignorés : 1", self.output.getvalue())
        self.assertIn("Erreurs : 1", self.output.getvalue())
        self.assertIn("Augmentation", self.output.getvalue())
        self.assertNotIn("Temps écoulé", self.output.getvalue())
        self.assertEqual(normalize_quality(None, 62), 62)
        for value, risk in ((49, "ÉLEVÉ"), (50, "MODÉRÉ"), (79, "MODÉRÉ"), (80, "FAIBLE")):
            self.assertEqual(analyze_quality(value).risk_level, risk)
        print_quality_analysis(analyze_quality(80))
        self.assertIn("[Risque FAIBLE] Qualité 80/100", self.output.getvalue())

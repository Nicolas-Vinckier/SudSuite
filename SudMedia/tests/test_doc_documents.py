"""Tests des commandes de traitement des documents."""

import io
import runpy
import sys
import tempfile
import unittest
import zipfile
from contextlib import redirect_stderr
from pathlib import Path
from unittest.mock import patch

import pymupdf
from PIL import Image

from SudMedia import docx_optimizer, excel_to_pdf, launcher, pdf_to_image, sud_ocr
from SudMedia.tests.test_docx_optimizer import _create_docx
from SudMedia.utils.office import DocxOptimizationError, optimize_docx, verify_docx_package


class DocumentTestCase(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.output = io.StringIO()
        capture = patch("sys.stdout", self.output)
        capture.start()
        self.addCleanup(capture.stop)

    def make_pdf(self, name="source.pdf", *, pages=1, native=True):
        path = self.root / name
        with pymupdf.open() as document:
            for index in range(pages):
                page = document.new_page(width=200, height=100)
                if native and index == 0:
                    page.insert_text((35, 40), "Texte natif suffisamment long")
            document.save(path)
        return path


class DocxCommandTests(DocumentTestCase):
    def test_batch_continues_after_corrupt_document_and_preserves_existing_output(self):
        source = self.root / "source.docx"
        _create_docx(source)
        broken = self.root / "broken.docx"
        broken.write_bytes(b"pas un ZIP")
        destination = self.root / "resultats"
        destination.mkdir()
        existing = destination / "source_Optimized.docx"
        existing.write_bytes(b"ancien")
        original = source.read_bytes()
        self.assertEqual(docx_optimizer.main([
            str(broken), str(source), "-o", str(destination),
            "--mode", "aggressive", "--quality", "65", "--min-gain", "3",
        ]), 1)
        self.assertEqual(existing.read_bytes(), b"ancien")
        self.assertEqual(source.read_bytes(), original)
        new_file, = set(destination.iterdir()) - {existing}
        verify_docx_package(new_file)
        self.assertIn("gain min. : 3 %", self.output.getvalue())
        self.assertIn("Documents réussis     : 1", self.output.getvalue())

    def test_interactive_lossless_with_no_media(self):
        source = self.root / "source.docx"
        _create_docx(source, include_photo=False)
        with patch("builtins.input", side_effect=[f'"{source}"', "1"]):
            self.assertEqual(docx_optimizer.main([]), 0)
        output, = set(self.root.iterdir()) - {source}
        self.assertEqual(output.read_bytes(), source.read_bytes())
        self.assertIn("aucun changement utile", self.output.getvalue())

    def test_cancel_no_docx_and_invalid_parser_option(self):
        with patch("builtins.input", return_value=""):
            self.assertEqual(docx_optimizer.main([]), 0)
        self.assertEqual(docx_optimizer.main([str(self.root)]), 1)
        with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
            docx_optimizer.main(["--mode", "inconnu"])
        self.assertEqual(error.exception.code, 2)

    def test_invalid_package_without_media_leaves_no_output(self):
        source = self.root / "broken.docx"
        destination = self.root / "output.docx"
        _create_docx(source, include_photo=False, broken_relation=True)
        with self.assertRaisesRegex(DocxOptimizationError, "Relation interne cassée"):
            optimize_docx(source, destination)
        self.assertFalse(destination.exists())
        self.assertTrue(source.is_file())

    def test_invalid_parameters_and_incomplete_package(self):
        source = self.root / "incomplet.docx"
        with zipfile.ZipFile(source, "w") as archive:
            archive.writestr("[Content_Types].xml", "<Types/>")
        for options in ({"mode": "inconnu"}, {"jpeg_quality": 101}, {"min_savings_percent": -1}):
            with self.subTest(options=options), self.assertRaises(DocxOptimizationError):
                optimize_docx(source, **options)
        with self.assertRaisesRegex(DocxOptimizationError, "manquant"):
            verify_docx_package(source)


class PdfImageTests(DocumentTestCase):
    def test_multiple_pages_cropped_and_named_in_order(self):
        source = self.make_pdf(pages=2)
        with patch.object(sys, "argv", ["pdf2img", str(source)]), patch(
            "builtins.input", side_effect=["72", "o", "2", "", ""]
        ):
            pdf_to_image.main()
        files = sorted((self.root / "source_images").iterdir())
        self.assertEqual([path.stem for path in files], ["source_page_1", "source_page_2"])
        with Image.open(files[0]) as first, Image.open(files[1]) as second:
            self.assertLess(first.width, 200)
            self.assertLess(first.height, 100)
            self.assertEqual(second.size, (200, 100))
        self.assertIn("PDF convertis", self.output.getvalue())

    def test_batch_reserves_names_for_sources_with_same_stem(self):
        first = self.make_pdf()
        subdir = self.root / "copie"
        subdir.mkdir()
        second = self.make_pdf("copie/source.pdf", native=False)
        corrupt = self.root / "invalide.pdf"
        corrupt.write_bytes(b"pas un PDF")
        output = self.root / "images"
        output.mkdir()
        stats = pdf_to_image._convert_all(
            [str(path) for path in (first, corrupt, second)], "PNG", ".png", str(output), 72, False,
        )
        self.assertEqual((stats.success_count, stats.error_count), (2, 1))
        self.assertEqual(len(list(output.glob("source*.png"))), 2)
        self.assertEqual(stats.original_size, first.stat().st_size + second.stat().st_size)

    def test_cancellation_and_missing_input(self):
        source = self.make_pdf()
        with patch.object(sys, "argv", ["pdf2img", str(source)]), patch(
            "builtins.input", side_effect=["", "", "", "", "n"]
        ), self.assertRaises(SystemExit) as cancel:
            pdf_to_image.main()
        self.assertEqual(cancel.exception.code, 0)
        self.assertFalse((self.root / "source_images").exists())
        with patch.object(sys, "argv", ["pdf2img", str(self.root / "absent")]), self.assertRaises(
            SystemExit
        ) as missing:
            pdf_to_image.main()
        self.assertEqual(missing.exception.code, 1)

    def test_zero_dpi_uses_the_interactive_default(self):
        with patch("builtins.input", side_effect=["0", "", ""]):
            dpi, _, _, _ = pdf_to_image._ask_conversion_settings()
        self.assertEqual(dpi, 150)


class DocumentLauncherTests(DocumentTestCase):
    def test_catalog_lists_all_document_and_archive_commands(self):
        with patch.object(sys, "argv", ["SudMedia", "--list"]), self.assertRaises(SystemExit) as exit:
            runpy.run_module("SudMedia", run_name="__main__")
        self.assertEqual(exit.exception.code, 0)
        for key in ("pdf2img", "excel2pdf", "archive", "weight", "duplicate", "ocr", "docx", "qr"):
            with self.subTest(key=key):
                self.assertIn(f". {key} ", self.output.getvalue())

    def test_dispatch_forwards_arguments_and_propagates_exit_status(self):
        with patch("SudCore.launcher.run_module", return_value=2) as run:
            self.assertEqual(launcher.main(["archive", "--diagnostic"]), 2)
        run.assert_called_once_with("SudMedia.folder_compressor", ["--diagnostic"])
        self.assertEqual(launcher.main(["inconnu"]), 2)
        with patch("builtins.input", side_effect=["inconnu", "0"]):
            self.assertEqual(launcher.main([]), 0)
        self.assertIn("Choix invalide", self.output.getvalue())

    def test_excel_and_ocr_can_cancel_prompt(self):
        with patch("builtins.input", return_value=""):
            self.assertEqual(excel_to_pdf.main([]), 0)
            self.assertEqual(sud_ocr.main([]), 0)

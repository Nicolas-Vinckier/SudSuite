"""Tests OCR et tableurs avec moteurs externes simulés."""

import subprocess
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia import excel_to_pdf, sud_ocr
from SudMedia.tests.test_doc_documents import DocumentTestCase
from SudMedia.utils.ocr import TesseractBackend, extract_document, process_documents
from SudMedia.utils.ocr.backends import find_tesseract
from SudMedia.utils.office import OfficeConversionError, convert_spreadsheet_to_pdf
from SudMedia.utils.office import spreadsheet_pdf


class OCRTests(DocumentTestCase):
    def test_native_and_scanned_pages_preserve_order_and_render_at_requested_dpi(self):
        source = self.make_pdf(pages=2)
        executable = self.root / "tesseract.exe"
        executable.touch()

        def recognize(command, **kwargs):
            self.assertEqual(command[0], str(executable))
            self.assertEqual(command[2:5], ["stdout", "-l", "fra"])
            self.assertEqual(kwargs["timeout"], 300)
            with Image.open(command[1]) as image:
                self.assertEqual(image.size, (400, 200))
            return subprocess.CompletedProcess(command, 0, " Texte scanné \n", "")

        with patch("SudMedia.utils.ocr.backends.subprocess.run", side_effect=recognize) as run:
            self.assertEqual(sud_ocr.main([
                str(source), "-o", str(self.root), "--tesseract", str(executable),
                "--language", "fra", "--dpi", "144",
            ]), 0)
        run.assert_called_once()
        text = (self.root / "source_ocr.txt").read_text(encoding="utf-8")
        self.assertIn("Page 1 (texte PDF)", text)
        self.assertIn("Page 2 (ocr)", text)
        self.assertLess(text.index("Texte natif"), text.index("Texte scanné"))

    def test_missing_engine_rejects_scanned_page_but_extracts_native_document(self):
        scanned = self.make_pdf("scan.pdf", native=False)
        native = self.make_pdf()
        existing = self.root / "source_ocr.txt"
        existing.write_text("ancien", encoding="utf-8")
        result = process_documents([scanned, native], self.root, None)
        self.assertEqual([document.source_path for document in result.documents], [native])
        self.assertEqual(len(result.outputs), 1)
        self.assertNotEqual(result.outputs[0], existing)
        self.assertEqual(existing.read_text(encoding="utf-8"), "ancien")
        self.assertRegex(result.errors[0], "page 1 nécessite Tesseract")

    def test_tesseract_detection_and_process_errors(self):
        with patch("SudMedia.utils.ocr.backends.shutil.which", return_value=None):
            self.assertIsNone(find_tesseract())
            with self.assertRaisesRegex(RuntimeError, "introuvable"):
                TesseractBackend()
        executable = self.root / "tesseract.exe"
        executable.touch()
        backend = TesseractBackend(str(executable))
        for stderr, message in (("Langue absente", "Langue absente"), ("", "code 1")):
            with self.subTest(stderr=stderr), patch(
                "SudMedia.utils.ocr.backends.subprocess.run",
                return_value=subprocess.CompletedProcess([], 1, "", stderr),
            ), self.assertRaisesRegex(RuntimeError, message):
                backend.recognize(self.root / "image.png")

    def test_tesseract_timeout_is_reported_for_the_failed_document(self):
        executable = self.root / "tesseract.exe"
        executable.touch()
        image = self.root / "image.png"
        Image.new("RGB", (4, 4), "white").save(image)
        native = self.make_pdf()
        backend = TesseractBackend(str(executable), timeout=1)
        with patch("SudMedia.utils.ocr.backends.subprocess.run", side_effect=subprocess.TimeoutExpired("ocr", 1)):
            result = process_documents([image, native], self.root, backend)
        self.assertEqual(len(result.documents), 1)
        self.assertEqual(len(result.errors), 1)
        self.assertIn(image.name, result.errors[0])

    def test_svg_is_flattened_on_white_before_recognition(self):
        source = self.root / "source.svg"
        source.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"/>', encoding="utf-8")

        class Backend:
            def recognize(self, path, language):
                with Image.open(path) as image:
                    return str(image.getpixel((0, 0)))

        with patch("SudMedia.utils.ocr.engine.open_image", return_value=Image.new("RGBA", (2, 2))):
            document = extract_document(source, Backend())
        self.assertEqual(document.pages[0].text, "(255, 255, 255)")


class SpreadsheetTests(DocumentTestCase):
    def test_auto_fallback_preserves_existing_pdf_and_uses_isolated_profile(self):
        source = self.root / "L'année.xlsx"
        source.touch()
        payload = self.make_pdf().read_bytes()
        existing = self.root / "L'année.pdf"
        existing.write_bytes(b"ancien")

        def export(command, **kwargs):
            if command[0] == "powershell":
                self.assertIn("L''année.xlsx", command[-1])
                return subprocess.CompletedProcess(command, 1, "", "Excel indisponible")
            self.assertEqual(command[0], "soffice")
            self.assertTrue(any(arg.startswith("-env:UserInstallation=file:") for arg in command))
            self.assertEqual(kwargs["timeout"], 5)
            export_dir = Path(command[command.index("--outdir") + 1])
            (export_dir / existing.name).write_bytes(payload)
            return subprocess.CompletedProcess(command, 0, "", "")

        with patch.object(spreadsheet_pdf, "find_excel", return_value="powershell"), patch.object(
            spreadsheet_pdf, "find_soffice", return_value="soffice"
        ), patch.object(spreadsheet_pdf.subprocess, "run", side_effect=export) as run:
            result = convert_spreadsheet_to_pdf(source, self.root, timeout=5)
        self.assertEqual(run.call_count, 2)
        self.assertEqual(existing.read_bytes(), b"ancien")
        self.assertEqual(result.output.read_bytes(), payload)

    def test_auto_reports_both_engines_and_explicit_engine_reports_timeout(self):
        source = self.root / "source.ods"
        source.touch()
        with patch.object(spreadsheet_pdf, "find_excel", return_value="powershell"), patch.object(
            spreadsheet_pdf, "find_soffice", return_value=None
        ), patch.object(spreadsheet_pdf.subprocess, "run", side_effect=subprocess.TimeoutExpired("excel", 1)):
            with self.assertRaisesRegex(OfficeConversionError, "Excel.*expirée.*LibreOffice.*introuvable"):
                convert_spreadsheet_to_pdf(source, self.root, timeout=1)
            with self.assertRaisesRegex(OfficeConversionError, "expirée"):
                convert_spreadsheet_to_pdf(source, self.root, backend="excel", timeout=1)
        self.assertFalse((self.root / "source.pdf").exists())

    def test_excel_failure_does_not_publish_partial_pdf(self):
        source = self.root / "source.xlsm"
        source.touch()

        def fail_after_writing(command, **kwargs):
            script = command[-1]
            output_path = script.split("ExportAsFixedFormat(0, '", 1)[1].split("',", 1)[0]
            Path(output_path).write_bytes(b"PDF incomplet")
            return subprocess.CompletedProcess(command, 1, "", "export interrompu")

        with patch.object(spreadsheet_pdf, "find_excel", return_value="powershell"), patch.object(
            spreadsheet_pdf.subprocess, "run", side_effect=fail_after_writing
        ), self.assertRaisesRegex(OfficeConversionError, "export interrompu"):
            convert_spreadsheet_to_pdf(source, self.root, backend="excel")
        self.assertFalse((self.root / "source.pdf").exists())

    def test_invalid_source_and_backend(self):
        source = self.root / "source.txt"
        self.assertEqual(excel_to_pdf.main([str(self.root)]), 1)
        with self.assertRaisesRegex(OfficeConversionError, "introuvable"):
            convert_spreadsheet_to_pdf(source, self.root)
        source.touch()
        with self.assertRaisesRegex(OfficeConversionError, "Format"):
            convert_spreadsheet_to_pdf(source, self.root)
        source = source.with_suffix(".xls")
        source.touch()
        with self.assertRaisesRegex(OfficeConversionError, "moteur"):
            convert_spreadsheet_to_pdf(source, self.root, backend="inconnu")

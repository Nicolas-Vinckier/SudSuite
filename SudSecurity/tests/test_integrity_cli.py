import io
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

from SudCore.files import atomic_write_text
from SudSecurity import sud_integrity
from SudSecurity.integrity import load_manifest


class IntegrityCliTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "dossier à protéger"
        self.root.mkdir()
        atomic_write_text(self.root / "donnée.txt", "bonjour")
        self.manifest = self.root.parent / "inventaire.json"

    def run_cli(self, args, answers=()):
        output = io.StringIO()
        with redirect_stdout(output), patch("builtins.input", side_effect=answers):
            status = sud_integrity.main(args)
        return status, output.getvalue()

    def test_create_and_verify_with_options(self):
        status, output = self.run_cli(["create", str(self.root), "-o", str(self.manifest)])
        self.assertEqual(status, 0)
        self.assertIn("1 fichier(s) enregistrés", output)
        self.assertEqual(load_manifest(self.manifest)["file_count"], 1)

        args = ["verify", str(self.manifest), "--root", str(self.root)]
        status, output = self.run_cli(args)
        self.assertEqual(status, 0)
        self.assertIn("Intégrité confirmée", output)

        atomic_write_text(self.root / "nouveau.txt", "ajout")
        status, output = self.run_cli(args)
        self.assertEqual(status, 1)
        self.assertIn("Nouveaux : 1", output)
        self.assertIn("nouveau.txt", output)
        self.assertEqual(self.run_cli([*args, "--ignore-new"])[0], 0)

        atomic_write_text(self.root / "donnée.txt", "modifié")
        status, output = self.run_cli([*args, "--ignore-new"])
        self.assertEqual(status, 1)
        self.assertIn("Modifiés : 1", output)

    def test_interactive_create_and_verify(self):
        status, _ = self.run_cli([], [" 1 ", f'"{self.root}"'])
        self.assertEqual(status, 0)
        manifests = list(self.root.parent.glob("dossier à protéger_Integrity_*.json"))
        self.assertEqual(len(manifests), 1)
        self.assertRegex(manifests[0].name, r"_Integrity_\d{8}_\d{6}\.json$")
        status, output = self.run_cli([], ["2", str(manifests[0]), str(self.root)])
        self.assertEqual(status, 0)
        self.assertIn("Fichiers intacts : 1/1", output)

    def test_interactive_cancellation(self):
        self.run_cli(["create", str(self.root), "--output", str(self.manifest)])
        for answers in (["0"], ["1", "0"], ["2", ""], ["2", str(self.manifest), "0"]):
            with self.subTest(answers=answers):
                self.assertEqual(self.run_cli([], answers)[0], 0)
        self.assertEqual(list(self.root.parent.glob("*_Integrity_*.json")), [])

    def test_invalid_paths_and_unreadable_manifest(self):
        missing = str(self.root.parent / "absent")
        for args, message in (
            (["create", missing], "Dossier invalide"),
            (["verify", missing], "Manifeste introuvable"),
        ):
            with self.subTest(args=args):
                status, output = self.run_cli(args)
                self.assertEqual(status, 2)
                self.assertIn(message, output)

        atomic_write_text(self.manifest, "{")
        for root, message in ((missing, "Dossier invalide"), (str(self.root), "Manifeste JSON invalide")):
            with self.subTest(root=root):
                status, output = self.run_cli(["verify", str(self.manifest), "--root", root])
                self.assertEqual(status, 2)
                self.assertIn(message, output)

    def test_help_and_unknown_option(self):
        for args, stream, code, message in (
            (["verify", "--help"], redirect_stdout, 0, "--ignore-new"),
            (["create", "--inconnue"], redirect_stderr, 2, "--inconnue"),
        ):
            with self.subTest(args=args):
                output = io.StringIO()
                with redirect_stdout(io.StringIO()), stream(output), self.assertRaises(SystemExit) as stop:
                    sud_integrity.main(args)
                self.assertEqual(stop.exception.code, code)
                self.assertIn(message, output.getvalue())

    def test_create_reports_write_error(self):
        status, output = self.run_cli(["create", str(self.root), "-o", str(self.root)])
        self.assertEqual(status, 2)
        self.assertIn("Impossible de créer le manifeste", output)

    def test_verify_reports_read_error(self):
        self.run_cli(["create", str(self.root), "-o", str(self.manifest)])
        with patch("SudSecurity.integrity.manifest.load_manifest", side_effect=PermissionError):
            status, output = self.run_cli(["verify", str(self.manifest), "--root", str(self.root)])
        self.assertEqual(status, 2)
        self.assertIn("Impossible de vérifier le manifeste", output)

    def test_cli_wrapper_handles_interruptions(self):
        with (
            patch.object(sys, "argv", ["sud_integrity"]),
            patch("builtins.input", side_effect=KeyboardInterrupt),
            redirect_stdout(io.StringIO()) as output,
        ):
            self.assertEqual(sud_integrity.run_cli(sud_integrity.main), 130)
        self.assertIn("Interrompu", output.getvalue())

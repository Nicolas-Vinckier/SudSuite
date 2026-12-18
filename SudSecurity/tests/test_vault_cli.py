import builtins
import io
import runpy
import tempfile
import unittest
from contextlib import ExitStack, redirect_stdout
from pathlib import Path
from unittest.mock import patch

from SudCore.files import atomic_write_text


class TestVaultDependency(unittest.TestCase):
    def test_missing_dependency_is_reported_in_french(self):
        original_import = builtins.__import__

        def import_without_vault(name, *args, **kwargs):
            if name == "SudSecurity.vault":
                raise ModuleNotFoundError("cryptography", name="cryptography")
            return original_import(name, *args, **kwargs)

        for banner_error in (None, UnicodeEncodeError("ascii", "é", 0, 1, "encodage")):
            with (
                self.subTest(banner_error=banner_error),
                patch("builtins.__import__", side_effect=import_without_vault),
                patch("SudCore.console.print_banner", side_effect=banner_error),
                redirect_stdout(io.StringIO()) as output,
                self.assertRaises(SystemExit) as stop,
            ):
                runpy.run_module("SudSecurity.sud_vault_sync", run_name="__main__")
            self.assertEqual(stop.exception.code, 1)
            self.assertIn("La bibliothèque 'cryptography' est manquante", output.getvalue())


class VaultCliTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        try:
            from cryptography.fernet import Fernet  # noqa: F401
        except ModuleNotFoundError as error:
            if error.name != "cryptography":
                raise
            raise unittest.SkipTest("cryptography indisponible") from error
        from SudSecurity import sud_vault_sync

        cls.cli = sud_vault_sync

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.local = self.root / "données locales"
        self.cloud = self.root / "cloud"
        self.restored = self.root / "restauration"
        self.key = self.root / "clés" / "test.key"
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(patch.dict("os.environ", {"SUDSUITE_KEY": str(self.key), "USERNAME": ""}))
        self.output = io.StringIO()
        stack.enter_context(redirect_stdout(self.output))

    def test_full_menu_encrypt_decrypt_and_quit(self):
        atomic_write_text(self.local / "sous" / "secret.txt", "secret")
        with patch("builtins.input", side_effect=[
            " o ", "inconnue", "1", str(self.local), str(self.cloud),
            "2", str(self.cloud), str(self.restored), "0",
        ]):
            self.cli.main()
        self.assertTrue(self.key.is_file())
        self.assertTrue((self.cloud / "sous" / "secret.txt.sud").is_file())
        self.assertEqual((self.restored / "sous" / "secret.txt").read_text(encoding="utf-8"), "secret")
        output = self.output.getvalue()
        for message in (
            "Nouvelle clé", "Option invalide", "Fichiers traités : 1",
            "Taille totale traitée", "Taille totale restaurée", "Au revoir",
        ):
            self.assertIn(message, output)

    def test_existing_key_is_loaded_without_prompt(self):
        original = self.cli.create_key()
        with patch("builtins.input") as ask:
            loaded = self.cli.manage_key()
        ask.assert_not_called()
        self.assertEqual(loaded.decrypt(original.encrypt(b"secret")), b"secret")
        self.assertIn("Clé de chiffrement chargée", self.output.getvalue())

    def test_refusing_key_creation_exits(self):
        with patch("builtins.input", return_value=" n "), self.assertRaises(SystemExit) as stop:
            self.cli.manage_key()
        self.assertEqual(stop.exception.code, 1)
        self.assertFalse(self.key.exists())
        self.assertIn("Opération annulée", self.output.getvalue())

    def test_missing_sources_do_not_create_destinations(self):
        for mode, source, destination, message in (
            (self.cli.mode_encryption, self.local, self.cloud, "Dossier local introuvable"),
            (self.cli.mode_decryption, self.cloud, self.restored, "Dossier distant introuvable"),
        ):
            with self.subTest(mode=mode.__name__), patch("builtins.input", side_effect=[str(source), str(destination)]):
                mode(None)
                self.assertFalse(destination.exists())
                self.assertIn(message, self.output.getvalue())

    def test_decrypt_reports_corrupt_file_and_restores_valid_file(self):
        key = self.cli.create_key()
        atomic_write_text(self.local / "valide", "bonjour")
        self.cli.encrypt_tree(key, self.local, self.cloud, lambda _: None, self.fail)
        atomic_write_text(self.cloud / "corrompu.sud", "invalide")
        with patch("builtins.input", side_effect=[str(self.cloud), str(self.restored)]):
            self.cli.mode_decryption(key)
        self.assertEqual((self.restored / "valide").read_text(encoding="utf-8"), "bonjour")
        self.assertFalse((self.restored / "corrompu").exists())
        self.assertIn("Format de fichier chiffré non reconnu", self.output.getvalue())
        self.assertIn("Fichiers traités : 1", self.output.getvalue())

    def test_continuous_sync_saves_state_on_change_and_interrupt(self):
        self.cli.create_key()
        atomic_write_text(self.local / "secret", "bonjour")
        with (
            patch("builtins.input", side_effect=["3", str(self.local), str(self.cloud), "0"]),
            patch.object(self.cli.time, "sleep", side_effect=[None, KeyboardInterrupt]) as sleep,
            patch.object(self.cli, "save_state", wraps=self.cli.save_state) as save,
            patch.object(self.cli, "print_banner", side_effect=UnicodeEncodeError("ascii", "é", 0, 1, "encodage")),
        ):
            self.cli.main()
        self.assertEqual(sleep.call_count, 2)
        self.assertEqual(save.call_count, 2)
        self.assertIn("secret", self.cli.load_state(self.local))
        self.assertTrue((self.cloud / "secret.sud").exists())
        self.assertIn("Ajout chiffré : secret", self.output.getvalue())
        self.assertIn("État sauvegardé", self.output.getvalue())

    def test_sync_errors_are_displayed(self):
        self.cli.report_sync_event("sync_error", "corrompu.sud", ValueError("illisible"))
        self.assertIn("Erreur de synchronisation sur 'corrompu.sud': illisible", self.output.getvalue())

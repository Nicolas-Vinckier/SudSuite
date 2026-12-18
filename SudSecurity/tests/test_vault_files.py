import os
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

try:
    from cryptography.fernet import Fernet
except ModuleNotFoundError as error:
    if error.name != "cryptography":
        raise
    raise unittest.SkipTest("cryptography indisponible") from error

from SudCore.files import atomic_write_bytes
from SudSecurity.vault import MAGIC, VaultError, crypto, decrypt_file, encrypt_file


class VaultFileValidationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.vault_file = self.root / "source.sud"
        self.target = self.root / "restauration.bin"
        self.key = Fernet(Fernet.generate_key())

    def write_vault(self, payload):
        atomic_write_bytes(self.vault_file, lambda stream: stream.write(payload))

    def frame(self, clear):
        token = self.key.encrypt(clear)
        return struct.pack(">I", len(token)) + token

    def test_invalid_framing_keeps_existing_destination_intact(self):
        original = b"contenu precedent"
        atomic_write_bytes(self.target, lambda stream: stream.write(original))
        first = self.frame(struct.pack(">QB", 0, 0) + b"premier bloc")
        final = self.frame(struct.pack(">QB", 0, 1) + b"dernier bloc")
        for data, message in (
            (MAGIC + first, "tronqué"),
            (MAGIC + final + b"reste", "Données inattendues"),
            (MAGIC + self.frame(b""), "En-tête de bloc invalide"),
            (MAGIC + self.frame(struct.pack(">QB", 0, 2)), "En-tête de bloc invalide"),
        ):
            with self.subTest(message=message, data=data[:20]):
                self.write_vault(data)
                with self.assertRaisesRegex(VaultError, message):
                    decrypt_file(self.key, self.vault_file, self.target)
                self.assertEqual(self.target.read_bytes(), original)
                self.assertEqual(list(self.root.glob(".*.tmp")), [])

    def test_transfer_sizes_and_key_saved_at_configured_path(self):
        source = self.root / "source.bin"
        content = b"\x00\xffTest"
        atomic_write_bytes(source, lambda stream: stream.write(content))
        key_path = self.root / "clés" / "test.key"
        with patch.dict(os.environ, {crypto.KEY_ENV_VARIABLE: str(key_path), "USERNAME": ""}):
            self.assertIsNone(crypto.load_key())
            key = crypto.create_key()
            loaded = crypto.load_key()
        self.assertEqual(encrypt_file(key, source, self.vault_file), self.vault_file.stat().st_size)
        self.assertEqual(decrypt_file(loaded, self.vault_file, self.target), len(content))
        self.assertEqual(self.target.read_bytes(), content)

    def test_windows_acl_invoked_even_if_chmod_fails(self):
        path = self.root / "test.key"
        with (
            patch.object(crypto.sys, "platform", "win32"),
            patch.dict(os.environ, {"USERNAME": "testeur"}),
            patch.object(crypto.os, "chmod", side_effect=OSError) as chmod,
            patch.object(crypto.subprocess, "run") as run,
        ):
            crypto.restrict_permissions(path)
        chmod.assert_called_once_with(path, 0o600)
        run.assert_called_once_with(
            ["icacls", str(path), "/inheritance:r", "/grant:r", "testeur:F"],
            capture_output=True,
            check=False,
        )

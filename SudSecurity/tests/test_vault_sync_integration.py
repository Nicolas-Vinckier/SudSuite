import os
import tempfile
import unittest
from pathlib import Path

try:
    from cryptography.fernet import Fernet
except ModuleNotFoundError as error:
    if error.name != "cryptography":
        raise
    raise unittest.SkipTest("cryptography indisponible") from error

from SudCore.files import atomic_write_json, atomic_write_text
from SudSecurity.vault import VaultError, decrypt_file, encrypt_file, sync


class VaultSyncIntegrationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.local = self.root / "local"
        self.cloud = self.root / "cloud"
        self.source = self.local / "sous" / "fichier.txt"
        self.encrypted = self.cloud / "sous" / "fichier.txt.sud"
        self.relative = "sous/fichier.txt"
        self.key = Fernet(Fernet.generate_key())
        self.events = []

    def step(self, state):
        self.events.clear()
        return sync.sync_step(self.key, self.local, self.cloud, state, lambda *event: self.events.append(event))

    def test_nested_updates_in_both_directions_then_local_deletion(self):
        atomic_write_text(self.source, "première version")
        state = {}
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.ADD_ENCRYPTED, self.relative)])
        sync.save_state(self.local, state)
        state = sync.load_state(self.local)
        self.assertFalse(self.step(state))

        updated = state[self.relative]["local_mtime"] + 10
        atomic_write_text(self.source, "modification locale")
        os.utime(self.source, (updated, updated))
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.UPDATE_ENCRYPTED, self.relative)])
        output = self.root / "lecture.txt"
        decrypt_file(self.key, self.encrypted, output)
        self.assertEqual(output.read_text(encoding="utf-8"), "modification locale")

        updated = state[self.relative]["cloud_mtime"] + 10
        atomic_write_text(output, "modification distante")
        encrypt_file(self.key, output, self.encrypted)
        os.utime(self.encrypted, (updated, updated))
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.UPDATE_DECRYPTED, self.relative)])
        self.assertEqual(self.source.read_text(encoding="utf-8"), "modification distante")
        self.source.unlink()
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.DELETE_CLOUD, self.relative)])
        self.assertFalse(self.encrypted.exists())
        self.assertEqual(state, {})

    def test_existing_pair_is_recorded_even_with_epoch_timestamp(self):
        atomic_write_text(self.source, "initial")
        os.utime(self.source, (0, 0))
        state = {}
        encrypt_file(self.key, self.source, self.encrypted)
        self.assertTrue(self.step(state))
        self.assertEqual(state[self.relative]["local_mtime"], 0)
        self.assertEqual(self.events, [])
        self.assertFalse(self.step(state))

        atomic_write_text(self.source, "actualisé")
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.UPDATE_ENCRYPTED, self.relative)])

    def test_failed_transfer_can_be_retried(self):
        state = {}
        atomic_write_text(self.encrypted, "corrompu")
        self.assertFalse(self.step(state))
        self.assertEqual(state, {})
        self.assertFalse(self.source.exists())
        self.assertEqual(self.events[0], (sync.ADD_DECRYPTED, self.relative))
        event, path, error = self.events[1]
        self.assertEqual((event, path), (sync.SYNC_ERROR, self.relative))
        self.assertIsInstance(error, VaultError)

        repaired = self.root / "réparé.txt"
        atomic_write_text(repaired, "réparé")
        encrypt_file(self.key, repaired, self.encrypted)
        self.assertTrue(self.step(state))
        self.assertEqual(self.events, [(sync.ADD_DECRYPTED, self.relative)])
        self.assertEqual(self.source.read_text(encoding="utf-8"), "réparé")

    def test_scans_ignore_missing_roots_and_unmanaged_files(self):
        self.assertEqual(sync.scan_local_files(self.local), {})
        self.assertEqual(sync.scan_cloud_files(self.cloud), {})
        for name in (".git/ignoré.sud", "node_modules/ignoré.sud", "__pycache__/ignoré.sud", ".écriture.tmp"):
            atomic_write_text(self.local / name, "ignoré")
            atomic_write_text(self.cloud / name, "ignoré")
        atomic_write_text(self.cloud / "sans-extension", "ignoré")
        atomic_write_text(self.local / sync.STATE_FILE, "invalide")
        self.assertEqual(sync.load_state(self.local), {})
        atomic_write_json(self.local / sync.STATE_FILE, ["invalide"])
        self.assertEqual(sync.load_state(self.local), {})
        self.assertFalse(self.step({}))
        self.assertEqual(self.events, [])

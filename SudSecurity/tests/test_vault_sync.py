import shutil
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

try:
    import cryptography  # noqa: F401
except ImportError:  # logique de synchronisation testée sans la vraie bibliothèque
    fernet_stub = types.ModuleType("cryptography.fernet")
    fernet_stub.Fernet = object
    fernet_stub.InvalidToken = type("InvalidToken", (Exception,), {})
    package_stub = types.ModuleType("cryptography")
    package_stub.fernet = fernet_stub
    sys.modules.setdefault("cryptography", package_stub)
    sys.modules.setdefault("cryptography.fernet", fernet_stub)

from SudSecurity.vault import sync


def fake_transfer(_fernet, src, dst):
    Path(dst).parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dst)
    return Path(src).stat().st_size


class SyncStepTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.local = Path(self.temp.name) / "local"
        self.cloud = Path(self.temp.name) / "cloud"
        self.local.mkdir()
        self.cloud.mkdir()
        self.events = []
        for name in ("encrypt_file", "decrypt_file"):
            patcher = mock.patch.object(sync, name, fake_transfer)
            patcher.start()
            self.addCleanup(patcher.stop)

    def step(self, state):
        return sync.sync_step(None, str(self.local), str(self.cloud), state, lambda *a: self.events.append(a))

    def test_new_local_file_is_sent_to_cloud(self):
        (self.local / "a.txt").write_text("x", encoding="utf-8")
        state = {}
        self.assertTrue(self.step(state))
        self.assertTrue((self.cloud / "a.txt.sud").exists())
        self.assertIn("a.txt", state)
        self.assertEqual(self.events, [(sync.ADD_ENCRYPTED, "a.txt")])
        self.assertFalse(self.step(state))

    def test_new_cloud_file_is_restored_locally(self):
        (self.cloud / "b.txt.sud").write_text("y", encoding="utf-8")
        state = {}
        self.assertTrue(self.step(state))
        self.assertEqual((self.local / "b.txt").read_text(encoding="utf-8"), "y")
        self.assertEqual(self.events, [(sync.ADD_DECRYPTED, "b.txt")])

    def test_cloud_deletion_removes_local_copy(self):
        (self.local / "a.txt").write_text("x", encoding="utf-8")
        state = {}
        self.step(state)
        (self.cloud / "a.txt.sud").unlink()
        self.assertTrue(self.step(state))
        self.assertFalse((self.local / "a.txt").exists())
        self.assertNotIn("a.txt", state)

    def test_forgotten_paths_are_dropped_from_state(self):
        state = {"ghost.txt": {"local_mtime": 1.0, "cloud_mtime": 1.0}}
        self.assertTrue(self.step(state))
        self.assertEqual(state, {})

    def test_state_file_and_temporary_files_are_ignored(self):
        (self.local / sync.STATE_FILE).write_text("{}", encoding="utf-8")
        (self.local / ".x.tmp").write_text("t", encoding="utf-8")
        self.assertEqual(sync.scan_local_files(str(self.local)), {})

    def test_state_roundtrip(self):
        sync.save_state(str(self.local), {"a": {"local_mtime": 1.0, "cloud_mtime": 2.0}})
        self.assertEqual(sync.load_state(str(self.local)), {"a": {"local_mtime": 1.0, "cloud_mtime": 2.0}})


if __name__ == "__main__":
    unittest.main()

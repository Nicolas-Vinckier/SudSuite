import json
import os
import tempfile
import time
import unittest
from contextlib import ExitStack
from datetime import datetime
from pathlib import Path
from unittest.mock import patch

from SudGit.folder_sync import engine, scan, state, trash
from SudGit.folder_sync.models import FileInfo, SyncStats


class FolderStorageTests(unittest.TestCase):
    def setUp(self):
        patches = ExitStack()
        self.addCleanup(patches.close)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        base = Path(directory.name)
        self.left, self.right = base / "left", base / "right"
        self.left.mkdir()
        self.right.mkdir()
        patches.enter_context(patch.object(state, "STATE_DIR", base / "state"))
        self.output = patches.enter_context(patch.object(engine, "safe_print"))

    def put(self, root, name, content, mtime=1_000_000_000):
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
        os.utime(path, (mtime, mtime))
        return path

    def test_scans_ignore_directories_and_report_metadata(self):
        kept = self.put(self.left, "sub/visible", "texte")
        self.put(self.left, "sub/.git/hidden", "ignoré", 1_100_000_000)
        files = scan.scan_folder(self.left, {".git"})
        relative = Path("sub/visible")
        metadata = kept.stat()
        self.assertEqual(files, {
            relative: FileInfo(relative, metadata.st_size, metadata.st_ctime_ns, metadata.st_mtime_ns),
        })
        self.assertEqual(scan.quick_signature(self.left, {".git"}), (
            1, metadata.st_size, metadata.st_mtime_ns, metadata.st_ctime_ns,
        ))
        self.assertEqual(scan.quick_signature(self.right, set()), (0, 0, 0, 0))
        absent = self.left / "absent"
        with self.assertRaises(FileNotFoundError):
            scan.scan_folder(absent, set())
        with self.assertRaisesRegex(OSError, "Dossier inaccessible"):
            scan.quick_signature(absent, set())

    def test_state_round_trip_dry_run_and_corruption(self):
        self.put(self.right, "fichier", "abc")
        files = scan.scan_folder(self.right, set())
        path = state.state_file_for(self.left, self.right)
        self.assertEqual(state.load_state(self.left, self.right), {})
        state.save_state(self.left, self.right, {}, files, dry_run=True)
        self.assertFalse(path.exists())
        state.save_state(self.left, self.right, {}, files)
        data = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(data["left"], str(self.left))
        self.assertEqual(data["right"], str(self.right))
        self.assertRegex(data["updated_at"], r"^\d{4}-\d{2}-\d{2} ")
        actual = state.load_state(self.left, self.right)
        info = files[Path("fichier")]
        self.assertEqual(actual, {"fichier": {
            "size": info.size, "created_ns": info.created_ns, "modified_ns": info.modified_ns,
        }})
        path.write_text('{"left": "x"}', encoding="utf-8")
        self.assertEqual(state.load_state(self.left, self.right), {})
        for invalid in ("[]", '{"files": null}', '{"files": ["fichier"]}'):
            with self.subTest(invalid=invalid), patch.object(state, "safe_print") as output:
                path.write_text(invalid, encoding="utf-8")
                self.assertEqual(state.load_state(self.left, self.right), {})
                self.assertIn("illisible, ignoré", output.call_args.args[0])

    def test_direction_and_metadata_selection(self):
        for prefer, expected in (("left", "gauche"), ("right", "droite"), ("newer", "droite")):
            with self.subTest(prefer=prefer):
                left = self.put(self.left, "partagé", "gauche")
                right = self.put(self.right, "partagé", "droite", 1_100_000_000)
                stats = engine.run_once(self.left, self.right, set(), prefer, False, False)
                self.assertEqual(stats.changes, 1)
                self.assertEqual(left.read_text(encoding="utf-8"), expected)
                self.assertEqual(right.read_text(encoding="utf-8"), expected)
                self.assertIn("Bilan SudFolder Sync", "\n".join(call.args[0] for call in self.output.call_args_list))
        with self.assertRaisesRegex(ValueError, "Sens de synchronisation invalide"):
            engine.sync_once(self.left, self.right, set(), direction="invalide")

    def test_failed_copy_is_reported_and_leaves_prior_state_intact(self):
        state.save_state(self.left, self.right, {}, {})
        path = state.state_file_for(self.left, self.right)
        original = path.read_bytes()
        self.put(self.left, "a.txt", "a")
        self.put(self.right, "b.txt", "b")
        copy_file = engine.copy_file

        def copy_with_failure(source, target, dry_run):
            if source.name == "a.txt":
                raise PermissionError("accès refusé")
            copy_file(source, target, dry_run=dry_run)

        with patch.object(engine, "copy_file", side_effect=copy_with_failure):
            stats = engine.run_once(self.left, self.right, set(), "newer", False, False, verbose=False)
        self.assertEqual(stats, SyncStats(copied_right_to_left=1, errors=1))
        self.assertEqual((self.left / "b.txt").read_text(encoding="utf-8"), "b")
        self.assertFalse((self.right / "a.txt").exists())
        self.assertEqual(path.read_bytes(), original)

    def test_bidirectional_delete_on_right_with_preview_and_manifest(self):
        for root in (self.left, self.right):
            self.put(root, "sous dossiers/retrait", "récupérable")
            self.put(root, "garder", "témoin")
        engine.sync_once(self.left, self.right, set())
        removed = self.left / "sous dossiers/retrait"
        removed.unlink()
        for simulate in (True, False):
            with self.subTest(simulate=simulate):
                stats = engine.sync_once(
                    self.left, self.right, set(), propagate_deletes=True, dry_run=simulate,
                    labels=("Source", "Destination"),
                )
                self.assertEqual(stats.deleted_right, 1)
                self.assertEqual((self.right / removed.relative_to(self.left)).exists(), simulate)
                self.assertEqual((state.STATE_DIR / "deletion_plans").exists(), not simulate)
        manifest = next((state.STATE_DIR / "deletion_plans").rglob("*.txt"))
        self.assertIn("Destination", manifest.read_text(encoding="utf-8"))
        recovered = next((state.STATE_DIR / "trash").rglob("retrait"))
        self.assertEqual(recovered.read_text(encoding="utf-8"), "récupérable")
        self.assertFalse((self.right / "sous dossiers").exists())

    def test_total_deletion_on_right_is_blocked(self):
        for root in (self.left, self.right):
            self.put(root, " unique", "donnée")
        engine.sync_once(self.left, self.right, set(), verbose=False)
        (self.left / " unique").unlink()
        with self.assertRaisesRegex(RuntimeError, "côté Droite"):
            engine.sync_once(self.left, self.right, set(), propagate_deletes=True, verbose=False)
        self.assertTrue((self.right / " unique").is_file())

    def test_archive_rejects_changed_missing_and_already_archived_files(self):
        path = self.put(self.left, "sous/suppression", "source")
        relative = path.relative_to(self.left)
        info = scan.scan_folder(self.left, set())[relative]
        recovery = state.STATE_DIR / "backup"
        with self.assertRaisesRegex(OSError, "modifié ou inaccessible"):
            trash.archive_file(info, self.right, "right", recovery)
        self.put(self.left, relative, "autres", 1_100_000_000)
        with self.assertRaisesRegex(OSError, "modifié ou inaccessible"):
            trash.archive_file(info, self.left, "left", recovery)
        path.write_text("source modifiée", encoding="utf-8")
        with self.assertRaisesRegex(OSError, "modifié ou inaccessible"):
            trash.archive_file(info, self.left, "left", recovery)
        path.write_text("source", encoding="utf-8")
        info = scan.scan_folder(self.left, set())[relative]
        collision = self.put(recovery, Path("left") / relative, "existant")
        with self.assertRaises(FileExistsError):
            trash.archive_file(info, self.left, "left", recovery)
        self.assertEqual(collision.read_text(encoding="utf-8"), "existant")
        collision.unlink()
        self.put(self.left, "sous/autre", "garder")
        trash.archive_file(info, self.left, "left", recovery)
        self.assertTrue((self.left / "sous/autre").is_file())
        self.assertEqual(collision.read_text(encoding="utf-8"), "source")

    def test_cleanup_only_removes_expired_run_directories(self):
        pair = state.state_file_for(self.left, self.right).stem
        root = state.STATE_DIR / "trash" / pair
        old = self.put(root, "ancien/fichier", "récupérable").parent
        recent = self.put(root, "récent/fichier", "récupérable").parent
        marker = self.put(root, "notes", "info")
        unrelated = self.put(root.parent, "autre/ancien/fichier", "récupérable").parent
        past = time.time() - 3 * 86400
        for directory in (old, unrelated):
            os.utime(directory, (past, past))
        trash.cleanup_expired_trash(self.left, self.right, 2)
        self.assertFalse(old.exists())
        self.assertTrue(recent.exists())
        self.assertTrue(marker.is_file())
        self.assertTrue(unrelated.exists())

    def test_manifest_collision_refuses_overwrite(self):
        path = self.put(self.left, "fichier", "donnée")
        planned = [("left", scan.scan_folder(self.left, set())[path.relative_to(self.left)])]
        with patch.object(trash, "datetime") as clock, patch.object(trash.uuid, "uuid4") as uuid:
            clock.now.return_value = datetime(2026, 1, 1, 12)
            uuid.return_value.hex = "00000000"
            manifest, _ = trash.write_deletion_manifest(self.left, self.right, planned, False)
            original = manifest.read_bytes()
            with self.assertRaises(FileExistsError):
                trash.write_deletion_manifest(self.left, self.right, planned, False)
        self.assertEqual(manifest.read_bytes(), original)


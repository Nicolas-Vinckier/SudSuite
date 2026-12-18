import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from SudGit import sud_folder_sync as sync
from SudGit.folder_sync import engine, live, models, scan, state, trash


class DeletionSafetyTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        base = Path(self.temp.name)
        self.left = base / "left"
        self.right = base / "right"
        self.left.mkdir()
        self.right.mkdir()
        self.state = base / "state"
        state_patch = patch.object(state, "STATE_DIR", self.state)
        state_patch.start()
        self.addCleanup(state_patch.stop)

    def seed(self, names):
        for root in (self.left, self.right):
            for name in names:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(name, encoding="utf-8")
                os.utime(path, (1000000000, 1000000000))
        state.save_state(
            self.left,
            self.right,
            scan.scan_folder(self.left, set()),
            scan.scan_folder(self.right, set()),
        )

    def run_sync(self):
        return engine.sync_once(
            self.left, self.right, set(), propagate_deletes=True, verbose=False
        )

    def test_deletion_has_manifest_and_recoverable_file(self):
        self.seed(["keep.txt", "nested/remove.md"])
        (self.right / "nested/remove.md").unlink()
        stats = self.run_sync()
        self.assertEqual(stats.deleted_left, 1)
        self.assertFalse((self.left / "nested/remove.md").exists())
        manifest = next((self.state / "deletion_plans").rglob("*.txt"))
        self.assertIn("left | nested", manifest.read_text(encoding="utf-8"))
        self.assertEqual(
            next((self.state / "trash").rglob("remove.md")).read_text(encoding="utf-8"),
            "nested/remove.md",
        )

    def test_total_disappearance_blocks_without_changing_state(self):
        self.seed(["a.txt", "b.txt"])
        (self.right / "a.txt").unlink()
        (self.right / "b.txt").unlink()
        state_before = state.state_file_for(self.left, self.right).read_bytes()
        with self.assertRaisesRegex(RuntimeError, "Suppression totale bloquée"):
            self.run_sync()
        self.assertTrue((self.left / "a.txt").exists())
        self.assertEqual(state.state_file_for(self.left, self.right).read_bytes(), state_before)
        manifest = next((self.state / "deletion_plans").rglob("*.txt"))
        self.assertIn("left | a.txt", manifest.read_text(encoding="utf-8"))

    def test_dry_run_keeps_files(self):
        self.seed(["keep.txt", "remove.txt"])
        (self.right / "remove.txt").unlink()
        stats = engine.sync_once(
            self.left, self.right, set(), dry_run=True,
            propagate_deletes=True, verbose=False,
        )
        self.assertEqual(stats.deleted_left, 1)
        self.assertTrue((self.left / "remove.txt").exists())
        self.assertFalse((self.state / "trash").exists())

    def test_manifest_exists_before_first_move(self):
        self.seed(["keep.txt", "remove.txt"])
        (self.right / "remove.txt").unlink()
        actual_archive = trash.archive_file

        def check_then_archive(*args):
            self.assertEqual(len(list((self.state / "deletion_plans").rglob("*.txt"))), 1)
            return actual_archive(*args)

        with patch.object(engine, "archive_file", side_effect=check_then_archive):
            self.run_sync()

    def check_one_way(self, direction):
        source, destination = (self.left, self.right) if direction == "left-to-right" else (self.right, self.left)
        (source / "shared.txt").write_text("source", encoding="utf-8")
        (destination / "shared.txt").write_text("newer destination", encoding="utf-8")
        os.utime(source / "shared.txt", (1000000000, 1000000000))
        os.utime(destination / "shared.txt", (1100000000, 1100000000))
        (source / "source-only.txt").write_text("copy me", encoding="utf-8")
        (destination / "destination-only.txt").write_text("leave me", encoding="utf-8")
        stats = engine.sync_once(
            self.left, self.right, set(), direction=direction,
            prefer="right" if direction == "left-to-right" else "left", verbose=False,
        )
        self.assertEqual((destination / "shared.txt").read_text(), "source")
        self.assertEqual((source / "shared.txt").read_text(), "source")
        self.assertEqual((destination / "source-only.txt").read_text(), "copy me")
        self.assertFalse((source / "destination-only.txt").exists())
        self.assertTrue((destination / "destination-only.txt").exists())
        self.assertEqual(stats.changes, 2)
        reverse_copies = stats.copied_right_to_left if direction == "left-to-right" else stats.copied_left_to_right
        self.assertEqual(reverse_copies, 0)
        repeated = engine.sync_once(self.left, self.right, set(), direction=direction, verbose=False)
        self.assertEqual(repeated.changes, 0)

    def test_left_to_right_source_is_authoritative(self):
        self.check_one_way("left-to-right")

    def test_right_to_left_source_is_authoritative(self):
        self.check_one_way("right-to-left")

    def test_one_way_deletes_only_destination_and_restores_missing_destination(self):
        for direction in ("left-to-right", "right-to-left"):
            with self.subTest(direction=direction):
                self.seed(["keep.txt", "removed-source.txt", "removed-destination.txt"])
                source, destination = (self.left, self.right) if direction == "left-to-right" else (self.right, self.left)
                (source / "removed-source.txt").unlink()
                (destination / "removed-destination.txt").unlink()
                stats = engine.sync_once(
                    self.left, self.right, set(), direction=direction,
                    propagate_deletes=True, verbose=False,
                )
                self.assertFalse((destination / "removed-source.txt").exists())
                self.assertTrue((source / "removed-destination.txt").exists())
                self.assertTrue((destination / "removed-destination.txt").exists())
                self.assertEqual(stats.changes, 2)
                source_deletes = stats.deleted_left if direction == "left-to-right" else stats.deleted_right
                self.assertEqual(source_deletes, 0)
                manifest = max((self.state / "deletion_plans").rglob("*.txt"), key=lambda p: p.stat().st_mtime_ns)
                self.assertNotIn("removed-destination.txt", manifest.read_text(encoding="utf-8"))

    def test_one_way_dry_run_writes_nothing(self):
        self.seed(["keep.txt", "remove.txt"])
        (self.left / "remove.txt").unlink()
        (self.left / "new.txt").write_text("new")
        state_before = state.state_file_for(self.left, self.right).read_bytes()
        stats = engine.sync_once(
            self.left, self.right, set(), direction="left-to-right",
            propagate_deletes=True, dry_run=True, verbose=False,
        )
        self.assertEqual(stats.changes, 2)
        self.assertFalse((self.right / "new.txt").exists())
        self.assertTrue((self.right / "remove.txt").exists())
        self.assertFalse((self.state / "trash").exists())
        self.assertFalse((self.state / "deletion_plans").exists())
        self.assertEqual(state.state_file_for(self.left, self.right).read_bytes(), state_before)

    def test_one_way_total_deletion_stays_blocked(self):
        self.seed(["a.txt"])
        (self.left / "a.txt").unlink()
        with self.assertRaisesRegex(RuntimeError, "Suppression totale bloquée"):
            engine.sync_once(self.left, self.right, set(), direction="left-to-right", propagate_deletes=True, verbose=False)
        self.assertTrue((self.right / "a.txt").exists())

    def test_destination_only_files_survive_repeated_delete_runs(self):
        for direction in ("left-to-right", "right-to-left"):
            with self.subTest(direction=direction):
                source, destination = (self.left, self.right) if direction == "left-to-right" else (self.right, self.left)
                name = direction + ".txt"
                (destination / name).write_text("destination only")
                for _ in range(2):
                    engine.sync_once(self.left, self.right, set(), direction=direction, propagate_deletes=True, verbose=False)
                self.assertTrue((destination / name).exists())
                self.assertFalse((source / name).exists())


class ConfigurationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.config_path = Path(self.temp.name) / "config.json"

    def test_missing_default_config_uses_default_labels(self):
        with patch.object(sync, "DEFAULT_CONFIG_PATH", self.config_path):
            self.assertEqual(sync.load_labels(), ("Gauche", "Droite"))

    def test_custom_labels_loaded_from_default_config(self):
        self.config_path.write_text(json.dumps({"left_label": "serveur", "right_label": "local"}), encoding="utf-8-sig")
        with patch.object(sync, "DEFAULT_CONFIG_PATH", self.config_path):
            self.assertEqual(sync.load_labels(), ("serveur", "local"))

    def test_partial_config_keeps_other_default(self):
        self.config_path.write_text('{"left_label": "serveur"}', encoding="utf-8")
        self.assertEqual(sync.load_labels(self.config_path), ("serveur", "Droite"))

    def test_missing_explicit_config_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "Configuration illisible"):
            sync.load_labels(self.config_path)

    def test_invalid_config_is_an_error(self):
        for config in ("{", "[]", '{"left_label": null}', '{"right_label": " "}', '{"left_label": "a\\nb"}'):
            with self.subTest(config=config):
                self.config_path.write_text(config, encoding="utf-8")
                with self.assertRaises(ValueError):
                    sync.load_labels(self.config_path)

    def test_labels_in_stats_and_compact_output(self):
        with patch.object(engine, "safe_print") as output:
            engine.print_stats(models.SyncStats(), 0, ("serveur", "local"))
        self.assertIn("serveur -> local", "\n".join(call.args[0] for call in output.call_args_list))
        line = live.compact_status_line(1, "ok", models.SyncStats(), models.SyncStats(), 0, 10, 5, ("serveur", "local"))
        self.assertIn("serveur>local", line)

    def test_cli_passes_direction_and_labels_to_once_and_live(self):
        self.config_path.write_text('{"left_label": "serveur", "right_label": "local"}', encoding="utf-8")
        base = Path(self.temp.name)
        left, right = base / "left", base / "right"
        left.mkdir()
        right.mkdir()
        for mode in ("once", "live"):
            with self.subTest(mode=mode), patch.object(sync, "run_" + mode) as run, patch.object(sync, "safe_print"), patch.object(sync.os, "system"), patch.object(sync.sys, "argv", [
                "sud_folder_sync.py", str(left), str(right), "--" + mode,
                "--direction", "right-to-left", "--config", str(self.config_path),
            ]):
                sync.main()
                self.assertEqual(run.call_args.kwargs["direction"], "right-to-left")
                self.assertEqual(run.call_args.kwargs["labels"], ("serveur", "local"))



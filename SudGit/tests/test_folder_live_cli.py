import io
import os
import runpy
import tempfile
import unittest
from contextlib import ExitStack, redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import call, patch

from SudGit import sud_folder_sync as cli
from SudGit.folder_sync import live, state
from SudGit.folder_sync.models import DEFAULT_EXCLUDED_DIRS, SyncStats


class LiveTests(unittest.TestCase):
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
        self.output = patches.enter_context(patch.object(live, "safe_print"))

    def test_verbose_live_copies_skips_unchanged_then_copies_new_file(self):
        (self.left / "initial.txt").write_text("premier", encoding="utf-8")
        waits = iter((False, True, None))

        def next_pass(seconds):
            self.assertEqual(seconds, 11)
            step = next(waits)
            self.assertEqual((self.right / "initial.txt").read_text(encoding="utf-8"), "premier")
            if step is True:
                (self.left / "nouveau.txt").touch()
            if step is None:
                raise KeyboardInterrupt

        with (
            patch.object(live.time, "sleep", side_effect=next_pass),
            patch.object(live, "run_once", wraps=live.run_once) as run,
            patch("SudGit.folder_sync.engine.safe_print"),
            self.assertRaises(KeyboardInterrupt),
        ):
            live.run_live(self.left, self.right, set(), "newer", False, 11, False)
        self.assertEqual(run.call_count, 2)
        self.assertTrue((self.right / "nouveau.txt").is_file())
        messages = "\n".join(call.args[0] for call in self.output.call_args_list)
        self.assertIn("synchro ignorée", messages)
        self.assertIn("Passage n°3", messages)

    def test_compact_live_retries_errors_with_identical_metadata(self):
        with (
            patch.object(live, "run_once", side_effect=[SyncStats(errors=1), SyncStats(copied_right_to_left=1)]) as run,
            patch.object(live.time, "sleep", side_effect=[None, None, KeyboardInterrupt]) as sleep,
            patch.object(live.shutil, "get_terminal_size", return_value=os.terminal_size((300, 24))),
            self.assertRaises(KeyboardInterrupt),
        ):
            live.run_live(
                self.left, self.right, {".git"}, "right", True, 2, True, compact=True,
                trash_retention_days=7, direction="right-to-left", labels=("Serveur", "Local"),
            )
        self.assertEqual(sleep.call_args_list, [call(1), call(1), call(1)])
        self.assertEqual(run.call_count, 2)
        run.assert_called_with(
            self.left, self.right, {".git"}, "right", True, True, verbose=False,
            trash_retention_days=7, direction="right-to-left", labels=("Serveur", "Local"),
        )
        lines = [entry.args[0] for entry in self.output.call_args_list]
        self.assertIn("next 2/2s", lines[0])
        self.assertIn("Terminé avec erreur(s)", lines[0])
        self.assertIn("next 1/2s", lines[1])
        self.assertIn("total chg:1 err:1", lines[2])
        self.assertIn("Local>Serveur:1", lines[2])
        self.assertEqual(lines[-1], "")

    def test_compact_renderer_limits_width_and_erases_previous_text(self):
        with patch.object(live.shutil, "get_terminal_size", side_effect=[
            os.terminal_size((80, 24)), os.terminal_size((8, 24)), os.terminal_size((30, 24)),
        ]):
            renderer = live.CompactRenderer()
            renderer.close()
            self.output.assert_not_called()
            renderer.render("1234567890\nabcdefghijk")
            renderer.render("fin")
            renderer.close()
        self.assertEqual(self.output.call_args_list, [
            call("\r1234567890 abcdefgh", end="", flush=True),
            call("\rfin" + " " * 16, end="", flush=True),
            call(""),
        ])

    def test_live_status_precedence(self):
        for stats, status in (
            (SyncStats(errors=1, conflicts=1, deleted_left=1), "Terminé avec erreur(s)"),
            (SyncStats(conflicts=1, deleted_left=1), "Terminé avec conflit(s)"),
            (SyncStats(deleted_right=1), "Changements synchronisés"),
            (SyncStats(unchanged=1), "Scan complet, aucun changement"),
        ):
            with self.subTest(stats=stats):
                self.assertEqual(live._status_for(stats), status)


class FolderCliTests(unittest.TestCase):
    def setUp(self):
        patches = ExitStack()
        self.addCleanup(patches.close)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        base = Path(directory.name).resolve()
        self.left, self.right = base / "left", base / "right"
        self.left.mkdir()
        self.right.mkdir()
        patches.enter_context(patch.object(cli, "DEFAULT_CONFIG_PATH", base / "absent.json"))
        patches.enter_context(patch.object(cli.os, "system"))
        patches.enter_context(patch.object(cli, "print_banner"))
        self.output = patches.enter_context(patch.object(cli, "safe_print"))

    def run_main(self, *args):
        with patch.object(cli.sys, "argv", ["sud_folder_sync", *args]):
            cli.main()

    def test_interactive_paths_mode_and_direction_retry(self):
        with (
            patch("builtins.input", side_effect=[
                "", f' "{self.left}" ', str(self.right), "x", "2", "0", "1", " OUI ",
            ]),
            patch.object(cli, "run_once") as once,
        ):
            self.run_main("--exclude-dir", "ignored", "--exclude-dir", "cache", "--delete")
        once.assert_called_once_with(
            self.left, self.right, DEFAULT_EXCLUDED_DIRS | {"ignored", "cache"}, "newer", True, True,
            trash_retention_days=30, direction="left-to-right", labels=("Gauche", "Droite"),
        )
        messages = "\n".join(call.args[0] for call in self.output.call_args_list)
        for text in ("Choix invalide", "Gauche -> Droite", "Propagation des suppressions active", "Mode test actif"):
            self.assertIn(text, messages)

    def test_interactive_live_interval_and_dry_run(self):
        for answer, interval in (("", 60), ("3", 10), ("invalide", 60), ("24", 24)):
            with (
                self.subTest(answer=answer),
                patch("builtins.input", side_effect=[str(self.left), str(self.right), "", "2", answer, "n"]),
                patch.object(cli, "run_live") as run,
            ):
                self.run_main()
                run.assert_called_once_with(
                    self.left, self.right, DEFAULT_EXCLUDED_DIRS, "newer", False, interval, False,
                    False, 30, direction="both", labels=("Gauche", "Droite"),
                )

    def test_explicit_interval_is_honored_when_live_is_selected_interactively(self):
        with patch("builtins.input", side_effect=["2"]) as ask, patch.object(cli, "run_live") as run:
            self.run_main(str(self.left), str(self.right), "--interval", "19")
        self.assertEqual(ask.call_count, 1)
        self.assertEqual(run.call_args.args[5], 19)

    def test_explicit_live_options_and_alias(self):
        with patch("builtins.input") as ask, patch.object(cli, "run_live") as run:
            self.run_main(
                str(self.left), str(self.right), "--mode", "live", "--interval", "1",
                "--prefer", "right", "--test", "--compact", "--trash-retention-days", "4",
            )
        ask.assert_not_called()
        run.assert_called_once_with(
            self.left, self.right, DEFAULT_EXCLUDED_DIRS, "right", True, 10, False,
            True, 4, direction="both", labels=("Gauche", "Droite"),
        )

    def test_cli_rejects_invalid_options_and_invalid_roots(self):
        child = self.left / "child"
        child.mkdir()
        for args, code, message in (
            (["--live", "--once"], 2, "--once"),
            (["--trash-retention-days", "0"], 2, "--trash-retention-days"),
            (["--direction", "invalide"], 2, "invalide"),
            ([str(self.left), str(self.left), "--once"], 1, "doivent être différents"),
            ([str(self.left), str(child), "--once"], 1, "imbriqués"),
            ([str(child), str(self.left), "--once"], 1, "imbriqués"),
            ([str(self.left), str(child / "absent"), "--once"], 1, "n'existe pas"),
        ):
            with (
                self.subTest(args=args),
                redirect_stderr(io.StringIO()) as stderr,
                self.assertRaises(SystemExit) as exit_context,
            ):
                self.run_main(*args)
            self.assertEqual(exit_context.exception.code, code)
            self.assertIn(message, stderr.getvalue() if code == 2 else self.output.call_args.args[0])

    def test_main_reports_interrupt_and_leaves_eof_to_cli_wrapper(self):
        with patch.object(cli, "run_live", side_effect=KeyboardInterrupt):
            self.run_main(str(self.left), str(self.right), "--live")
        self.assertIn("Arrêt demandé", self.output.call_args.args[0])
        with patch("builtins.input", side_effect=EOFError), self.assertRaises(EOFError):
            self.run_main()

    def test_package_entry_points_pass_help_and_eof_to_the_caller(self):
        for tool, args, expected, message in (
            ("folder", ["--help"], 0, "--trash-retention-days"),
            ("folder", [], 130, "Interrompu"),
            ("git", [], 130, "Interrompu"),
        ):
            with (
                self.subTest(tool=tool, args=args),
                patch.dict(cli.sys.modules),
                patch.object(cli.sys, "argv", ["SudGit", tool, *args]),
                patch("builtins.input", side_effect=EOFError),
                patch("SudCore.console.print_banner"),
                redirect_stdout(io.StringIO()) as stdout,
                self.assertRaises(SystemExit) as exit_context,
            ):
                cli.sys.modules.pop(f"SudGit.sud_{tool}_sync", None)
                runpy.run_module("SudGit", run_name="__main__")
            self.assertEqual(exit_context.exception.code, expected)
            self.assertIn(message, stdout.getvalue())


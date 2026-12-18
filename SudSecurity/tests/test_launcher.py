import io
import runpy
import sys
import unittest
from contextlib import redirect_stdout
from unittest.mock import call, patch

from SudSecurity import launcher


class LauncherTests(unittest.TestCase):
    def test_list_help_and_unknown_tool(self):
        for argument, status in (("--list", 0), ("-h", 0), ("absent", 2)):
            with self.subTest(argument=argument), redirect_stdout(io.StringIO()) as output:
                self.assertEqual(launcher.main([argument]), status)
                self.assertIn("Sud Vault Sync", output.getvalue())
                self.assertIn("Sud Integrity", output.getvalue())
                if status:
                    self.assertIn("Outil inconnu : absent", output.getvalue())

    def test_dispatch_forwards_arguments_and_exit_status(self):
        with patch("SudCore.launcher.run_module", return_value=2) as run:
            self.assertEqual(launcher.main(["integrity", "verify", "--ignore-new"]), 2)
        run.assert_called_once_with("SudSecurity.sud_integrity", ["verify", "--ignore-new"])

    def test_interactive_selection_and_return_to_menu(self):
        with (
            patch("builtins.input", side_effect=["inconnu", "1", "", "2", "", "0"]),
            patch("SudCore.launcher.run_module", return_value=0) as run,
            redirect_stdout(io.StringIO()) as output,
        ):
            self.assertEqual(launcher.main([]), 0)
        self.assertEqual(
            run.call_args_list,
            [call("SudSecurity.sud_vault_sync", ()), call("SudSecurity.sud_integrity", ())],
        )
        self.assertIn("Choix invalide", output.getvalue())
        self.assertIn("À bientôt", output.getvalue())

    def test_package_entry_point_preserves_exit_code(self):
        with (
            patch.object(sys, "argv", ["SudSecurity", "absent"]),
            redirect_stdout(io.StringIO()) as output,
            self.assertRaises(SystemExit) as stop,
        ):
            runpy.run_module("SudSecurity", run_name="__main__", alter_sys=True)
        self.assertEqual(stop.exception.code, 2)
        self.assertIn("Outil inconnu : absent", output.getvalue())

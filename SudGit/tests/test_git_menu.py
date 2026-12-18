import tempfile
import unittest
from contextlib import ExitStack
from pathlib import Path
from unittest.mock import call, patch

from SudGit import sud_git_sync as cli
from SudGit.git_sync import config, emojis


class GitMenuTests(unittest.TestCase):
    def setUp(self):
        patches = ExitStack()
        self.addCleanup(patches.close)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        patches.enter_context(patch.object(config, "CONFIG_FILE", self.root / "cfg.json"))
        self.output = patches.enter_context(patch.object(cli, "safe_print"))
        self.addCleanup(emojis.E.update, emojis.E.copy())

    def printed(self):
        return "\n".join(call.args[0] for call in self.output.call_args_list)

    def test_configuration_menu_persists_all_edits(self):
        project = self.root / ("projet-" + "x" * 50)
        (project / ".git").mkdir(parents=True)
        other = self.root / "autre"
        (other / ".git").mkdir(parents=True)
        config.save_config({**config.default_config(), "use_emojis": True})
        with (
            patch("builtins.input", side_effect=[
                "invalide", "1", f'"{project}"', "",
                "1", str(project), "branche-configurée-très-longue",
                "4", "1", "  develop  ",
                "5", "2", "6", "-3", "7",
                "3", str(self.root), "3", str(self.root),
                "2", "2", "0",
            ]),
            patch.object(cli, "detect_repo_branch", return_value="branche-détectée-très-longue"),
        ):
            cli.configure_repos()

        self.assertEqual(config.load_config(), {
            "depots": [{"chemin": str(project), "branche": "develop"}],
            "intervalle": 10, "parallelisme": 1, "use_emojis": False,
        })
        for message in (
            "Option invalide", "..."+str(project)[-45:], " (auto)", "branche-configu...",
            "déjà configuré", "Scan terminé", "Dépôt supprimé", "Désactivés",
        ):
            self.assertIn(message, self.printed())

    def test_rejected_entries_leave_configuration_untouched(self):
        project = self.root / "ordinaire"
        project.mkdir()
        original = {"depots": [{"chemin": str(project), "branche": "main"}]}
        config.save_config(original)
        before = (self.root / "cfg.json").read_bytes()
        with patch("builtins.input", side_effect=[
            "1", "0", "1", str(self.root / "absent"), "1", str(project), "n",
            "2", "0", "2", "abc", "4", "2", "4", "0",
            "3", "", "3", str(self.root / "absent"),
            "5", "0", "6", "abc", "0",
        ]):
            cli.configure_repos()
        self.assertEqual((self.root / "cfg.json").read_bytes(), before)
        for message in ("n'existe pas", "Entrée invalide", "Numéro invalide", "dossier valide"):
            self.assertIn(message, self.printed())

    def test_empty_menu_allows_adding_non_git_with_confirmation(self):
        with patch("builtins.input", side_effect=["2", "4", "1", str(self.root), " O ", "", "0"]):
            cli.configure_repos()
        self.assertEqual(config.load_config()["depots"], [{"chemin": str(self.root), "branche": ""}])
        self.assertIn("Aucun dépôt à supprimer", self.printed())
        self.assertIn("Aucun dépôt à modifier", self.printed())

    def test_scan_error_keeps_configuration(self):
        with (
            patch("builtins.input", side_effect=["3", str(self.root), "0"]),
            patch.object(cli, "scan_parent_folder", side_effect=PermissionError("accès refusé")),
        ):
            cli.configure_repos()
        self.assertIn("Erreur lors du scan : accès refusé", self.printed())
        self.assertFalse((self.root / "cfg.json").exists())

    def test_sync_reports_result_and_limits_workers_to_repo_count(self):
        cli.run_sync()
        cli.run_continuous_sync()
        self.assertIn("Aucun dépôt configuré", self.printed())
        entries = [{"chemin": "a"}, {"chemin": "b"}]
        config.save_config({"depots": entries, "parallelisme": 30})
        with patch.object(cli, "sync_all") as run:
            def complete(repos, workers, report):
                self.assertEqual((repos, workers), (entries, 2))
                report(True, ["premier dépôt", "à jour"])
                return 1, 1, 2.5

            run.side_effect = complete
            cli.run_sync()
        self.assertIn("premier dépôt", self.printed())
        self.assertIn("mis à jour : 1", self.printed())
        self.assertIn("ignorés  : 1", self.printed())
        self.assertIn("2.5s", self.printed())

    def test_continuous_mode_repeats_until_interrupted(self):
        config.save_config({"depots": [{"chemin": "a"}], "intervalle": 17})
        with (
            patch.object(cli, "run_sync") as sync,
            patch.object(cli.time, "sleep", side_effect=[None, KeyboardInterrupt]) as sleep,
            self.assertRaises(KeyboardInterrupt),
        ):
            cli.run_continuous_sync()
        self.assertEqual(sync.call_count, 2)
        self.assertEqual(sleep.call_args_list, [call(17), call(17)])
        self.assertIn("Itération n°2", self.printed())

    def test_main_dispatches_and_recovers_from_action_error(self):
        with (
            patch.object(cli, "print_banner") as banner,
            patch.object(cli.os, "system"),
            patch.object(cli, "run_sync", side_effect=OSError("lecture impossible")) as once,
            patch.object(cli, "run_continuous_sync") as continuous,
            patch.object(cli, "configure_repos") as configure,
            patch("builtins.input", side_effect=["1", "2", "3", "x", "0"]),
        ):
            cli.main()
        banner.assert_called_once_with("SudGitSync")
        for action in (once, continuous, configure):
            action.assert_called_once_with()
        for message in ("lecture impossible", "Choix invalide", "Merci"):
            self.assertIn(message, self.printed())

    def test_main_handles_interrupt_and_leaves_eof_to_cli_wrapper(self):
        for error in (KeyboardInterrupt, EOFError):
            with (
                self.subTest(error=error),
                patch.object(cli.os, "system"),
                patch.object(cli, "print_banner"),
                patch("builtins.input", side_effect=[error, "0"]),
            ):
                if error is KeyboardInterrupt:
                    with self.assertRaises(SystemExit) as exit_context:
                        cli.main()
                    self.assertEqual(exit_context.exception.code, 0)
                    self.assertIn("Interruption détectée", self.printed())
                else:
                    with self.assertRaises(EOFError):
                        cli.main()


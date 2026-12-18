import os
import shutil
import subprocess
import tempfile
import unittest
from contextlib import ExitStack
from pathlib import Path
from unittest.mock import Mock, patch

from SudGit import sud_git_sync as cli
from SudGit.git_sync import config, emojis, git, repos, sync


class GitConfigurationTests(unittest.TestCase):
    def setUp(self):
        original = emojis.E.copy()
        self.addCleanup(emojis.E.update, original)

    def test_corrupt_config_and_write_error(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config.json"
            with patch.object(config, "CONFIG_FILE", path), patch.object(config, "safe_print") as output:
                for invalid in ("{", "[]"):
                    with self.subTest(invalid=invalid):
                        path.write_text(invalid, encoding="utf-8")
                        self.assertEqual(config.load_config(), config.default_config())
                        self.assertIn("Fichier corrompu", output.call_args.args[0])
                with patch.object(config, "atomic_write_json", side_effect=PermissionError("accès refusé")):
                    config.save_config(config.default_config())
                self.assertIn("Erreur lors de la sauvegarde", output.call_args.args[0])
                self.assertEqual(path.read_text(encoding="utf-8"), "[]")

    def test_config_preserves_explicit_emoji_setting_and_shared_table(self):
        with tempfile.TemporaryDirectory() as directory:
            with patch.object(config, "CONFIG_FILE", Path(directory) / "config.json"):
                for enabled in (False, True):
                    with self.subTest(enabled=enabled):
                        config.save_config({"use_emojis": enabled, "parallelisme": 2})
                        self.assertEqual(config.load_config(), {
                            "use_emojis": enabled, "parallelisme": 2, "depots": [], "intervalle": 60,
                        })
                        self.assertIs(cli.E, emojis.E)
                        self.assertEqual(cli.E["SUCCESS"], "✅" if enabled else "[OK]")

    def test_add_update_and_scan_parent(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory) / "projets"
            for name in ("conservé", "nouveau", "ordinaire/imbriqué"):
                (parent / name / ".git").mkdir(parents=True)
            (parent / "fichier").touch()
            entries = []
            kept = str(parent / "conservé")
            self.assertFalse(repos.add_or_update_repo(entries, kept, "main"))
            self.assertTrue(repos.add_or_update_repo(entries, kept, "dev"))
            missing = {"chemin": str(parent / "retiré"), "branche": "main"}
            external = {"chemin": str(Path(directory) / "ailleurs"), "branche": ""}
            result, found, added, removed = repos.scan_parent_folder([*entries, missing, external], str(parent))
            self.assertEqual((found, added, removed), (2, 1, 1))
            self.assertCountEqual(result, [
                {"chemin": kept, "branche": "dev"}, external,
                {"chemin": str(parent / "nouveau"), "branche": ""},
            ])
            self.assertEqual(repos.scan_parent_folder(result, str(parent)), (result, 2, 0, 0))


class GitCommandTests(unittest.TestCase):
    def test_command_output_and_process_failure(self):
        with patch.object(git.subprocess, "run") as process:
            process.return_value = subprocess.CompletedProcess([], 0, " main\n", "")
            self.assertEqual(git.run_git_command("repo", "branch --show-current"), (True, "main"))
            process.assert_called_once_with(
                ["git", "branch", "--show-current"], cwd="repo", capture_output=True, text=True, check=False,
            )
            process.return_value = subprocess.CompletedProcess([], 1, "", " erreur\n")
            self.assertEqual(git.run_git_command("repo", ["status"]), (False, "erreur"))
            process.side_effect = FileNotFoundError("git absent")
            self.assertEqual(git.run_git_command("repo", ["status"]), (False, "git absent"))

    def test_remote_head_fallback_and_current_branch_fallback(self):
        with patch.object(git, "run_git_command", side_effect=[(True, ""), (True, "origin/feature/été")]):
            self.assertEqual(git._remote_head_branch("repo"), "feature/été")
        with patch.object(git, "run_git_command", side_effect=[(False, ""), (True, "origin/HEAD")]):
            self.assertIsNone(git._remote_head_branch("repo"))
        with patch.object(git, "run_git_command", side_effect=[(False, ""), (True, "dev")]):
            self.assertEqual(git.detect_current_branch("repo"), "dev")
        with patch.object(git, "run_git_command", return_value=(True, "")):
            self.assertIsNone(git._local_preferred_branch("repo"))

    def test_remote_preference_ignores_other_remotes_and_namespaced_branches(self):
        branches = "fork/SudBranch\norigin/HEAD -> origin/main\norigin/topic/main\norigin/dev"
        with patch.object(git, "run_git_command", return_value=(True, branches)):
            self.assertEqual(git._remote_preferred_branch("repo"), "dev")

    def test_stash_creation_handles_clean_status_and_failures(self):
        for responses, expected in (
            ([(True, "")], (True, None)),
            ([(False, "accès refusé")], (False, None)),
            ([(True, "?? test"), (False, "échec")], (False, None)),
            ([(True, "?? test"), (True, ""), (True, "stash étranger")], (False, None)),
        ):
            with self.subTest(responses=responses):
                with patch.object(git, "run_git_command", side_effect=responses) as command:
                    self.assertEqual(git.push_custom_stash("repo"), expected)
                self.assertEqual(command.call_count, len(responses))

    def test_pop_requires_the_exact_stash_subject(self):
        self.assertEqual(git.pop_custom_stash("repo", None), (True, "Aucun stash à restaurer."))
        for response, message in (
            ((False, "erreur"), "Impossible"),
            ((True, ""), "Impossible"),
            ((True, "stash@{0}: On main: autre sudgit-stash-abcd"), "Stash introuvable"),
        ):
            with self.subTest(response=response):
                with patch.object(git, "run_git_command", return_value=response) as command:
                    ok, output = git.pop_custom_stash("repo", "sudgit-stash-abcd")
                self.assertFalse(ok)
                self.assertIn(message, output)
                command.assert_called_once_with("repo", ["stash", "list"])


@unittest.skipUnless(shutil.which("git"), "git requis")
class LocalGitSyncTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.env = {
            **os.environ,
            "GIT_AUTHOR_NAME": "Tests SudGit", "GIT_AUTHOR_EMAIL": "tests@example.invalid",
            "GIT_COMMITTER_NAME": "Tests SudGit", "GIT_COMMITTER_EMAIL": "tests@example.invalid",
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_TERMINAL_PROMPT": "0",
            "GIT_ALLOW_PROTOCOL": "file",
        }
        patches = ExitStack()
        self.addCleanup(patches.close)
        patches.enter_context(patch.dict(os.environ, self.env))
        self.seed = self.root / "source"
        self.seed.mkdir()
        self.git(self.seed, "init", "-b", "main")
        self.git(self.seed, "config", "commit.gpgsign", "false")
        (self.seed / "initial.txt").write_text("initial", encoding="utf-8")
        self.git(self.seed, "add", "initial.txt")
        self.git(self.seed, "commit", "-m", "Initial")
        self.local = self.root / "copie locale"
        self.git(self.root, "clone", str(self.seed), str(self.local))

    def git(self, cwd, *args):
        process = subprocess.run(
            ["git", *args], cwd=cwd, env=self.env, check=True, capture_output=True, text=True,
        )
        return process.stdout.strip()

    def advance_remote(self):
        (self.seed / "distant.txt").write_text("mise à jour", encoding="utf-8")
        self.git(self.seed, "add", "distant.txt")
        self.git(self.seed, "commit", "-m", "Mise à jour")
        return self.git(self.seed, "rev-parse", "HEAD")

    def test_detects_origin_head_then_preferred_branches_then_checkout(self):
        self.git(self.local, "branch", "SudBranch")
        self.assertEqual(git.detect_repo_branch(self.local), "main")
        self.git(self.local, "symbolic-ref", "--delete", "refs/remotes/origin/HEAD")
        self.assertEqual(git.detect_repo_branch(self.local), "main")
        self.git(self.local, "remote", "remove", "origin")
        self.assertEqual(git.detect_repo_branch(self.local), "SudBranch")
        self.git(self.local, "branch", "-D", "SudBranch")
        self.git(self.local, "branch", "-m", "feature/saisie")
        self.assertEqual(git.detect_repo_branch(self.local), "feature/saisie")
        self.git(self.local, "checkout", "--detach")
        self.git(self.local, "branch", "-D", "feature/saisie")
        self.assertEqual(git.detect_current_branch(self.local), "HEAD")
        self.assertEqual(git.detect_repo_branch(self.local), "Inconnue")

    def test_sync_restores_original_branch_changes_and_existing_stash(self):
        self.git(self.local, "checkout", "-b", "travail")
        (self.local / "autre.txt").touch()
        self.git(self.local, "stash", "push", "-u", "-m", "stash personnel")
        older_stash = self.git(self.local, "stash", "list")
        tracked = self.local / "initial.txt"
        tracked.write_text("index", encoding="utf-8")
        self.git(self.local, "add", tracked.name)
        tracked.write_text("travail", encoding="utf-8")
        (self.local / "brouillon.txt").touch()
        status = self.git(self.local, "status", "--porcelain")
        remote = self.advance_remote()
        ok, logs = sync.sync_repo({"chemin": self.local})
        self.assertTrue(ok, logs)
        self.assertEqual(self.git(self.local, "rev-parse", "main"), remote)
        self.assertEqual(self.git(self.local, "branch", "--show-current"), "travail")
        self.assertEqual(self.git(self.local, "status", "--porcelain"), status)
        self.assertEqual(tracked.read_text(encoding="utf-8"), "travail")
        self.assertEqual(self.git(self.local, "stash", "list"), older_stash)
        self.assertIn("déjà à jour", "\n".join(sync.sync_repo({"chemin": self.local})[1]))

    def test_sync_restores_detached_head_and_its_changes(self):
        initial = self.git(self.local, "rev-parse", "HEAD")
        self.git(self.local, "checkout", "--detach", initial)
        (self.local / "brouillon.txt").touch()
        remote = self.advance_remote()
        ok, logs = sync.sync_repo({"chemin": self.local, "branche": "main"})
        self.assertTrue(ok, logs)
        self.assertEqual(self.git(self.local, "rev-parse", "main"), remote)
        self.assertEqual(self.git(self.local, "rev-parse", "HEAD"), initial)
        self.assertEqual(git.detect_current_branch(self.local), "HEAD")
        self.assertTrue((self.local / "brouillon.txt").is_file())

    def test_parallel_sync_reports_success_and_failure(self):
        self.advance_remote()
        report = Mock()
        entries = [{"chemin": self.local}, {"chemin": self.root / "absent"}]
        succeeded, failed, elapsed = sync.sync_all(entries, 2, report)
        self.assertEqual((succeeded, failed), (1, 1))
        self.assertGreaterEqual(elapsed, 0)
        self.assertCountEqual([call.args[0] for call in report.call_args_list], [True, False])
        self.assertIn("mise à jour", (self.local / "distant.txt").read_text(encoding="utf-8"))

    def test_fetch_failure_is_reported(self):
        self.git(self.local, "remote", "set-url", "origin", str(self.root / "inexistant"))
        ok, logs = sync.sync_repo({"chemin": self.local})
        self.assertFalse(ok)
        self.assertIn("Erreur de fetch", "\n".join(logs))


class GitUpdateErrorTests(unittest.TestCase):
    def test_pull_failure_on_current_branch_leaves_no_stash_to_restore(self):
        logs = []
        with (
            patch.object(sync, "push_custom_stash", return_value=(True, None)),
            patch.object(sync, "pop_custom_stash") as pop,
            patch.object(sync, "run_git_command", return_value=(False, "historique divergent")) as cmd,
        ):
            self.assertFalse(sync._update_target_branch("repo", "main", "main", logs))
        pop.assert_not_called()
        cmd.assert_called_once_with("repo", ["pull", "origin", "main"])
        self.assertIn("historique divergent", "\n".join(logs))

    def test_failed_checkout_restores_stash_and_prevents_pull(self):
        for tag in (None, "sudgit-stash-test"):
            with self.subTest(tag=tag):
                logs = []
                with (
                    patch.object(sync, "push_custom_stash", return_value=(True, tag)),
                    patch.object(sync, "pop_custom_stash", return_value=(True, "")) as pop,
                    patch.object(sync, "run_git_command", return_value=(False, "checkout impossible")) as cmd,
                ):
                    self.assertFalse(sync._update_target_branch("repo", "dev", "main", logs))
                cmd.assert_called_once_with("repo", ["checkout", "main"])
                if tag:
                    pop.assert_called_once_with("repo", tag)
                else:
                    pop.assert_not_called()
                self.assertIn("checkout impossible", "\n".join(logs))

    def test_failed_checkout_back_preserves_stash(self):
        logs = []
        with (
            patch.object(sync, "push_custom_stash", return_value=(True, "tag")),
            patch.object(sync, "pop_custom_stash") as pop,
            patch.object(sync, "run_git_command", side_effect=[
                (True, ""), (False, "pull refusé"), (False, "retour refusé"),
            ]),
        ):
            self.assertFalse(sync._update_target_branch("repo", "dev", "main", logs))
        pop.assert_not_called()
        for message in ("pull refusé", "retour refusé", "conservées dans le stash tag"):
            self.assertIn(message, "\n".join(logs))

    def test_stash_conflict_counts_as_failure_even_if_pull_succeeds(self):
        logs = []
        with (
            patch.object(sync, "push_custom_stash", return_value=(True, "tag")),
            patch.object(sync, "pop_custom_stash", return_value=(False, "conflit de stash")),
            patch.object(sync, "run_git_command", return_value=(True, "")) as cmd,
        ):
            self.assertFalse(sync._update_target_branch("repo", "main", "main", logs))
        cmd.assert_called_once_with("repo", ["pull", "origin", "main"])
        self.assertIn("conflit de stash", "\n".join(logs))

    def test_unreadable_detached_head_prevents_stash_and_checkout(self):
        logs = []
        with (
            patch.object(sync, "push_custom_stash") as stash,
            patch.object(sync, "run_git_command", return_value=(False, "commit illisible")) as cmd,
        ):
            self.assertFalse(sync._update_target_branch("repo", "HEAD", "main", logs))
        stash.assert_not_called()
        cmd.assert_called_once_with("repo", ["rev-parse", "HEAD"])
        self.assertIn("commit illisible", "\n".join(logs))

    def test_failed_stash_prevents_any_branch_update(self):
        logs = []
        with (
            patch.object(sync, "push_custom_stash", return_value=(False, None)),
            patch.object(sync, "run_git_command") as cmd,
        ):
            self.assertFalse(sync._update_target_branch("repo", "dev", "main", logs))
        cmd.assert_not_called()
        self.assertIn("Erreur lors du stash", "\n".join(logs))


import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from SudGit.git_sync import config as git_config
from SudGit.git_sync import git as git_ops


@unittest.skipUnless(shutil.which("git"), "git requis")
class GitSyncTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def test_branch_detection_on_local_repository(self):
        repo = self.root / "repo"
        repo.mkdir()
        subprocess.run(["git", "init", "-b", "main"], cwd=repo, check=True, capture_output=True)
        subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@t", "commit", "--allow-empty", "-m", "i"],
            cwd=repo, check=True, capture_output=True,
        )
        self.assertEqual(git_ops.detect_repo_branch(str(repo)), "main")
        self.assertEqual(git_ops.detect_repo_branch(str(self.root / "absent")), "Inaccessible")

    def test_config_round_trip_is_atomic_and_has_defaults(self):
        config_file = self.root / "cfg" / "sud_git_config.json"
        with patch.object(git_config, "CONFIG_FILE", str(config_file)):
            self.assertEqual(git_config.load_config()["depots"], [])
            git_config.save_config({"depots": [{"path": "x"}]})
            loaded = git_config.load_config()
        self.assertEqual(loaded["depots"], [{"path": "x"}])
        self.assertEqual(loaded["intervalle"], 60)
        self.assertEqual(json.loads(config_file.read_text(encoding="utf-8"))["depots"], [{"path": "x"}])
        self.assertEqual(list(config_file.parent.glob(".*.tmp")), [])


if __name__ == "__main__":
    unittest.main()

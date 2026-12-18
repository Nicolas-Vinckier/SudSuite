import hashlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from SudCore.files import atomic_write_json, atomic_write_text, hash_file
from SudSecurity.integrity import IntegrityIssue, create_manifest, load_manifest, verify_manifest


class ManifestValidationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "données"
        self.root.mkdir()
        self.source = self.root / "z.txt"
        atomic_write_text(self.source, "test")
        self.manifest = self.root / "manifeste.json"

    def test_metadata_sorted_portable_paths_and_exclusions(self):
        path = self.root / "A" / "é.txt"
        atomic_write_text(path, "é")
        for directory in (".git", "node_modules", "__pycache__"):
            atomic_write_text(self.root / directory / "ignoré.txt", "ignoré")
        atomic_write_json(self.manifest, {})
        data = create_manifest(self.root, self.manifest)

        self.assertEqual(data, load_manifest(self.manifest))
        self.assertEqual(data["format"], "sudsuite-integrity-v1")
        self.assertEqual(data["algorithm"], "sha256")
        self.assertEqual(data["root_name"], self.root.name)
        self.assertEqual(data["file_count"], 2)
        self.assertEqual([entry["path"] for entry in data["files"]], ["A/é.txt", "z.txt"])
        self.assertEqual(data["files"][0], {
            "path": "A/é.txt",
            "size": path.stat().st_size,
            "modified_ns": path.stat().st_mtime_ns,
            "sha256": hashlib.sha256("é".encode()).hexdigest(),
        })
        report = verify_manifest(self.manifest, self.root)
        self.assertTrue(report.valid)
        self.assertEqual((report.checked_files, report.unchanged_files), (2, 2))

    def test_invalid_root(self):
        for root in (self.source, self.root / "absent"):
            with self.subTest(root=root):
                with self.assertRaises(NotADirectoryError):
                    create_manifest(root, self.manifest)
                with self.assertRaises(NotADirectoryError):
                    verify_manifest(self.manifest, root)

    def test_rejects_malformed_manifests(self):
        data = create_manifest(self.root, self.manifest)
        entry = data["files"][0]
        for payload in (
            [],
            {**data, "format": "inconnu"},
            {**data, "algorithm": "sha1"},
            {**data, "files": {}},
            {**data, "files": [0]},
            {**data, "files": [entry, entry]},
            *({**data, "files": [{**entry, "path": path}]} for path in (None, ".", "/ailleurs", "../ailleurs")),
        ):
            with self.subTest(payload=payload):
                atomic_write_json(self.manifest, payload)
                with self.assertRaises(ValueError):
                    verify_manifest(self.manifest, self.root)

    def test_same_size_change_detected_by_hash(self):
        create_manifest(self.root, self.manifest)
        atomic_write_text(self.source, "TEST")
        report = verify_manifest(self.manifest, self.root, detect_unexpected=False)
        self.assertFalse(report.valid)
        self.assertEqual((report.checked_files, report.unchanged_files), (1, 0))
        self.assertEqual(report.by_kind("modified"), [
            IntegrityIssue("z.txt", "modified", "Empreinte SHA-256 différente"),
        ])
        self.assertEqual(report.by_kind("missing"), [])

    def test_read_error_reported_without_hiding_other_files(self):
        readable = self.root / "a.txt"
        atomic_write_text(readable, "lisible")
        create_manifest(self.root, self.manifest)

        def read_hash(path, algorithm):
            if path == self.source.resolve():
                raise OSError("lecture refusée")
            return hash_file(path, algorithm)

        with patch("SudSecurity.integrity.manifest.hash_file", side_effect=read_hash):
            report = verify_manifest(self.manifest, self.root)
        self.assertEqual((report.checked_files, report.unchanged_files), (2, 1))
        self.assertEqual(report.by_kind("error"), [IntegrityIssue("z.txt", "error", "lecture refusée")])

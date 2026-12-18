"""Tests de bout en bout et des moteurs de Sud Archive."""

import io
import lzma
import stat
import subprocess
import tarfile
import zipfile
from pathlib import Path
from unittest.mock import Mock, patch

from SudMedia import folder_compressor
from SudMedia.tests.test_doc_documents import DocumentTestCase
from SudMedia.utils.filesystem import scan_folder
from SudMedia.utils.folder_archive import compression, extraction, toolchain, verification
from SudMedia.utils.folder_archive.merge import smart_merge_extracted
from SudMedia.utils.folder_archive.models import CompressionBackendError, ExtractionBackendError, Toolchain


class ArchiveCommandTests(DocumentTestCase):
    def test_round_trip_ultra_and_medium_with_full_verification(self):
        source = self.root / "dossier source"
        source.mkdir()
        (source / "texte.txt").write_bytes(b"SudSuite" * 1000)
        (source / "ignorer.log").touch()
        with patch.object(folder_compressor, "detect_toolchain", return_value=Toolchain()):
            for mode, suffix in (("2", ".zip"), ("3", ".tar.xz")):
                with self.subTest(mode=mode):
                    archive = self.root / f"sauvegarde{suffix}"
                    self.assertEqual(folder_compressor.main([
                        "--input", str(source), "--mode", mode, "--output", str(archive),
                        "--engine", "python", "--verify", "full", "--threads", "2",
                        "--exclude-ext", "log", "--diagnostic", "--quiet",
                    ]), 0)
                    dest = self.root / f"sortie_{mode}"
                    self.assertEqual(folder_compressor.main([
                        "--input", str(archive), "--output", str(dest), "--flat",
                        "--engine", "python", "--quiet",
                    ]), 0)
                    self.assertEqual(list(dest.iterdir()), [dest / "texte.txt"])
                    self.assertEqual((dest / "texte.txt").read_bytes(), (source / "texte.txt").read_bytes())

    def test_interactive_menu_invalid_mode_and_missing_source(self):
        with patch("builtins.input", return_value="?"):
            self.assertEqual(folder_compressor.main([]), 2)
        with patch.object(folder_compressor, "detect_toolchain", return_value=Toolchain()), patch(
            "builtins.input", side_effect=["1", str(self.root), "?"]
        ):
            self.assertEqual(folder_compressor.main([]), 2)
        self.assertEqual(folder_compressor.main(["--input", str(self.root / "absent")]), 2)

    def test_corrupt_archive_leaves_no_staging_directory(self):
        archive = self.root / "invalide.zip"
        archive.write_bytes(b"ZIP tronque")
        dest = self.root / "destination"
        with patch.object(folder_compressor, "detect_toolchain", return_value=Toolchain()):
            status = folder_compressor.main([
                "-d", "--input", str(archive), "--output", str(dest),
                "--engine", "python", "--flat", "--quiet",
            ])
        self.assertEqual(status, 1)
        self.assertEqual(list(dest.iterdir()), [])

    def test_interrupted_extraction_cleans_staging_and_keeps_destination(self):
        archive = self.root / "source.zip"
        with zipfile.ZipFile(archive, "w") as stream:
            stream.writestr("a.txt", b"123")
        dest = self.root / "destination"
        dest.mkdir()
        existing = dest / "existant.txt"
        existing.touch()

        def interrupt(_format, _archive, staging, *args, **kwargs):
            staging.mkdir()
            (staging / "partiel").touch()
            raise KeyboardInterrupt

        with patch.object(folder_compressor, "execute_extraction", side_effect=interrupt):
            with self.assertRaises(KeyboardInterrupt):
                folder_compressor.decompress_single_archive(
                    archive, str(dest), tools=Toolchain(), create_subfolder=False, quiet=True,
                )
        self.assertEqual(list(dest.iterdir()), [existing])

    def test_failed_compression_preserves_previous_archive(self):
        source = self.root / "source"
        source.mkdir()
        (source / "nouveau.txt").touch()
        archive = self.root / "existante.zip"
        with zipfile.ZipFile(archive, "w") as stream:
            stream.writestr("ancien.txt", b"123")
        previous = archive.read_bytes()

        def fail(_mode, _backends, _entries, _size, _source, destination, *args, **kwargs):
            Path(destination).write_bytes(b"archive partielle")
            raise CompressionBackendError("moteur en échec")

        with patch.object(folder_compressor, "detect_toolchain", return_value=Toolchain()), patch.object(
            folder_compressor, "execute_compression", side_effect=fail
        ):
            status = folder_compressor.main([
                "--input", str(source), "--mode", "1", "--output", str(archive),
                "--engine", "python", "--quiet",
            ])
        self.assertEqual(status, 1)
        self.assertEqual(archive.read_bytes(), previous)
        self.assertEqual(set(self.root.iterdir()), {source, archive})

    def test_merge_counts_new_identical_and_conflicting_files(self):
        stage, dest = (self.root / name for name in ("etape", "destination"))
        stage.mkdir()
        dest.mkdir()
        for name, old, new in (("same", b"x", b"x"), ("diff", b"a", b"b"), ("new", None, b"c")):
            (stage / name).write_bytes(new)
            if old is not None:
                (dest / name).write_bytes(old)
        self.assertEqual(smart_merge_extracted(stage, dest), (1, 1, 1, 2))
        self.assertFalse(stage.exists())
        self.assertEqual((dest / "diff").read_bytes(), b"a")
        renamed, = set(dest.iterdir()) - {dest / name for name in ("same", "diff", "new")}
        self.assertEqual(renamed.read_bytes(), b"b")


class ArchiveVerificationTests(DocumentTestCase):
    def test_quick_zip_checks_count_while_full_checks_crc(self):
        path = self.root / "archive.zip"
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_STORED) as archive:
            archive.writestr("vide/", b"")
            archive.writestr("texte", b"original payload")
        verification.quick_verify_zip(path, 1)
        verification.full_verify_zip(path, 1)
        with self.assertRaisesRegex(RuntimeError, "ZIP incomplet"):
            verification.quick_verify_zip(path, 2)
        path.write_bytes(path.read_bytes().replace(b"original payload", b"modifie! payload"))
        verification.quick_verify_zip(path, 1)
        with self.assertRaisesRegex(RuntimeError, "corrompue.*texte"):
            verification.full_verify_zip(path, 1)

    def test_xz_signature_truncation_and_external_verifier(self):
        path = self.root / "archive.tar.xz"
        for payload, message in ((b"", "tronquée"), (b"invalide", "Signature XZ")):
            with self.subTest(payload=payload):
                path.write_bytes(payload)
                with self.assertRaisesRegex(RuntimeError, message):
                    verification.quick_verify_xz(path)
        payload = lzma.compress(b"a" * 3000)
        path.write_bytes(payload)
        verification.quick_verify_xz(path)
        verification.full_verify_xz(path)
        path.write_bytes(payload[:-3])
        with self.assertRaises(EOFError):
            verification.full_verify_xz(path)
        with patch.object(verification, "run_command") as run:
            verification.verify_archive(path, "3", "full", 1, Toolchain(xz="xz"), 4)
        self.assertEqual(run.call_args.args[0], ["xz", "-t", "-T4", str(path)])
        verification.verify_archive(self.root / "absent", "1", "none", 0, Toolchain(), 0)


class ArchiveEngineTests(DocumentTestCase):
    def test_external_tar_compression_stream_and_backend_priority(self):
        source = self.root / "source"
        source.mkdir()
        (source / "texte").write_bytes(b"une archive")
        entries, size, _ = scan_folder(source, quiet=True)
        tools = Toolchain(sevenzip="7z", xz="xz")
        output = self.root / "archive.tar.xz"

        class CaptureTar(io.BytesIO):
            def close(self):
                if not self.closed:
                    output.write_bytes(lzma.compress(self.getvalue()))
                super().close()

        self.assertEqual(compression.select_backend("3", "auto", tools), ["xz", "7zip-xz", "python"])
        for backend, executable, thread in (("xz", "xz", "-T2"), ("7zip-xz", "7z", "-mmt=2")):
            with self.subTest(backend=backend):
                process = Mock(stdin=CaptureTar(), stderr=io.BytesIO(), **{"wait.return_value": 0})
                with patch.object(compression.subprocess, "Popen", return_value=process) as launch:
                    self.assertEqual(compression.execute_compression(
                        "3", [backend], entries, size, source, output, tools, 2, quiet=True,
                    ), backend)
                self.assertEqual(launch.call_args.args[0][0], executable)
                self.assertIn(thread, launch.call_args.args[0])
                with tarfile.open(output, "r:xz") as archive:
                    self.assertEqual(archive.getnames(), ["texte"])
                    with archive.extractfile("texte") as member:
                        self.assertEqual(member.read(), b"une archive")

    def test_auto_fallback_removes_partial_output_before_retrying(self):
        source = self.root / "source"
        source.mkdir()
        (source / "a.txt").write_bytes(b"payload")
        entries, size, skipped = scan_folder(source)
        self.assertFalse(skipped)
        tools = Toolchain(sevenzip="7z")
        output = self.root / "archive.zip"

        def fail(*args, **kwargs):
            output.write_bytes(b"archive partielle")
            raise CompressionBackendError("moteur indisponible")

        with patch.object(compression, "compress_zip_7zip", side_effect=fail) as external:
            backend = compression.execute_compression(
                "1", compression.select_backend("1", "auto", tools), entries, size,
                source, output, tools, 0, quiet=True,
            )
        external.assert_called_once()
        self.assertEqual(backend, "python")
        with zipfile.ZipFile(output) as archive:
            self.assertEqual(archive.read("a.txt"), b"payload")

    def test_zip_external_selection_and_missing_engine(self):
        archive = self.root / "source.zip"
        with zipfile.ZipFile(archive, "w") as stream:
            stream.writestr("a.txt", b"123")
        target = self.root / "resultat"
        with patch.object(extraction, "run_command") as run:
            result = extraction.execute_extraction(
                "zip", archive, target, Toolchain(sevenzip="7z"), "external", 2, 2, quiet=True,
            )
        self.assertEqual(result, ("7zip", 1, 3))
        self.assertIn("-mmt=2", run.call_args.args[0])
        self.assertIn(f"-o{target}", run.call_args.args[0])
        with self.assertRaisesRegex(RuntimeError, "7-Zip est requis"):
            extraction.execute_extraction("zip", archive, target, Toolchain(), "external", 0, 1)
        with self.assertRaisesRegex(RuntimeError, "Aucun moteur externe"):
            compression.select_backend("3", "external", Toolchain())

    def test_zip_rejects_symbolic_link_member(self):
        archive = self.root / "archive.zip"
        info = zipfile.ZipInfo("lien")
        info.create_system = 3
        info.external_attr = (stat.S_IFLNK | 0o777) << 16
        with zipfile.ZipFile(archive, "w") as stream:
            stream.writestr(info, "cible")
        with self.assertRaisesRegex(ExtractionBackendError, "Lien symbolique refusé"):
            extraction.inspect_zip_for_extraction(archive, self.root / "sortie")

    def test_xz_tar_stream_consumed_by_external_extraction(self):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w") as archive:
            info = tarfile.TarInfo("dossier/fichier")
            info.size = 3
            archive.addfile(info, io.BytesIO(b"abc"))
        process = Mock(stdout=io.BytesIO(data.getvalue()), stderr=io.BytesIO(), **{"wait.return_value": 0})
        dest = self.root / "sortie"
        with patch.object(extraction.subprocess, "Popen", return_value=process) as launch:
            result = extraction.execute_extraction(
                "tar.xz", self.root / "archive.txz", dest, Toolchain(xz="xz"), "auto", 0, 1,
            )
        self.assertEqual(result, ("xz", 1, 3))
        self.assertEqual((dest / "dossier" / "fichier").read_bytes(), b"abc")
        self.assertIn("-T0", launch.call_args.args[0])
        self.assertTrue(process.stdout.closed)

    def test_threads_listfile_and_command_failures(self):
        with patch.object(toolchain.os, "cpu_count", return_value=None):
            self.assertEqual(toolchain.parse_threads("AUTO"), (0, 1))
        self.assertEqual(toolchain.parse_threads("4"), (4, 4))
        for value in ("0", "invalide"):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "--threads"):
                toolchain.parse_threads(value)
        entry = Mock(arcname="données/élève.txt")
        listfile = Path(toolchain.build_7zip_listfile([entry]))
        self.addCleanup(listfile.unlink)
        self.assertEqual(listfile.read_bytes(), "données/élève.txt\n".encode())
        with self.assertRaisesRegex(CompressionBackendError, "retour ligne"):
            toolchain.build_7zip_listfile([Mock(arcname="ligne\nsuivante")])
        with patch.object(toolchain.subprocess, "run", return_value=subprocess.CompletedProcess(
            [], 4, stderr=" erreur moteur "
        )), self.assertRaisesRegex(CompressionBackendError, "code 4.*erreur moteur"):
            toolchain.run_command(["xz"])

    def test_tool_detection_prefers_explicit_paths_and_sanitizes_environment(self):
        sevenzip = self.root / "7z.exe"
        xz = self.root / "xz.exe"
        sevenzip.touch()
        xz.touch()
        args = folder_compressor.build_parser().parse_args(["--sevenzip", str(sevenzip), "--xz", str(xz)])
        with patch.object(toolchain.shutil, "which", return_value=None):
            self.assertEqual(toolchain.detect_toolchain(args), Toolchain(str(sevenzip), str(xz)))
            self.assertIsNone(toolchain.find_executable(["", self.root / "absent"]))
        with patch.dict(toolchain.os.environ, {"XZ_DEFAULTS": "-1", "SUDMEDIA_TEST": "valeur"}):
            environment = toolchain.xz_environment()
            self.assertNotIn("XZ_DEFAULTS", environment)
            self.assertEqual(environment["SUDMEDIA_TEST"], "valeur")

    def test_7zip_progress_handles_split_percent_and_process_error(self):
        progress = Mock()

        class Chunks:
            def __init__(self):
                self.chunks = iter([b" 1", b"2% ", b" 95% ", b"Erreur", b""])

            def read(self, _size):
                return next(self.chunks)

        process = Mock(stdout=Chunks(), **{"wait.return_value": 7, "poll.return_value": 7})
        with patch.object(toolchain.subprocess, "Popen", return_value=process), self.assertRaisesRegex(
            CompressionBackendError, "code 7.*Erreur"
        ):
            toolchain.run_7zip_with_progress(["7z"], cwd=self.root, progress=progress)
        self.assertEqual([call.args[0] for call in progress.update_external.call_args_list], [12, 95])
        progress.abort.assert_called_once()
        progress.finish.assert_not_called()

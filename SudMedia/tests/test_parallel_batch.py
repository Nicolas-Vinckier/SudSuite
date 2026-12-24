"""Vérifie que les lots parallèles donnent les mêmes résultats qu'en séquentiel."""

import contextlib
import hashlib
import io
import random
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia import image_compressor, image_converter, image_master, image_resizer
from SudMedia.utils import batch
from SudMedia.utils.duplicate import scan_duplicates, scanner
from SudMedia.utils.filesystem import reserve_free_path, reserve_output_path
from SudMedia.utils.image import image_workers, workers


class ParallelBatchTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.output = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))

    def options(self, **values):
        return dict(label="Lot", success_status="Fait", interrupt_message="Arrêt", **values)

    def photos(self, folder):
        """Douze images distinctes, dont des noms qui se gênent entre extensions."""
        folder.mkdir(parents=True)
        for index in range(6):
            # Bruit reproductible : chaque appel doit donner les mêmes images.
            pixels = random.Random(index).randbytes(64 * 48 * 3)
            image = Image.frombytes("RGB", (64, 48), pixels)
            image.save(folder / f"vue{index}.png", compress_level=0)
            image.rotate(180).save(folder / f"vue{index}.bmp")
        return folder

    @staticmethod
    def digest(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def run_tool(self, module, folder, answers, count):
        with (
            patch.object(module, "image_workers", return_value=count),
            patch.object(sys, "argv", ["outil", str(folder)]),
            patch("builtins.input", side_effect=answers),
        ):
            try:
                module.main()
            except SystemExit as error:
                self.assertEqual(error.code, 0)

    def test_traitements_vraiment_simultanes_et_bilan_exact(self):
        barrier = threading.Barrier(4, timeout=10)

        def process(path, index, *, reserved_paths, progress):
            barrier.wait()
            if index == 3:
                raise OSError("illisible")
            return ("skipped" if index == 2 else True), 10, 4

        errors = []
        stats = batch.process_batch(
            list("abcdefgh"), process, workers=4,
            **self.options(report_error=lambda path, error: errors.append(path)),
        )
        self.assertEqual((stats.success_count, stats.skipped_count, stats.error_count), (6, 1, 1))
        self.assertEqual((stats.original_size, stats.final_size), (60, 24))
        self.assertEqual(errors, ["d"])

    def test_interruption_abandonne_les_fichiers_en_attente(self):
        started = []

        def process(path, index, *, reserved_paths, progress):
            started.append(index)
            if index == 0:
                raise KeyboardInterrupt
            # Laisse au thread principal le temps de réagir, même sur une machine lente.
            time.sleep(0.02)
            return True, 1, 1

        stats = batch.process_batch(list(range(500)), process, workers=2, **self.options())
        self.assertLess(stats.success_count, 500)
        self.assertLess(len(started), 500)
        self.assertIn("Arrêt", self.output.getvalue())
        self.assertFalse(
            [t for t in threading.enumerate() if t.name.startswith("sudmedia-lot")]
        )

    def test_reservations_concurrentes_sans_doublon_ni_ecrasement(self):
        (self.root / "a.png").write_bytes(b"existant")
        for reserve in (reserve_output_path, reserve_free_path):
            names, reserved = [], set()

            def work():
                for _ in range(40):
                    names.append(reserve(self.root / "a.png", reserved))

            threads = [threading.Thread(target=work) for _ in range(8)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
            self.assertEqual(len(set(names)), 320)
        self.assertNotIn(str(self.root / "a.png"), names)

    def test_outils_identiques_en_sequentiel_et_en_parallele(self):
        cases = {
            image_converter: ["3", ""],
            image_master: ["o", "o", "", "32", "", "3", ""],
        }
        for module, answers in cases.items():
            results = []
            for count in (1, 6):
                folder = self.photos(self.root / f"{module.__name__}{count}" / "lot")
                self.run_tool(module, folder, answers, count)
                results.append({
                    path.relative_to(folder.parent): self.digest(path)
                    for path in folder.parent.rglob("*") if path.is_file()
                })
            self.assertEqual(len(results[0]), 24)
            if module is image_master:
                # Entre a.png et a.bmp, le suffixe _2 dépend de l'ordre de fin.
                results = [sorted(result.values()) for result in results]
            self.assertEqual(*results)

    def test_redimensionnement_parallele_conserve_toutes_les_images(self):
        folder = self.photos(self.root / "lot")
        self.run_tool(image_resizer, folder, ["16", "", ""], 6)
        self.assertEqual(len(list((self.root / "lot_resized").glob("*.png"))), 12)
        self.assertIn("Images redimensionnées : 12/12", self.output.getvalue())

    def test_compression_groupee_identique_et_sans_ecrasement(self):
        results = []
        for count in (1, 6):
            folder = self.photos(self.root / str(count))
            # Même nom que la première image traitée, autre extension.
            Image.linear_gradient("L").save(folder / "vue0.gif")
            (folder / "vue9.png").write_bytes(b"invalide")
            self.run_tool(image_compressor, folder, ["o", "2", "40", "o", "o"], count)
            results.append({p.name: self.digest(p) for p in folder.glob("*_min*")})
        self.assertEqual(*results)
        self.assertEqual(
            set(results[0]),
            {"vue0_min.webp", "vue0_min_2.webp", *(f"vue{i}_min.webp" for i in range(1, 6))},
        )
        self.assertIn("vue9.png", self.output.getvalue())

    def test_doublons_visuels_identiques_en_parallele(self):
        folder = self.photos(self.root / "lot")
        (folder / "abime.png").write_bytes(b"invalide")
        reports = []
        for count in (1, 6):
            with patch.object(scanner, "image_workers", return_value=count):
                reports.append(scan_duplicates([folder], similar=True))
        self.assertEqual(*reports)
        self.assertEqual(len(reports[0].errors), 1)

    def test_nombre_de_threads_limite_par_la_memoire(self):
        files = [self.root / f"{index}.png" for index in range(20)]
        for path in files:
            Image.new("L", (10, 10)).save(path)
        with patch.object(workers.os, "cpu_count", return_value=16):
            self.assertEqual(image_workers(files), workers.MAX_WORKERS)
            self.assertEqual(image_workers(files[:3]), 3)
            self.assertEqual(image_workers(files, target_pixels=50_000_000), 3)
            self.assertEqual(image_workers(files, target_pixels=10**9), 1)
            self.assertEqual(image_workers(files[:1]), 1)
        self.assertEqual(image_workers([]), 1)


if __name__ == "__main__":
    unittest.main()

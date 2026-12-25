"""Scénarios de tri, restauration et renommage avec dossiers isolés."""

import contextlib
import datetime
import io
import os
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image

from SudMedia import image_renamer, image_sorting
from SudMedia.utils.image import name_date, taken_date


class OrganisationTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.output = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
        self.source = self.root / "source"
        self.destination = self.root / "destination"
        self.config_path = self.root / "config/tri.json"
        stack.enter_context(patch.object(image_sorting, "CONFIG_FILE", self.config_path))
        self.config = {
            "source": str(self.source),
            "destination": str(self.destination),
            "mode_tri": "nom",
            "format_nom": "AAAAMMDD",
        }

    def photo(self, path, color="red"):
        path.parent.mkdir(parents=True, exist_ok=True)
        with Image.new("RGB", (8, 4), color) as image:
            image.save(path)
        return path

    def menu_tri(self, *answers):
        with patch("builtins.input", side_effect=answers):
            image_sorting.main()

    def test_tri_initial_puis_configuration_differee(self):
        self.assertIsNone(image_sorting.load_config())
        self.menu_tri(str(self.source), str(self.destination), "x", "4")
        self.assertTrue(self.source.is_dir())
        self.assertTrue((self.destination / "doublon").is_dir())
        self.assertIsNone(image_sorting.load_config()["format_nom"])
        photo = self.photo(self.source / "IMG_20240229.png")
        original = photo.read_bytes()
        self.menu_tri("1", " O ")
        self.assertEqual(image_sorting.load_config(), self.config)
        self.assertEqual((self.destination / "2024/Février" / photo.name).read_bytes(), original)
        self.assertFalse(photo.exists())

    def test_tri_config_corrompue_et_nouvelle_configuration(self):
        self.config_path.parent.mkdir()
        self.config_path.write_text("{", encoding="utf-8")
        self.assertIsNone(image_sorting.load_config())
        self.assertIn("configuration corrompu", self.output.getvalue())
        with patch("builtins.input", side_effect=["", "", "3"]):
            config = image_sorting.configure()
        self.assertEqual(
            config,
            {"source": "Source_photo", "destination": "Destination_photo",
             "mode_tri": "creation", "format_nom": None},
        )
        self.photo(self.source / "31122023.png")
        self.menu_tri("2", str(self.source), str(self.destination), "4", "n", "2")
        self.assertTrue((self.destination / "2023/Décembre/31122023.png").is_file())

    def test_detection_formats_et_dates_reelles(self):
        for fmt, name in (
            ("AAAAMMDD", "20240229"),
            ("DDMMAAAA", "29022024"),
            ("MMDDAAAA", "02292024"),
        ):
            with self.subTest(format=fmt):
                path = self.photo(self.root / fmt / f"photo_{name}.PNG")
                self.assertEqual(image_sorting.detect_name_format(path.parent), fmt)
                self.assertEqual(image_sorting.get_date_from_file(path, path.name, "nom", fmt),
                                 ("2024", "Février"))
        for fmt, name in (
            ("AAAAMMDD", "IMG_20230229.png"),
            ("AAAAMMDD", "IMG_20241301.png"),
            ("AAAAMMDD", "IMG_202401010.png"),
            ("DDMMAAAA", "31042024.png"),
            ("MMDDAAAA", "02302024.png"),
        ):
            with self.subTest(name=name):
                path = self.photo(self.root / name / name)
                self.assertIsNone(image_sorting.detect_name_format(path.parent))
                self.assertEqual(image_sorting.get_date_from_file(path, path.name, "nom", fmt),
                                 (None, None))
        self.assertIsNone(image_sorting.detect_name_format(self.root / "absent"))
        self.assertFalse(image_sorting.a_des_fichiers_media(self.root / "absent"))
        with patch("builtins.input", side_effect=["x", "3"]):
            self.assertEqual(image_sorting.ask_name_format(self.root / "absent"), "MMDDAAAA")
        self.assertEqual(image_sorting.get_date_from_file(
            "", "PANO_20240229.png", "nom", "DDMMAAAA"), ("2024", "Février"))

    def test_dates_systeme_de_fichiers(self):
        source = self.photo(self.source / "photo.png")
        timestamp = datetime.datetime(2020, 8, 9, 12).timestamp()
        os.utime(source, (timestamp, timestamp))
        self.assertEqual(image_sorting.get_date_from_file(source, source.name, "modification"),
                         ("2020", "Août"))
        self.assertEqual(image_sorting.get_date_from_file(source, source.name, "inconnu"),
                         (None, None))
        with patch.object(image_sorting.os.path, "getctime", return_value=timestamp):
            self.assertEqual(image_sorting.get_date_from_file(source, source.name, "creation"),
                             ("2020", "Août"))

    def dated_photo(self, path, date="2019:07:14 15:30:05", tag=0x9003):
        """Photo prise à `date`, mais modifiée en 2024."""
        exif = Image.Exif()
        exif[0x010F] = "SudSuite"
        exif.get_ifd(0x8769)[tag] = date
        path.parent.mkdir(parents=True, exist_ok=True)
        with Image.new("RGB", (8, 4), "red") as image:
            image.save(path, exif=exif.tobytes())
        self.modified(path)
        return path

    def modified(self, path):
        timestamp = datetime.datetime(2024, 2, 29, 12, 34, 56).timestamp()
        os.utime(path, (timestamp, timestamp))

    def test_date_de_prise_de_vue_par_format(self):
        date = datetime.datetime(2019, 7, 14, 15, 30, 5)
        for name in ("a.jpg", "a.png", "a.webp", "a.tiff"):
            with self.subTest(name=name):
                self.assertEqual(taken_date(self.dated_photo(self.source / name)), date)
        self.assertEqual(taken_date(self.dated_photo(self.source / "b.jpg", tag=0x9004)), date)
        never = self.dated_photo(self.source / "c.jpg", "0000:00:00 00:00:00")
        self.assertIsNone(taken_date(never))
        with Image.open(self.source / "a.jpg") as image:
            exif = image.info["exif"]
        heic = self.source / "a.heic"
        heic.write_bytes(b"\0\0\0\x0cftypheic" + bytes(500) + exif)
        self.assertEqual(taken_date(heic), date)
        seconds = int(date.timestamp()) + 2_082_844_800
        header = struct.pack(">I4sII", 16, b"mvhd", 0, seconds)
        video = self.source / "a.mp4"
        video.write_bytes(b"\0\0\0\x0cftypisom" + struct.pack(">I4s", 24, b"moov") + header)
        self.assertEqual(taken_date(video), date)
        for index, data in enumerate((b"", b"texte", b"\0\0\0\x0cftypisom", heic.read_bytes()[:530])):
            broken = self.source / f"{index}.jpg"
            broken.write_bytes(data)
            self.assertIsNone(taken_date(broken))

    def test_dates_lues_dans_les_noms(self):
        day, time = datetime.date(2026, 8, 10), datetime.time(13, 33, 37)
        for name in ("Capture d'écran 2026-08-10 133337_min", "IMG_20260810_133337",
                     "PXL_20260810_133337123", "WhatsApp Image 2026-08-10 at 13.33.37",
                     "Capture 2026-08-10 à 13.33.37", "20260810133337"):
            self.assertEqual(name_date(name), (day, time), name)
        for name in ("12_2026.08.10", "IMG-20260810-WA0012", "20260810_1", "20260810_996099",
                     "99999999_20260810"):
            self.assertEqual(name_date(name), (day, None), name)
        for name in ("", "DSC_0042", "20260230", "202608101", "10082026", "2026-0810",
                     "120260810", "18991231", "20260810996099"):
            self.assertEqual(name_date(name), (None, None), name)

    def test_tri_et_renommage_par_prise_de_vue(self):
        self.dated_photo(self.source / "a.jpg")
        self.modified(self.photo(self.source / "b.png"))
        self.modified(self.photo(self.source / "Capture 2018-05-06 070809_min.png"))
        self.modified(self.photo(self.source / "IMG-20180507-WA0012.png"))
        with patch("builtins.input", side_effect=[str(self.source), "", "o"]):
            image_renamer.main()
        self.assertEqual({path.name for path in (self.root / "source_renamed").iterdir()},
                         {"20190714_153005_1.jpg", "20240229_123456_1.png",
                          "20180506_070809_1.png", "20180507_000000_1.png"})
        self.assertIn("Sans date de prise de vue : 3 (date lue dans leur nom : 2", self.output.getvalue())
        self.menu_tri(str(self.source), str(self.destination), "1")
        self.assertTrue((self.destination / "2019/Juillet/a.jpg").is_file())
        self.assertTrue((self.destination / "2024/Février/b.png").is_file())
        self.assertEqual(len(list((self.destination / "2018/Mai").iterdir())), 2)
        self.assertIn("[b.png] Sans date de prise de vue", self.output.getvalue())

    def test_tri_et_restauration_des_collisions(self):
        filename = "IMG_20240229.png"
        photos = [
            self.photo(self.source / folder / filename, color)
            for folder, color in zip(("a", "b", "c"), ("red", "green", "blue"), strict=True)
        ]
        unknown = self.photo(self.source / "sans_date.png")
        ignored = self.photo(self.source / ".git" / filename)
        original = {path.read_bytes() for path in photos}
        image_sorting.save_config(self.config)
        self.menu_tri("1")
        sorted_photos = list(self.destination.rglob("*.png"))
        self.assertEqual({path.read_bytes() for path in sorted_photos}, original)
        self.assertEqual(len(list((self.destination / "doublon/Février").glob("*.png"))), 2)
        self.assertTrue(all(not path.parent.exists() for path in photos))
        self.assertTrue(unknown.exists())
        self.assertTrue(ignored.exists())
        occupied = self.photo(self.source / filename, "yellow")
        before = occupied.read_bytes()
        self.menu_tri("3")
        self.assertEqual(occupied.read_bytes(), before)
        self.assertEqual(len(list(self.source.glob("*.png"))), 5)
        self.assertFalse(list(self.destination.rglob("*.png")))
        self.assertEqual({path.read_bytes() for path in self.source.glob("*.png")
                          if path not in (occupied, unknown)}, original)

    def test_tri_protection_dossiers_et_erreur_deplacement(self):
        source = self.photo(self.source / "IMG_20240229.png")
        self.assertFalse(image_sorting.valider_dossiers(
            {**self.config, "destination": str(self.source / "interdit")}))
        image_sorting.copy_media({**self.config, "destination": str(self.source)})
        image_sorting.tri_inverse({**self.config, "destination": str(self.source)})
        image_sorting.tri_inverse(self.config)
        self.assertIn("n'existe pas", self.output.getvalue())
        with patch.object(image_sorting.shutil, "move", side_effect=OSError("refus")):
            image_sorting.copy_media(self.config)
            self.assertTrue(source.exists())
            target = self.photo(self.destination / "IMG_20240101.png")
            image_sorting.tri_inverse(self.config)
            self.assertTrue(target.exists())
        self.assertIn("0 fichiers medias traites", self.output.getvalue())
        self.assertIn("0 fichiers restaures", self.output.getvalue())

    def test_nettoyage_confirmation_stricte(self):
        self.photo(self.source / "a.png")
        self.photo(self.destination / "b.png")
        image_sorting.save_config(self.config)
        self.menu_tri("4", "oui")
        self.assertTrue(all(path.exists() for path in (self.source, self.destination, self.config_path)))
        self.menu_tri("4", "OUI")
        self.assertTrue(all(not path.exists() for path in (self.source, self.destination, self.config_path)))

    def test_renommage_apercu_annulation_et_collisions(self):
        photos = [self.photo(self.source / f"{index}.PNG", (index * 30, 0, 0))
                  for index in range(6)]
        timestamp = datetime.datetime(2024, 2, 29, 12, 34, 56).timestamp()
        for path in photos:
            os.utime(path, (timestamp, timestamp))
        target = self.root / "source_renamed"
        with patch("builtins.input", side_effect=["absent", f'"{self.source}"', "", "n"]):
            image_renamer.main()
        self.assertFalse(target.exists())
        self.assertIn("Dossier invalide", self.output.getvalue())
        self.assertEqual(self.output.getvalue().count("  ->  "), 5)
        occupied = self.photo(target / "20240229_123456_1.PNG", "green")
        before = occupied.read_bytes()
        with patch("builtins.input", side_effect=[str(self.source), "", " O "]):
            image_renamer.main()
        self.assertEqual(occupied.read_bytes(), before)
        self.assertEqual({path.read_bytes() for path in target.glob("*.PNG") if path != occupied},
                         {path.read_bytes() for path in photos})
        self.assertEqual({path.name for path in target.glob("*.PNG")},
                         {f"20240229_123456_{index}.PNG" for index in range(1, 8)})
        self.assertTrue(all(path.stat().st_mtime == timestamp for path in target.glob("*.PNG")
                            if path != occupied))

    def test_renommage_ignore_un_dossier_avec_extension_image(self):
        (self.source / "cache.png").mkdir(parents=True)
        with patch("builtins.input", side_effect=[str(self.source)]) as prompt:
            image_renamer.main()
        prompt.assert_called_once()
        self.assertIn("Aucun fichier média", self.output.getvalue())

    def test_renommage_interdit_chemin_dans_le_motif(self):
        photo = self.photo(self.source / "a.png")
        with patch("builtins.input", side_effect=[str(self.source), "../hors-dossier", "fixe", "o"]):
            image_renamer.main()
        self.assertTrue(photo.exists())
        self.assertFalse((self.root / "hors-dossier.png").exists())
        self.assertTrue((self.root / "source_renamed/fixe.png").exists())

    def test_renommage_interruption_et_erreur_copie(self):
        photo = self.photo(self.source / "a.png")
        with patch("builtins.input", side_effect=KeyboardInterrupt):
            with self.assertRaises(SystemExit) as error:
                image_renamer.main()
        self.assertEqual(error.exception.code, 0)
        with (
            patch("builtins.input", side_effect=[str(self.source), "fixe", "o"]),
            patch.object(image_renamer, "atomic_write_bytes", side_effect=OSError("refus")),
        ):
            image_renamer.main()
        self.assertTrue(photo.exists())
        self.assertIn("Erreurs rencontrées : 1", self.output.getvalue())

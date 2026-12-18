import unittest

from SudCore.console import banner, get_emojis
from SudCore.format import format_duration, format_elapsed, format_size, format_size_short


class FormatTests(unittest.TestCase):
    def test_format_size(self):
        self.assertEqual(format_size(512), "512.00 O")
        self.assertEqual(format_size(2048), "2.00 Ko")

    def test_format_size_short(self):
        self.assertEqual(format_size_short(2048), "2.00K")

    def test_format_duration(self):
        self.assertEqual(format_duration(None), "--:--")
        self.assertEqual(format_duration(65), "01:05")
        self.assertEqual(format_duration(3725), "1:02:05")

    def test_format_elapsed(self):
        self.assertEqual(format_elapsed(12.34), "12.3s")
        self.assertEqual(format_elapsed(125), "2m05s")

    def test_emojis_ascii_fallback(self):
        self.assertEqual(get_emojis(False)["SUCCESS"], "[OK]")
        self.assertEqual(get_emojis(True)["SUCCESS"], "✅")

    def test_banner_contains_title_and_subtitle(self):
        text = banner("SudTest", "Sous-titre")
        self.assertIn("Sous-titre", text)
        self.assertGreater(len(text.strip()), 0)


if __name__ == "__main__":
    unittest.main()

"""Tests des outils vidéo et audio."""

import json
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import patch

from SudMedia import sound_extractor, video_compressor, video_converter
from SudMedia.utils.video import Engine, FFmpegError, Media, Target, encoding_options, parse_media

PHONE = Media(10.0, ("h264", "yuv420p"), [("aac", 2)])


def options(target, media):
    return " ".join(encoding_options(target, media))


class OptionsTests(unittest.TestCase):
    def test_reads_ffprobe_output(self):
        media = parse_media(json.dumps({
            "streams": [
                {"index": 0, "codec_type": "video", "disposition": {"attached_pic": 1}},
                {"index": 1, "codec_type": "video", "codec_name": "hevc", "pix_fmt": "yuv420p10le"},
                {"index": 2, "codec_type": "audio", "codec_name": "ac3", "channels": 6},
            ],
            "format": {"duration": "12.5"},
        }))
        self.assertEqual(media, Media(12.5, ("hevc", "yuv420p10le"), [("ac3", 6)], 0))

    def test_suitable_streams_are_copied(self):
        self.assertIn("-c:v copy -c:a copy", options(Target("MP4"), PHONE))
        self.assertIn("-c:a copy", options(Target("M4A"), PHONE))
        self.assertIn("libmp3lame", options(Target("MP3"), PHONE))
        for video in (("hevc", "yuv420p"), ("h264", "yuv420p10le")):
            self.assertIn("libx264", options(Target("MP4"), Media(1.0, video, [("aac", 2)])))
        self.assertNotIn("copy", encoding_options(Target("MP4"), PHONE, copy=False))

    def test_light_target_and_missing_streams(self):
        film = Media(1.0, ("h264", "yuv420p"), [("ac3", 6)])
        text = options(Target("MP4", "3", 720), film)
        for part in ("-crf 30", "min(ih,720)", "-b:a 96k", "-ac 2"):
            self.assertIn(part, text)
        with self.assertRaises(FFmpegError):
            encoding_options(Target("MP3"), Media(1.0, ("h264", "yuv420p")))
        with self.assertRaises(FFmpegError):
            encoding_options(Target("MKV"), Media(1.0, None, [("mp3", 2)]))


class ToolsTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)

    def run_tool(self, module, path, answers):
        output = StringIO()
        with (
            patch("sys.argv", ["outil", str(path)]),
            patch("builtins.input", side_effect=answers),
            redirect_stdout(output),
        ):
            return module.main(), output.getvalue()

    def test_missing_ffmpeg(self):
        path = self.folder / "a.mp4"
        path.write_bytes(b"")
        with patch.object(Engine, "find", return_value=None):
            code, text = self.run_tool(video_compressor, path, [])
        self.assertEqual(code, 2)
        self.assertIn("winget install", text)

    @unittest.skipUnless(Engine.find(), "FFmpeg n'est pas installé")
    def test_compress_convert_and_extract(self):
        engine = Engine.find()
        source = self.folder / "Été 1.mkv"
        subprocess.run(
            [
                engine.ffmpeg, "-v", "error", "-f", "lavfi", "-i",
                "testsrc2=size=322x240:rate=10:duration=2", "-f", "lavfi", "-i",
                "sine=duration=2", "-c:v", "libx264", "-crf", "5", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-metadata", "creation_time=2024-05-06T07:08:09Z", str(source),
            ],
            check=True,
        )
        code, text = self.run_tool(video_compressor, source, ["3", "4", "o"])
        self.assertEqual(code, 0, text)
        light = self.folder / "compressed" / "Été 1.mp4"
        self.assertLess(light.stat().st_size, source.stat().st_size)
        # La date de prise de vue reste, pour trier ses vidéos ensuite.
        tags = subprocess.run(
            [engine.ffprobe, "-v", "error", "-show_format", str(light)],
            capture_output=True, check=True,
        )
        self.assertIn(b"2024-05-06T07:08:09", tags.stdout)

        code, text = self.run_tool(video_converter, source, ["1", "o"])
        self.assertEqual(code, 0, text)
        media = engine.probe(self.folder / "converted" / "Été 1.mp4")
        self.assertEqual((media.video[0], media.sounds[0][0]), ("h264", "aac"))
        _, text = self.run_tool(video_converter, source, ["1", "o"])
        self.assertIn("Fichiers ignorés : 1", text)

        code, text = self.run_tool(sound_extractor, source, ["1", "o"])
        self.assertEqual(code, 0, text)
        song = self.folder / "audio" / "Été 1.mp3"
        self.assertIsNone(engine.probe(song).video)
        code, text = self.run_tool(video_converter, song, ["1", "o"])
        self.assertEqual(code, 1)
        self.assertIn("Pas d'image", text)
        # Un échec ne laisse rien derrière lui.
        self.assertEqual(list((song.parent / "converted").iterdir()), [])


if __name__ == "__main__":
    unittest.main()

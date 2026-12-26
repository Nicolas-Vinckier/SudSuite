"""Sud Video : allège des vidéos et des sons."""

import sys

from SudCore.console import configure_console_output, run_cli
from SudMedia.utils.video import SOUNDS, VIDEOS, Target, Tool, ask_choice, is_sound, run_tool

SIDES = {"1": None, "2": 1080, "3": 720, "4": 480}


def _ask(files):
    quality = ask_choice("🎯 QUALITÉ", ("Fidèle", "Équilibrée", "Légère"), "2")
    if all(is_sound(path) for path in files):
        return Target("M4A", quality)
    names = ("Inchangée", "1080p", "720p", "480p")
    return Target("MP4", quality, SIDES[ask_choice("📏 DÉFINITION MAXIMALE", names, "1")])


TOOL = Tool(
    banner="SudVideo",
    extensions=VIDEOS + SOUNDS,
    suffix="_compressed",
    neighbour="compressed",
    progress="Allègement",
    done="Fichiers allégés",
    ask=_ask,
)


def main():
    return run_tool(TOOL)


if __name__ == "__main__":
    configure_console_output()
    sys.exit(run_cli(main))

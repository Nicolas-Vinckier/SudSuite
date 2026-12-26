"""Sud Sound : extrait le son des vidéos."""

import sys

from SudCore.console import configure_console_output, run_cli
from SudMedia.utils.video import SOUND_FORMATS, VIDEOS, Tool, ask_format, run_tool

TOOL = Tool(
    banner="SudSound",
    extensions=VIDEOS,
    suffix="_audio",
    neighbour="audio",
    progress="Extraction",
    done="Sons extraits",
    ask=lambda files: ask_format(SOUND_FORMATS),
)


def main():
    return run_tool(TOOL)


if __name__ == "__main__":
    configure_console_output()
    sys.exit(run_cli(main))

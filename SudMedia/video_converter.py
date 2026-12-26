"""Sud Transcode : convertit des vidéos et des sons."""

import sys

from SudCore.console import configure_console_output, run_cli
from SudMedia.utils.video import (
    SOUND_FORMATS,
    SOUNDS,
    VIDEO_FORMATS,
    VIDEOS,
    Tool,
    ask_format,
    run_tool,
)

TOOL = Tool(
    banner="SudTranscode",
    extensions=VIDEOS + SOUNDS,
    suffix="_convert",
    neighbour="converted",
    progress="Conversion",
    done="Fichiers convertis",
    ask=lambda files: ask_format(VIDEO_FORMATS + SOUND_FORMATS),
)


def main():
    return run_tool(TOOL)


if __name__ == "__main__":
    configure_console_output()
    sys.exit(run_cli(main))

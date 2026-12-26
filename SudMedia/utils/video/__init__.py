"""Module video : conversion de vidéos et de sons par FFmpeg."""

from .ffmpeg import (
    SOUND_FORMATS,
    VIDEO_FORMATS,
    Engine,
    FFmpegError,
    Media,
    Target,
    encoding_options,
    parse_media,
)
from .workflow import SOUNDS, VIDEOS, Tool, ask_choice, ask_format, is_sound, run_tool

__all__ = [
    "SOUNDS",
    "SOUND_FORMATS",
    "VIDEOS",
    "VIDEO_FORMATS",
    "Engine",
    "FFmpegError",
    "Media",
    "Target",
    "Tool",
    "ask_choice",
    "ask_format",
    "encoding_options",
    "is_sound",
    "parse_media",
    "run_tool",
]

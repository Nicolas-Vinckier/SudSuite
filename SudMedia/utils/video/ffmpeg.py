"""Lecture et encodage par FFmpeg, installé à part."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
from collections.abc import Callable
from dataclasses import dataclass, field

from SudCore.format import format_duration

PROBE_TIMEOUT = 60
# Le H.264 courant exige des côtés pairs.
EVEN = "scale=trunc(iw/2)*2:trunc(ih/2)*2"
# Qualité : facteur H.264 (plus bas, plus fidèle) et débit du son.
QUALITIES = {"1": ("23", "160k"), "2": ("26", "128k"), "3": ("30", "96k")}

VIDEO_FORMATS = ("MP4", "MKV", "WebM")
SOUND_FORMATS = ("MP3", "M4A", "WAV", "FLAC")
# Pistes recopiées telles quelles. Un MP4 doit s'ouvrir partout : ni HEVC, ni 10 bits.
KEPT_VIDEO = {
    "MP4": ("h264",),
    "MKV": ("h264", "hevc", "vp8", "vp9", "av1"),
    "WebM": ("vp8", "vp9", "av1"),
}
KEPT_SOUND = {
    "MP4": ("aac", "mp3"),
    "MKV": ("aac", "mp3", "opus", "vorbis", "flac", "ac3", "eac3"),
    "WebM": ("opus", "vorbis"),
    "MP3": ("mp3",),
    "M4A": ("aac", "alac"),
    "FLAC": ("flac",),
}


class FFmpegError(RuntimeError):
    """FFmpeg n'a pas pu lire ou convertir un fichier."""


@dataclass(frozen=True)
class Target:
    """Format voulu ; avec ``quality``, le fichier est allégé.

    ``side`` limite le petit côté de l'image.
    """

    format: str
    quality: str | None = None
    side: int | None = None

    @property
    def extension(self) -> str:
        return f".{self.format.lower()}"

    @property
    def is_video(self) -> bool:
        return self.format in VIDEO_FORMATS


@dataclass
class Media:
    """Contenu d'un fichier, d'après ffprobe."""

    seconds: float | None = None
    video: tuple[str, str] | None = None  # codec et format des pixels
    sounds: list[tuple[str, int]] = field(default_factory=list)  # codec et canaux
    cover: int | None = None  # piste de la pochette d'un album


def parse_media(text: str) -> Media:
    data = json.loads(text)
    seconds = data.get("format", {}).get("duration")
    media = Media(seconds=float(seconds) if seconds else None)
    for stream in data["streams"]:
        kind = stream.get("codec_type")
        codec = stream.get("codec_name", "")
        if kind == "video" and stream.get("disposition", {}).get("attached_pic") == 1:
            if media.cover is None:
                media.cover = stream["index"]
        elif kind == "video" and media.video is None:
            media.video = (codec, stream.get("pix_fmt", ""))
        elif kind == "audio":
            media.sounds.append((codec, stream.get("channels", 2)))
    return media


def _keeps_video(target: Target, media: Media) -> bool:
    codec, pixels = media.video
    if target.quality or codec not in KEPT_VIDEO[target.format]:
        return False
    return target.format != "MP4" or pixels in ("yuv420p", "yuvj420p")


def _keeps_sound(target: Target, media: Media) -> bool:
    kept = () if target.quality else KEPT_SOUND.get(target.format, ())
    return all(codec in kept for codec, _ in media.sounds)


def _video_options(target: Target, media: Media, copy: bool) -> list[str]:
    if media.video is None:
        raise FFmpegError("Pas d'image dans ce fichier : choisissez un format de son")
    # Sous-titres et pistes de données ne passent pas d'un format à l'autre.
    options = ["-map", "0:V:0", "-map", "0:a?"]
    if copy and _keeps_video(target, media):
        return [*options, "-c:v", "copy"]
    if target.format == "WebM":
        return [
            *options, "-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-deadline", "good",
            "-cpu-used", "4", "-row-mt", "1", "-pix_fmt", "yuv420p",
        ]
    scale = EVEN
    if target.side:
        width, height = (f"trunc(min({side},{target.side})/2)*2" for side in ("iw", "ih"))
        scale = f"scale=w='if(gt(iw,ih),-2,{width})':h='if(gt(iw,ih),{height},-2)'"
    crf = QUALITIES[target.quality][0] if target.quality else "20"
    return [*options, "-vf", scale, "-c:v", "libx264", "-crf", crf, "-pix_fmt", "yuv420p"]


def _sound_options(target: Target, media: Media, copy: bool) -> list[str]:
    if copy and _keeps_sound(target, media):
        return ["-c:a", "copy"]
    # Opus refuse certaines dispositions de haut-parleurs.
    stereo = ["-ac", "2"] if any(channels > 2 for _, channels in media.sounds) else []
    if target.quality:
        return ["-c:a", "aac", "-b:a", QUALITIES[target.quality][1], *stereo]
    if target.format == "WebM":
        return ["-c:a", "libopus", "-b:a", "128k", *stereo]
    if target.format == "MP3":
        return ["-c:a", "libmp3lame", "-q:a", "2"]
    if target.format == "WAV":
        return ["-c:a", "pcm_s16le"]
    if target.format == "FLAC":
        # Un son déjà compressé n'a rien à gagner à plus de 16 bits.
        exact = all(codec.startswith("pcm") or codec == "alac" for codec, _ in media.sounds)
        return ["-c:a", "flac", *([] if exact else ["-sample_fmt", "s16"])]
    return ["-c:a", "aac", "-b:a", "192k"]


def encoding_options(target: Target, media: Media, *, copy: bool = True) -> list[str]:
    """Options d'encodage ; ``copy`` garde les pistes qui conviennent déjà."""
    if target.is_video:
        options = _video_options(target, media, copy)
    else:
        if not media.sounds:
            raise FFmpegError("Pas de son dans ce fichier")
        options = ["-map", "0:a:0"]
        if media.cover is not None and target.format != "WAV":
            options += ["-map", f"0:{media.cover}", "-c:v", "copy"]
            options += ["-disposition:v", "attached_pic"]
    options += _sound_options(target, media, copy)
    if target.format in ("MP4", "M4A"):
        options += ["-movflags", "+faststart"]
    elif target.format == "MP3":
        # Windows ne lit pas les titres écrits dans une version plus récente.
        options += ["-id3v2_version", "3"]
    return options


class Engine:
    def __init__(self, ffmpeg: str, ffprobe: str):
        self.ffmpeg = ffmpeg
        self.ffprobe = ffprobe

    @classmethod
    def find(cls) -> Engine | None:
        programs = shutil.which("ffmpeg"), shutil.which("ffprobe")
        return cls(*programs) if all(programs) else None

    def probe(self, path: str) -> Media:
        command = [
            self.ffprobe, "-v", "error", "-protocol_whitelist", "file",
            "-show_streams", "-show_format", "-of", "json", os.path.abspath(path),
        ]
        try:
            result = subprocess.run(
                command, capture_output=True, encoding="utf-8", errors="replace",
                stdin=subprocess.DEVNULL, timeout=PROBE_TIMEOUT, check=True,
            )
            return parse_media(result.stdout)
        except (subprocess.SubprocessError, ValueError, KeyError) as error:
            raise FFmpegError("Fichier illisible ou abîmé") from error

    def is_ready(self, path: str, target: Target) -> bool:
        """Vrai si un fichier qui a déjà cette extension n'a rien à convertir.

        Un MP4 peut contenir une vidéo que peu d'appareils savent lire.
        """
        if not target.is_video:
            return True
        media = self.probe(path)
        return (media.video is None or _keeps_video(target, media)) and _keeps_sound(target, media)

    def _encode(self, source, media, output, options, tell) -> None:
        # Une fausse vidéo ne peut ainsi rien aller chercher sur Internet, et la
        # date de prise de vue est gardée.
        command = [
            self.ffmpeg, "-hide_banner", "-nostdin", "-v", "error", "-nostats",
            "-progress", "pipe:1", "-protocol_whitelist", "file",
            "-i", os.path.abspath(source), "-y", "-map_metadata", "0", *options, output,
        ]
        with tempfile.TemporaryFile() as errors:
            process = subprocess.Popen(
                command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors,
                encoding="utf-8", errors="replace",
            )
            try:
                for line in process.stdout:
                    name, _, value = line.strip().partition("=")
                    if name == "out_time_us" and value.isdigit() and media.seconds:
                        tell(min(1.0, int(value) / 1e6 / media.seconds))
                code = process.wait()
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                process.stdout.close()
            if code:
                errors.seek(0)
                lines = errors.read().decode("utf-8", "replace").strip().splitlines()
                raise FFmpegError(f"Échec de FFmpeg : {lines[0] if lines else code}")

    def _check(self, media: Media, output: str, target: Target) -> None:
        """Un fichier coupé est lu sans erreur, mais donne une vidéo trop courte."""
        made = self.probe(output).seconds or 0.0
        if target.is_video and media.seconds and made < 0.95 * media.seconds - 1:
            raise FFmpegError(
                f"Fichier incomplet ou abîmé : {format_duration(made)} lisibles "
                f"sur {format_duration(media.seconds)}"
            )

    def convert(
        self,
        source: str,
        output: str,
        target: Target,
        *,
        accept: Callable[[int], bool] = lambda size: True,
        tell: Callable[[float], None] = lambda part: None,
    ) -> int | None:
        """Convertit ``source`` et renvoie le poids obtenu.

        ``accept`` décide, d'après ce poids, si le résultat est gardé ; sinon rien
        n'est écrit et ``None`` est renvoyé.
        """
        media = self.probe(source)
        folder = os.path.dirname(os.path.abspath(output))
        with tempfile.TemporaryDirectory(prefix=".sudsuite_", dir=folder) as temporary:
            made = os.path.join(temporary, f"0{target.extension}")

            def attempt(copy):
                options = encoding_options(target, media, copy=copy)
                self._encode(source, media, made, options, tell)
                self._check(media, made, target)

            try:
                attempt(True)
            except FFmpegError:
                if encoding_options(target, media) == encoding_options(target, media, copy=False):
                    raise
                # Certaines pistes ne supportent pas la recopie : elles sont réencodées.
                attempt(False)
            size = os.path.getsize(made)
            if not accept(size):
                return None
            os.replace(made, output)
            return size

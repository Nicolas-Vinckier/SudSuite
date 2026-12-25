"""Date de prise de vue, lue dans la photo ou la vidéo elle-même, sinon dans son nom."""

import datetime
import os
import re
import struct

from PIL import Image

_EXIF_FOLDER = 0x8769
_ORIGINAL = 0x9003
_DIGITIZED = 0x9004
_CHANGED = 0x0132
# Secondes entre 1904, origine des dates MP4 et MOV, et 1970.
_FROM_1904 = 2_082_844_800
_VIDEO_BOXES = (b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip")
_HEIC_BRANDS = (b"heic", b"heix", b"heim", b"heis", b"hevc", b"mif1", b"msf1")
_HEIC_MARKS = (b"Exif\0\0II*\0", b"Exif\0\0MM\0*")
# L'année vient toujours en premier : « 01022024 » serait ambigu.
_NAME_DATE = re.compile(r"(?<![0-9])([0-9]{4})([-_.]?)([0-9]{2})\2([0-9]{2})")
_NAME_TIME = re.compile(
    r"(?: at |_at_|-at-| à | a\u0300 |[ _.T-])?"
    r"([0-9]{2})([-_.]?)([0-9]{2})\2([0-9]{2})(?:[0-9]{3})?(?![0-9])"
)
_UNREADABLE = (
    OSError, OverflowError, SyntaxError, ValueError, struct.error, Image.DecompressionBombError,
)


def _date_from_exif(exif):
    details = exif.get_ifd(_EXIF_FOLDER)
    for text in (details.get(_ORIGINAL), details.get(_DIGITIZED), exif.get(_CHANGED)):
        try:
            date = datetime.datetime.strptime(str(text)[:19], "%Y:%m:%d %H:%M:%S")
        except ValueError:
            # Absente, ou « 0000:00:00 00:00:00 » si l'appareil n'a jamais été réglé.
            continue
        if 1900 <= date.year <= 2100:
            return date
    return None


def _heic_date(file):
    """Pillow ne lit pas le HEIC : chercher directement son bloc EXIF."""
    file.seek(0)
    data = file.read()
    places = [place for mark in _HEIC_MARKS if (place := data.find(mark)) >= 0]
    if not places:
        return None
    exif = Image.Exif()
    exif.load(data[min(places):])
    return _date_from_exif(exif)


def _find_box(file, place, wanted):
    """Place du contenu d'un bloc MP4, parmi ceux qui se suivent depuis `place`."""
    while True:
        file.seek(place)
        size, kind = struct.unpack(">I4s", file.read(8))
        header = 8
        if size == 1:
            size, header = struct.unpack(">Q", file.read(8))[0], 16
        if kind == wanted:
            return place + header
        if size < header:
            raise ValueError("bloc introuvable")
        place += size


def _video_date(file):
    """Une vidéo note l'heure universelle : elle est ramenée à l'heure du PC."""
    file.seek(_find_box(file, _find_box(file, 0, b"moov"), b"mvhd"))
    version = file.read(4)[0]
    if version == 1:
        seconds = struct.unpack(">Q", file.read(8))[0]
    else:
        seconds = struct.unpack(">I", file.read(4))[0]
    seconds -= _FROM_1904
    if seconds <= 0:
        return None
    date = datetime.datetime.fromtimestamp(seconds)
    return date if date.year <= 2100 else None


def taken_date(path):
    """Date de prise de vue, ou None si le fichier ne l'indique pas."""
    try:
        with open(path, "rb") as file:
            start = file.read(12)
            if start[4:8] == b"ftyp" and start[8:12] in _HEIC_BRANDS:
                return _heic_date(file)
            if start[4:8] in _VIDEO_BOXES:
                return _video_date(file)
            file.seek(0)
            with Image.open(file) as image:
                return _date_from_exif(image.getexif())
    except _UNREADABLE:
        return None


def name_date(name):
    """Jour et heure écrits dans un nom ; l'heure, ou les deux, peuvent valoir None."""
    for match in _NAME_DATE.finditer(name):
        year, _sign, month, day = match.groups()
        rest = name[match.end():]
        try:
            date = datetime.date(int(year), int(month), int(day))
        except ValueError:
            continue
        if not 1900 <= date.year <= 2100:
            continue
        time = None
        if found := _NAME_TIME.match(rest):
            hour, _sign, minute, second = found.groups()
            try:
                time = datetime.time(int(hour), int(minute), int(second))
            except ValueError:
                pass
        # Un nombre plus long n'est pas une date.
        if time is not None or not re.match("[0-9]", rest):
            return date, time
    return None, None


def media_date(path):
    """Date d'un média et son origine : « prise de vue », « nom » ou « modification »."""
    taken = taken_date(path)
    if taken is not None:
        return taken, "prise de vue"
    modified = datetime.datetime.fromtimestamp(os.path.getmtime(path))
    day, time = name_date(os.path.splitext(os.path.basename(path))[0])
    if day is None:
        return modified, "modification"
    # Sans heure dans le nom, celle du fichier sert si c'est le même jour.
    if time is None and modified.date() == day:
        return modified, "nom"
    return datetime.datetime.combine(day, time or datetime.time()), "nom"

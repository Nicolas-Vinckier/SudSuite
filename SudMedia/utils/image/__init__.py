"""Module image : extensions multimédias, configuration Pillow, redimensionnement et sauvegarde."""

from .cli import collect_image_inputs, print_image_size, print_original_dimensions
from .constants import (
    IMAGE_EXTENSIONS,
    IMAGE_OUTPUT_FORMATS,
    MEDIA_EXTENSIONS,
    RESIZE_METHODS,
    VIDEO_EXTENSIONS,
)
from .pillow import (
    configure_pillow,
    get_original_image_quality,
    image_save_options,
    prepare_image_for_format,
    prepare_image_for_quality,
)
from .resize import resize_image
from .svg import is_svg, missing_svg_renderer, open_image
from .taken import media_date, name_date, taken_date
from .workers import image_workers

__all__ = [
    "IMAGE_EXTENSIONS",
    "IMAGE_OUTPUT_FORMATS",
    "MEDIA_EXTENSIONS",
    "RESIZE_METHODS",
    "VIDEO_EXTENSIONS",
    "collect_image_inputs",
    "configure_pillow",
    "get_original_image_quality",
    "image_save_options",
    "image_workers",
    "is_svg",
    "media_date",
    "missing_svg_renderer",
    "name_date",
    "open_image",
    "prepare_image_for_format",
    "prepare_image_for_quality",
    "print_image_size",
    "print_original_dimensions",
    "resize_image",
    "taken_date",
]

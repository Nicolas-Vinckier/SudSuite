"""Formatage commun des tailles et des durées."""

from __future__ import annotations


def format_size(size_in_bytes: int | float) -> str:
    """Formate un nombre d'octets avec les unités françaises (O, Ko, Mo, Go, To)."""
    value = float(size_in_bytes)
    for unit in ("O", "Ko", "Mo", "Go", "To"):
        if abs(value) < 1024.0 or unit == "To":
            return f"{value:.2f} {unit}"
        value /= 1024.0

    raise AssertionError("Unité de taille introuvable")


def format_size_short(size_in_bytes: int | float) -> str:
    """Formate une taille de façon compacte pour les barres étroites."""
    value = float(size_in_bytes)
    for unit in ("O", "K", "M", "G", "T"):
        if abs(value) < 1024.0 or unit == "T":
            if abs(value) >= 100:
                return f"{value:.0f}{unit}"
            if abs(value) >= 10:
                return f"{value:.1f}{unit}"
            return f"{value:.2f}{unit}"
        value /= 1024.0
    raise AssertionError("Unité de taille introuvable")


def format_duration(seconds: float | None) -> str:
    """Formate une durée en ``mm:ss`` ou ``h:mm:ss`` (``--:--`` si inconnue)."""
    if seconds is None:
        return "--:--"
    total_seconds = max(0, int(seconds))
    hours, remainder = divmod(total_seconds, 3600)
    minutes, secs = divmod(remainder, 60)
    if hours:
        return f"{hours:d}:{minutes:02d}:{secs:02d}"
    return f"{minutes:02d}:{secs:02d}"


def format_elapsed(seconds: float) -> str:
    """Formate une durée écoulée en ``12.3s`` ou ``2m05s``."""
    if seconds < 60:
        return f"{seconds:.1f}s"
    minutes, sec = divmod(int(seconds), 60)
    return f"{minutes}m{sec:02d}s"

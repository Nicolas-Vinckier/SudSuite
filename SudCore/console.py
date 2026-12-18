"""Configuration commune de la console pour les outils de SudSuite."""

from __future__ import annotations

import os
import sys
from collections.abc import Callable


def configure_console_output() -> None:
    """Configure la sortie UTF-8 quand le terminal courant le permet."""
    if sys.platform == "win32":
        # Active le traitement VT100 dans les consoles Windows compatibles.
        os.system("")

    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is None:
            continue
        try:
            reconfigure(encoding="utf-8")
        except (AttributeError, LookupError, OSError):
            # Une sortie redirigée ou remplacée (tests, IDE) n'est pas toujours
            # reconfigurable ; l'outil reste utilisable avec son encodage courant.
            pass


def ask_path(prompt: str) -> str | None:
    """Demande un chemin ; ``0`` ou une saisie vide annule et renvoie ``None``."""
    answer = input(f"{prompt} (0 = retour) : ").strip().strip("\"'").strip()
    return None if answer in {"", "0"} else answer


def console_supports_utf8() -> bool:
    """Indique si la sortie standard courante est en UTF-8."""
    return (getattr(sys.stdout, "encoding", "") or "").lower() == "utf-8"


# Emojis de l'interface : (symbole, repli ASCII quand le terminal n'est pas UTF-8).
_EMOJIS: dict[str, tuple[str, str]] = {
    "ALERT": ("🚨", "[ALERT]"),
    "BACK": ("🔙", "[BACK]"),
    "BOX": ("📦", "[BOX]"),
    "BYE": ("👋", "[BYE]"),
    "CHART": ("📊", "[STATS]"),
    "CLOUD": ("☁️", "[CLOUD]"),
    "COMPASS": ("🧭", "[MENU]"),
    "COPY": ("📄", "[COPY]"),
    "DOOR": ("🚪", "[EXIT]"),
    "ERROR": ("❌", "[ERROR]"),
    "FILE": ("📄", "[FILE]"),
    "FOLDER": ("📂", "[DIR]"),
    "GEAR": ("⚙️", "[CFG]"),
    "HOURGLASS": ("⏳", "[WAIT]"),
    "INBOX": ("📥", "[IN]"),
    "LIGHTNING": ("⚡", "[SPEED]"),
    "LOCK": ("🔒", "[LOCK]"),
    "MINUS": ("➖", "[-]"),
    "OUTBOX": ("📤", "[OUT]"),
    "PENCIL": ("✏️", "[EDIT]"),
    "PLUS": ("➕", "[+]"),
    "POINTER": ("👉", ">"),
    "RETURN": ("↩️", "[RETURN]"),
    "ROCKET": ("🚀", "[START]"),
    "SCALES": ("⚖️", "[COMPARE]"),
    "SEARCH": ("🔍", "[SCAN]"),
    "SHIELD": ("🛡️", "[SHIELD]"),
    "SHUFFLE": ("🔀", "[SWITCH]"),
    "STOP": ("⏹️", "[STOP]"),
    "STOPWATCH": ("⏱️", "[TIME]"),
    "SUCCESS": ("✅", "[OK]"),
    "SYNC": ("🔄", "[SYNC]"),
    "TARGET": ("🎯", "[TARGET]"),
    "TEST": ("🧪", "[TEST]"),
    "TRASH": ("🗑️", "[DEL]"),
    "UNLOCK": ("🔓", "[UNLOCK]"),
    "WARN": ("⚠️", "[WARN]"),
}


def get_emojis(use_utf8: bool = True) -> dict[str, str]:
    """Renvoie la table d'emojis, avec repli ASCII si ``use_utf8`` est faux."""
    index = 0 if use_utf8 else 1
    return {name: variants[index] for name, variants in _EMOJIS.items()}


def safe_print(msg: object = "", end: str = "\n", flush: bool = False) -> None:
    """Affiche un message en retirant les caractères non encodables au besoin."""
    try:
        print(msg, end=end, flush=flush)
    except UnicodeEncodeError:
        clean_msg = str(msg).encode("ascii", "ignore").decode("ascii")
        print(clean_msg, end=end, flush=flush)


def banner(text: str, subtitle: str = "", font: str = "standard") -> str:
    """Génère le bandeau ASCII d'un outil ; texte simple si ``pyfiglet`` est absent."""
    try:
        import pyfiglet

        lines = [
            line.rstrip()
            for line in pyfiglet.figlet_format(text, font=font, width=200).splitlines()
        ]
    except ImportError:
        lines = [f"=== {text} ==="]
    while lines and not lines[-1]:
        lines.pop()
    if subtitle:
        width = max(len(line) for line in lines)
        lines.append(subtitle.center(width).rstrip())
    return "\n" + "\n".join(lines) + "\n"


def print_banner(text: str, subtitle: str = "") -> None:
    """Affiche le bandeau ASCII d'un outil."""
    safe_print(banner(text, subtitle))


def run_cli(main: Callable[[], int | None]) -> int:
    """Exécute ``main`` et gère Ctrl+C / fin de saisie proprement ; renvoie le code de sortie."""
    try:
        result = main()
    except (KeyboardInterrupt, EOFError):
        safe_print("\n⏹️  Interrompu.")
        return 130
    return result if isinstance(result, int) else 0

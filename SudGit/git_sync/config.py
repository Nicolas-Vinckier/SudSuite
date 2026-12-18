"""Chargement et sauvegarde de la configuration de SudGit Sync."""

import os

from SudCore.console import safe_print
from SudCore.files import atomic_write_json, read_json

from .emojis import E, UTF8_SYSTEM, refresh_emojis

CONFIG_FILE = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "sud_git_config.json"
)


def default_config() -> dict:
    """Retourne une configuration vide avec les valeurs par défaut."""
    return {"depots": [], "intervalle": 60, "parallelisme": 5}


def load_config() -> dict:
    """Charge la configuration, complète les clés manquantes et applique le mode émojis."""
    if not os.path.exists(CONFIG_FILE):
        return default_config()

    config = read_json(CONFIG_FILE)
    if not isinstance(config, dict):
        safe_print(
            f"{E['ERROR']} \033[91mErreur de lecture de la configuration. Fichier corrompu.\033[0m"
        )
        return default_config()

    for key, value in default_config().items():
        config.setdefault(key, value)
    config.setdefault("use_emojis", UTF8_SYSTEM)
    refresh_emojis(config["use_emojis"])
    return config


def save_config(config: dict) -> None:
    """Sauvegarde la configuration de façon atomique."""
    try:
        atomic_write_json(CONFIG_FILE, config)
    except OSError as e:
        safe_print(f"{E['ERROR']} \033[91mErreur lors de la sauvegarde : {e}\033[0m")

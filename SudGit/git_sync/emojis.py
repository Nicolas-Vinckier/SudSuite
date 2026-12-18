"""Table d'émojis partagée, rafraîchie selon la configuration."""

from SudCore.console import console_supports_utf8, get_emojis

UTF8_SYSTEM = console_supports_utf8()

# Dictionnaire unique, mis à jour en place pour que tous les modules voient le changement.
E: dict[str, str] = get_emojis(UTF8_SYSTEM)


def refresh_emojis(use_emojis: bool) -> None:
    """Met à jour la table d'émojis selon le mode choisi."""
    E.clear()
    E.update(get_emojis(use_emojis))

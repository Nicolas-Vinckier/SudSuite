"""Point d'entrée unique de SudSuite.

    python sudsuite.py                      menu principal
    python sudsuite.py media                menu de SudMedia
    python sudsuite.py media compressor     lance directement un outil
    python sudsuite.py --list               liste les packages
"""

from __future__ import annotations

import sys
from collections.abc import Sequence

from SudCore.console import banner, run_cli
from SudCore.launcher import Entry, launch
from SudGit import launcher as git
from SudMedia import launcher as media
from SudSecurity import launcher as security

def _package_entry(key: str, module) -> Entry:
    return Entry(
        key,
        module.TITLE,
        module.DESCRIPTION,
        action=lambda argv: module.main(list(argv)),
    )


PACKAGES: tuple[Entry, ...] = (
    _package_entry("media", media),
    _package_entry("git", git),
    _package_entry("security", security),
)


def main(argv: Sequence[str] | None = None) -> int:
    return launch("SudSuite", PACKAGES, argv, banner=banner("SudSuite"))


if __name__ == "__main__":
    sys.exit(run_cli(main))

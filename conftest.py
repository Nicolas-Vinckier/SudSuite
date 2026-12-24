"""Configuration commune des tests."""

import os
import tempfile

# Les outils renvoient des chemins complets : si TEMP contient un nom court de Windows
# (« RUNNER~1 » sur GitHub), les tests doivent comparer avec le nom long.
tempfile.tempdir = os.path.realpath(tempfile.gettempdir())

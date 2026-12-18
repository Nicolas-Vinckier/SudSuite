"""Interface en ligne de commande de Sud OCR."""

from __future__ import annotations

import argparse
import sys
from datetime import datetime
from pathlib import Path

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.cli import paths_or_prompt, print_summary
from SudMedia.utils.ocr import TesseractBackend, find_tesseract, process_documents


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Extrait le texte des images et PDF.")
    parser.add_argument("paths", nargs="*", help="Images, PDF ou dossiers")
    parser.add_argument("-o", "--output", help="Dossier de sortie")
    parser.add_argument("-l", "--language", default="fra+eng", help="Langues Tesseract (défaut : fra+eng)")
    parser.add_argument("--dpi", type=int, default=300, help="Résolution des pages PDF scannées")
    parser.add_argument("--tesseract", help="Chemin explicite vers tesseract.exe")
    return parser


def main(argv=None) -> int:
    configure_console_output()
    print_banner("SudOCR")
    args = build_parser().parse_args(argv)
    paths = paths_or_prompt(args.paths, "📂 Image, PDF ou dossier")
    if not paths:
        return 0
    output = Path(args.output) if args.output else Path.cwd() / (
        f"SudOCR_{datetime.now():%Y%m%d_%H%M%S}"
    )
    executable = find_tesseract(args.tesseract)
    if args.tesseract and executable is None:
        print(f"❌ Exécutable Tesseract introuvable : {args.tesseract}")
        return 2
    backend = TesseractBackend(executable) if executable else None
    if backend is None:
        print("⚠️  Tesseract absent : seuls les PDF contenant déjà du texte pourront être extraits.")

    result = process_documents(
        paths,
        output,
        backend,
        language=args.language,
        dpi=max(72, min(600, args.dpi)),
    )
    summary = [
        f"✅ Documents traités : {len(result.documents)}",
        f"📄 Fichiers texte créés : {len(result.outputs)}",
        f"📂 Sortie : {output.resolve()}",
    ]
    if result.errors:
        summary.append(f"⚠️  Erreurs : {len(result.errors)}")
        summary.extend(f"    • {error}" for error in result.errors)
    print_summary(summary)
    return 0 if result.documents else 1


if __name__ == "__main__":
    sys.exit(run_cli(main))

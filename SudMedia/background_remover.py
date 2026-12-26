"""Sud Cutout : supprime l'arrière-plan des images, sans rien envoyer."""

import os
import sys

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import ask_yes_no, paths_or_prompt
from SudMedia.utils.cutout import MODEL_SIZE, Cutter, download_model, is_ready, missing_engine
from SudMedia.utils.filesystem import collect_target_files, reserve_output_path
from SudMedia.utils.image import (
    configure_pillow,
    image_save_options,
    missing_svg_renderer,
    open_image,
    prepare_image_for_format,
)
from SudMedia.utils.image_workflow import save_image
from SudMedia.utils.metrics import print_processing_summary

configure_console_output()

try:
    from PIL import Image, ImageOps

    configure_pillow(Image)
except ImportError:
    print("❌ La bibliothèque 'Pillow' n'est pas installée.")
    print("Veuillez l'installer avec la commande suivante :")
    print("   pip install Pillow")
    sys.exit(1)

VALID_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".bmp", ".tiff", ".svg", ".gif")
FORMATS = {"1": ("PNG", ".png"), "2": ("JPEG", ".jpg")}
INVALID = "❌ Répondez par o ou n."


def _ask_format():
    print("\n--- 🎨 NOUVEAU FOND ---\n1. Transparent (PNG)\n2. Blanc (JPEG)")
    choice = input("Votre choix (par défaut 1) : ").strip() or "1"
    if choice not in FORMATS:
        print("❌ Choix invalide.")
        raise SystemExit(1)
    return FORMATS[choice]


def remove_background(cutter, path, output, image_format):
    """Détoure une image ; l'ignore si c'est déjà fait ou sans sujet."""
    if os.path.exists(output):
        return "skipped", 0, 0
    with open_image(path) as source:
        image = ImageOps.exif_transpose(source)
        # Le résultat est en couleurs : un profil d'un autre type ne convient plus.
        icc = source.info.get("icc_profile") if image.mode in ("RGB", "RGBA", "P") else None
        result = cutter.cut(image)
    if result is None:
        print(f"\n⏩ {os.path.basename(path)} : aucun sujet trouvé")
        return "skipped", 0, 0
    options = image_save_options(image_format)
    if icc:
        options["icc_profile"] = icc
    result.info.clear()
    save_image(prepare_image_for_format(result, image_format), output, image_format, **options)
    return True, os.path.getsize(path), os.path.getsize(output)


def main():
    print_banner("SudCutout")
    paths = paths_or_prompt(sys.argv[1:], "Glissez une image ou un dossier (ou entrez le chemin)")
    if not paths:
        return 0
    files = collect_target_files(paths, VALID_EXTENSIONS, item_label="une image supportée")
    if not files:
        print("❌ Aucun fichier image trouvé.")
        return 1
    if message := missing_engine() or missing_svg_renderer(files):
        print(f"❌ {message}")
        return 1
    print(f"✅ {len(files)} image(s) détectée(s).")
    image_format, extension = _ask_format()

    if not is_ready():
        print(
            f"📥 Le modèle de détourage ({MODEL_SIZE / 1024**2:.0f} Mo) est à télécharger une "
            "fois, depuis GitHub. Vos images restent sur ce PC."
        )
        if not ask_yes_no("Le télécharger ?", True, invalid_message=INVALID):
            print("🚫 Opération annulée.")
            return 0

    first = os.path.abspath(paths[0])
    folder = (
        first + "_cutout"
        if os.path.isdir(first)
        else os.path.join(os.path.dirname(first), "cutout")
    )
    print(f"\n📂 Dossier de sortie : {folder}")
    if not ask_yes_no(f"🚀 Détourer {len(files)} image(s) ?", True, invalid_message=INVALID):
        print("🚫 Opération annulée.")
        return 0

    if not is_ready():
        try:
            download_model()
        except (OSError, ValueError) as error:
            print(f"❌ Le modèle n'a pas pu être téléchargé : {error}")
            return 1
        print("✅ Modèle téléchargé.")
    cutter = Cutter()
    os.makedirs(folder, exist_ok=True)
    # Noms attribués dans l'ordre du lot : une relance retrouve les mêmes.
    names = set()
    outputs = []
    for path in files:
        stem = os.path.splitext(os.path.basename(path))[0]
        outputs.append(reserve_output_path(os.path.join(folder, stem + extension), names))

    def process(path, index, *, reserved_paths, progress):
        progress.set_item(path)
        return remove_background(cutter, path, outputs[index], image_format)

    # Le modèle occupe déjà tous les cœurs : une image à la fois.
    stats = process_batch(
        files,
        process,
        label="Détourage",
        success_status="Détourée",
        interrupt_message="\n⚠️  Interruption : les images restantes n'ont pas été traitées.",
        report_error=lambda path, error: print(f"\n❌ {os.path.basename(path)} : {error}"),
    )
    print_processing_summary(stats, item_label="Images détourées", output_path=folder)
    return 1 if stats.error_count else 0


if __name__ == "__main__":
    sys.exit(run_cli(main))

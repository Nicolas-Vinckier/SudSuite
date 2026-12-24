import os
import sys

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import paths_or_prompt
from SudMedia.utils.filesystem import collect_target_files, reserve_output_path
from SudMedia.utils.image import (
    configure_pillow,
    IMAGE_OUTPUT_FORMATS,
    image_save_options,
    image_workers,
    missing_svg_renderer,
    open_image,
    prepare_image_for_format,
)
from SudMedia.utils.image_workflow import ask_output_format, save_image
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

# --- CONFIGURATION & CONSTANTES ---
VALID_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".bmp", ".tiff", ".svg", ".gif")


def _output_path(input_path, target_ext, output_dir):
    """Nom de fichier prévisible, sans horodatage, pour permettre l'idempotence."""
    base_name = os.path.splitext(os.path.basename(input_path))[0]
    return os.path.join(output_dir, f"{base_name}{target_ext}")


def convert_image(
    input_path,
    target_format,
    target_ext,
    output_dir,
    silent=False,
    output_path=None,
    progress=None,
):
    """Convertit une image unique ou l'ignore si elle existe déjà."""
    try:
        original_size = os.path.getsize(input_path)

        output_path = output_path or _output_path(input_path, target_ext, output_dir)

        # Vérification si déjà fait
        if os.path.exists(output_path):
            if progress:
                progress.set_item(input_path, "Déjà converti")
            return "skipped", 0, 0

        if progress:
            progress.set_item(input_path, "Ouverture")
        with open_image(input_path) as source_image:
            img = ImageOps.exif_transpose(source_image)

        if progress:
            progress.set_item(input_path, "Conversion")
        img = prepare_image_for_format(img, target_format)

        # Sauvegarde
        save_params = image_save_options(target_format, quality=100)

        if progress:
            progress.set_item(input_path, "Sauvegarde")
        save_image(img, output_path, target_format, **save_params)

        new_size = os.path.getsize(output_path)
        return True, original_size, new_size
    except Exception as e:
        if not silent:
            print(f"\n❌ Erreur lors de la conversion de {input_path}: {e}")
        return False, 0, 0


def _collect_images(paths):
    """Collecte les images à convertir (quitte si aucune)."""
    print("🔍 Analyse des fichiers...")
    files = collect_target_files(
        paths,
        VALID_EXTENSIONS,
        item_label="une image supportée",
    )

    if not files:
        print("❌ Aucun fichier image trouvé.")
        sys.exit(1)

    if message := missing_svg_renderer(files):
        print(f"❌ {message}")
        sys.exit(1)

    print(f"🚀 {len(files)} images détectées.")
    return files


def _ask_target_format():
    """Demande le format cible et retourne (format, extension)."""
    print("\n--- 🎯 SÉLECTION DU FORMAT CIBLE ---")
    return ask_output_format(
        IMAGE_OUTPUT_FORMATS, "\nChoisissez le format cible (numéro) : "
    )


def _convert_all(files, target_format, target_ext, output_dir):
    # Noms attribués dans l'ordre du lot : une relance retrouve les mêmes.
    names = set()
    output_paths = [
        reserve_output_path(_output_path(path, target_ext, output_dir), names)
        for path in files
    ]

    def convert(path, index, *, reserved_paths, progress):
        return convert_image(
            path,
            target_format,
            target_ext,
            output_dir,
            silent=True,
            output_path=output_paths[index],
            progress=progress,
        )

    return process_batch(
        files,
        convert,
        label="Conversion",
        success_status="Converti",
        interrupt_message="\n\n⚠️  Interruption par l'utilisateur. Arrêt du traitement...",
        workers=image_workers(files),
    )


def main():
    print_banner("SudConverter")

    paths = paths_or_prompt(sys.argv[1:], "Glissez une image ou un dossier (ou entrez le chemin)")
    if not paths:
        return

    files = _collect_images(paths)
    target_format, target_ext = _ask_target_format()

    first_arg = paths[0]
    if os.path.isdir(first_arg):
        output_dir = first_arg.rstrip("/\\") + "_convert"
    else:
        output_dir = os.path.join(
            os.path.dirname(os.path.abspath(first_arg)), "converted"
        )

    print(f"\n📂 Dossier de sortie : {output_dir}")
    confirm = (
        input(
            f"⚠️  Les images seront converties en {target_format}. Continuer ? (O/n) : "
        )
        .strip()
        .lower()
    )
    if confirm == "n":
        print("🚫 Opération annulée.")
        sys.exit(0)

    if not os.path.exists(output_dir):
        os.makedirs(output_dir)

    print("\n--- ⚙️ TRAITEMENT EN COURS ---")
    stats = _convert_all(files, target_format, target_ext, output_dir)

    print_processing_summary(
        stats,
        item_label="Images converties",
        original_label="Taille originale",
        final_label="Taille convertie",
        output_path=output_dir,
        width=40,
    )
    print("🚀 Travail terminé !")


if __name__ == "__main__":
    sys.exit(run_cli(main))

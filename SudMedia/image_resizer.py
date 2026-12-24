import os
import sys
from datetime import datetime

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import paths_or_prompt
from SudMedia.utils.filesystem import reserve_free_path
from SudMedia.utils.image import (
    collect_image_inputs,
    configure_pillow,
    image_workers,
    open_image,
    prepare_image_for_format,
    resize_image,
    RESIZE_METHODS,
)
from SudMedia.utils.image_workflow import ask_dimensions, save_image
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
VALID_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".bmp", ".tiff", ".svg")


def process_file(
    file_path,
    target_w,
    target_h,
    method_choice,
    output_dir,
    override_name=None,
    reserved_paths=None,
    progress=None,
):
    try:
        original_size = os.path.getsize(file_path)
        base_name = os.path.splitext(os.path.basename(file_path))[0]

        with open_image(file_path, target_w, target_h) as source_image:
            img = ImageOps.exif_transpose(source_image)

        if progress:
            progress.set_item(file_path, "Redimensionnement")
        img = resize_image(img, target_w, target_h, method_choice)

        if override_name:
            output_filename = override_name
        else:
            # Auto-naming rules: YYYYMMDD_HHMMSS pour les lots
            timestamp = datetime.now().strftime("%Y%m%d_%H%M%S")
            output_filename = f"{base_name}_{img.width}x{img.height}_{timestamp}.png"

        output_path = reserve_free_path(
            os.path.join(output_dir, output_filename),
            reserved_paths,
        )

        if progress:
            progress.set_item(file_path, "Sauvegarde")
        save_image(prepare_image_for_format(img, "PNG"), output_path, "PNG", optimize=True)

        new_size = os.path.getsize(output_path)
        return True, original_size, new_size
    except Exception as e:
        print(f"\n❌ Erreur sur {file_path}: {e}")
        return False, 0, 0


def _ask_method(target_w, target_h):
    """Demande la méthode de redimensionnement si les deux dimensions sont fixées."""
    method_choice = "1"
    if target_w is not None and target_h is not None:
        print("\n--- ⚙️ MÉTHODE DE REDIMENSIONNEMENT ---")
        for k, v in RESIZE_METHODS.items():
            print(f"{k}. {v}")
        method_choice = input("Votre choix (par défaut 1) : ").strip() or "1"
        if method_choice not in RESIZE_METHODS:
            print("⚠️ Choix invalide, utilisation de 'Remplissage'.")
            method_choice = "1"
    return method_choice


def _prepare_output_dir(files, first_arg):
    """Détermine et affiche le dossier de sortie."""
    if len(files) == 1:
        output_dir = os.path.dirname(os.path.abspath(files[0]))
        output_msg = f"L'image sera sauvegardée dans : {output_dir}"
    elif os.path.isdir(first_arg):
        output_dir = first_arg.rstrip("/\\") + "_resized"
        output_msg = f"Dossier de sortie : {output_dir}"
    else:
        output_dir = os.path.join(
            os.path.dirname(os.path.abspath(first_arg)), "resized"
        )
        output_msg = f"Dossier de sortie : {output_dir}"

    print(f"\n📂 {output_msg}")
    return output_dir


def _resize_all(files, target_w, target_h, method_choice, output_dir):
    """Redimensionne toutes les images avec progression et statistiques."""
    override_name = None
    if len(files) == 1:
        base_name = os.path.splitext(os.path.basename(files[0]))[0]
        override_name = f"{base_name}_resized.png"

    def resize(path, _index, *, reserved_paths, progress):
        return process_file(
            path,
            target_w,
            target_h,
            method_choice,
            output_dir,
            override_name=override_name,
            reserved_paths=reserved_paths,
            progress=progress,
        )

    return process_batch(
        files,
        resize,
        label="Redimensionnement",
        success_status="Redimensionné",
        interrupt_message="\n⚠️ Interruption utilisateur.",
        workers=image_workers(files, (target_w or 0) * (target_h or 0)),
    )


def main():
    print_banner("SudResizer")

    paths = paths_or_prompt(sys.argv[1:], "Glissez un fichier ou dossier (ou entrez le chemin)")

    if not paths:
        print("❌ Aucun chemin spécifié.")
        sys.exit(0)

    files = collect_image_inputs(paths, VALID_EXTENSIONS)
    target_w, target_h = ask_dimensions(
        files,
        title="\n--- 📏 DIMENSIONS CIBLES ---",
        invalid_message="❌ Dimensions invalides. Veuillez entrer des nombres entiers.",
    )
    method_choice = _ask_method(target_w, target_h)
    output_dir = _prepare_output_dir(files, paths[0])

    confirm = input(f"🚀 Prêt à traiter {len(files)} images ? (O/n) : ").strip().lower()
    if confirm == "n":
        print("🚫 Opération annulée.")
        sys.exit(0)

    os.makedirs(output_dir, exist_ok=True)
    print("\n--- 🚀 TRAITEMENT ---")
    stats = _resize_all(files, target_w, target_h, method_choice, output_dir)

    print_processing_summary(
        stats,
        title="BILAN FINAL",
        item_label="Images redimensionnées",
        output_path=output_dir,
        width=40,
    )
    print("🚀 Fini !")


if __name__ == "__main__":
    sys.exit(run_cli(main))

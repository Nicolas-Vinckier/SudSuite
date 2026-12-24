import os
import sys

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import paths_or_prompt
from SudMedia.utils.filesystem import reserve_free_path
from SudMedia.utils.image import (
    collect_image_inputs,
    configure_pillow,
    get_original_image_quality,
    IMAGE_OUTPUT_FORMATS,
    image_save_options,
    image_workers,
    is_svg,
    open_image,
    prepare_image_for_quality,
    resize_image,
    RESIZE_METHODS,
)
from SudMedia.utils.image_workflow import ask_dimensions, ask_output_format, save_image
from SudMedia.utils.metrics import (
    analyze_quality,
    print_processing_summary,
    print_quality_analysis,
)

configure_console_output()

try:
    from PIL import Image, ImageOps
    configure_pillow(Image)
except ImportError:
    print("❌ La bibliothèque 'Pillow' n'est pas installée.")
    print("Veuillez l'installer avec la commande suivante :")
    print("> pip install Pillow")
    sys.exit(1)

# --- CONFIGURATION & CONSTANTES ---
VALID_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".bmp", ".tiff", ".svg", ".gif")
SUPPORTED_OUTPUT_FORMATS = {
    key: value
    for key, value in IMAGE_OUTPUT_FORMATS.items()
    if value[0] != "GIF"
}


def _ask_resize_config(files):
    """Demande la configuration du redimensionnement."""
    width, height = ask_dimensions(
        files,
        title="\n--- 📏 CONFIGURATION REDIMENSIONNEMENT ---",
        qualifier=" cible",
        invalid_message="❌ Dimensions invalides. Veuillez saisir un nombre entier.",
    )
    method = "auto"
    if width is not None and height is not None:
        print("Méthodes :")
        for key, label in RESIZE_METHODS.items():
            print(f"  {key}. {label}")
        method = input("Méthode (par défaut 1) : ").strip() or "1"
    return {"w": width, "h": height, "method": method}


def _ask_convert_config():
    print("\n--- 🔄 CONFIGURATION CONVERSION ---")
    image_format, extension = ask_output_format(
        SUPPORTED_OUTPUT_FORMATS,
        "Format cible (numéro) : ",
        indent="  ",
        invalid_message="❌ Format invalide.",
    )
    return {"format": image_format, "ext": extension}


def _ask_compress_config():
    """Demande le mode de compression et la qualité."""
    compress_config = {}
    print("\n--- 🗜️ CONFIGURATION COMPRESSION ---")
    print("1. SANS PERTE (Optimisation)")
    print("2. AVEC PERTE (Réduction qualité)")
    mode = input("Mode (1 ou 2) : ").strip()
    if mode not in {"1", "2"}:
        print("❌ Mode de compression invalide.")
        sys.exit(1)
    compress_config["mode"] = mode
    if mode == "2":
        quality_analysis = analyze_quality(
            input("Qualité (1-100, ex: 75) : ").strip() or 75
        )
        compress_config["quality"] = quality_analysis.quality
        print_quality_analysis(quality_analysis)
    return compress_config


def _ask_output_dir(files, paths):
    """Détermine (et crée si besoin) le dossier de sortie."""
    if len(files) == 1:
        return os.path.dirname(os.path.abspath(files[0]))
    default_out = "output_processed"
    if os.path.isdir(paths[0]):
        default_out = paths[0].rstrip("/\\") + "_MASTER"

    output_dir = (
        input(f"\n📂 Dossier de sortie (par défaut: {default_out}) : ").strip()
        or default_out
    )
    if not os.path.exists(output_dir):
        os.makedirs(output_dir)
    return output_dir


def _process_image(f_path, workflow, output_dir, reserved_paths, progress):
    """Applique le workflow à une image et retourne le chemin de sortie."""
    do_resize = workflow["do_resize"]
    do_convert = workflow["do_convert"]
    do_compress = workflow["do_compress"]
    resize_config = workflow["resize"]
    convert_config = workflow["convert"]
    compress_config = workflow["compress"]

    def show_step(status, step):
        if workflow["is_single_file"]:
            progress.update_item(0, item=f_path, step=step, status=status)
        else:
            # En parallèle, seul le nombre d'images terminées fait avancer la barre
            progress.set_item(f_path, status)

    show_step("Ouverture", 0)
    with open_image(
        f_path, resize_config.get("w"), resize_config.get("h")
    ) as source_image:
        source_format = source_image.format or "PNG"
        original_quality = get_original_image_quality(source_image)
        img = ImageOps.exif_transpose(source_image)

    if do_resize:
        show_step("Redimensionnement", 30)
        img = resize_image(
            img,
            resize_config["w"],
            resize_config["h"],
            resize_config["method"],
        )

    show_step("Optimisation", 70)

    save_fmt = source_format
    ext = os.path.splitext(f_path)[1]
    if is_svg(f_path):
        ext = ".png"  # Un SVG rastérisé ne peut pas rester en .svg

    if do_convert:
        save_fmt = convert_config["format"]
        ext = convert_config["ext"]

    compression_mode = "standard"
    quality = 95
    if do_compress:
        compression_mode = "lossless" if compress_config["mode"] == "1" else "lossy"
        quality = compress_config.get("quality", 75)

    img = prepare_image_for_quality(
        img,
        save_fmt,
        compression_mode=compression_mode,
        quality=quality,
    )
    save_params = image_save_options(
        save_fmt,
        compression_mode=compression_mode,
        quality=quality,
        original_quality=original_quality,
    )

    base_name = os.path.splitext(os.path.basename(f_path))[0]
    suffix = ""
    if workflow["is_single_file"]:
        if do_resize:
            suffix += f"_{img.width}x{img.height}"
        if do_compress:
            suffix += "_min"
        if not suffix and not do_convert:
            suffix = "_new"

    out_path = os.path.join(output_dir, f"{base_name}{suffix}{ext}")
    # Évite d'écraser le fichier source
    if os.path.normcase(os.path.realpath(out_path)) == os.path.normcase(os.path.realpath(f_path)):
        out_path = os.path.join(output_dir, f"{base_name}_final{ext}")

    out_path = reserve_free_path(out_path, reserved_paths)
    save_image(img, out_path, save_fmt, **save_params)
    return out_path


def _process_all(files, workflow, output_dir):
    """Traite toutes les images avec barre de progression et statistiques."""
    resize = workflow["resize"]
    target_pixels = (resize.get("w") or 0) * (resize.get("h") or 0)

    def process(path, _index, *, reserved_paths, progress):
        original_size = os.path.getsize(path)
        output_path = _process_image(path, workflow, output_dir, reserved_paths, progress)
        return True, original_size, os.path.getsize(output_path)

    def report_error(path, error):
        print(f"\n❌ Erreur sur {os.path.basename(path)}: {error}")

    return process_batch(
        files,
        process,
        label="Image Master",
        success_status="Terminé",
        interrupt_message="\n\n⚠️ Interruption utilisateur.",
        report_error=report_error,
        workers=image_workers(files, target_pixels),
    )


def main():
    print_banner("SudMaster")

    paths = paths_or_prompt(sys.argv[1:], "Glissez un fichier ou dossier (ou entrez le chemin)")

    if not paths:
        print("❌ Aucun chemin spécifié.")
        sys.exit(0)

    files = collect_image_inputs(paths, VALID_EXTENSIONS)

    print("\n--- 🛠️ CONFIGURATION DU WORKFLOW ---")
    print("Quelles opérations voulez-vous effectuer ?")
    do_resize = input("📏 Redimensionner ? (o/N) : ").strip().lower() == "o"
    do_convert = input("🔄 Convertir le format ? (o/N) : ").strip().lower() == "o"
    do_compress = input("🗜️ Compresser ? (o/N) : ").strip().lower() == "o"

    if not any([do_resize, do_convert, do_compress]):
        print("⚠️ Aucune opération sélectionnée. Fin du programme.")
        sys.exit(0)

    workflow = {
        "do_resize": do_resize,
        "do_convert": do_convert,
        "do_compress": do_compress,
        "resize": _ask_resize_config(files) if do_resize else {},
        "convert": _ask_convert_config() if do_convert else {},
        "compress": _ask_compress_config() if do_compress else {},
        "is_single_file": len(files) == 1,
    }

    output_dir = _ask_output_dir(files, paths)

    print("\n--- 🚀 TRAITEMENT EN COURS ---")
    stats = _process_all(files, workflow, output_dir)

    print_processing_summary(
        stats,
        title="BILAN FINAL",
        item_label="Images traitées",
        output_path=output_dir,
        width=45,
    )
    print("🚀 SudSuite - Travail terminé !")


if __name__ == "__main__":
    sys.exit(run_cli(main))

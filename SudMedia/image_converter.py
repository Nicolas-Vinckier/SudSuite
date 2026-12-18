import os
import sys

from SudCore.console import ask_path
from SudCore.console import configure_console_output
from SudMedia.utils.filesystem import collect_target_files, reserve_output_path
from SudMedia.utils.image import (
    configure_pillow,
    IMAGE_OUTPUT_FORMATS,
    image_save_options,
    missing_svg_renderer,
    open_image,
    prepare_image_for_format,
)
from SudMedia.utils.metrics import print_processing_summary, ProcessingStats
from SudMedia.utils.progress import Progress

configure_console_output()

try:
    from PIL import Image
    configure_pillow(Image)
except ImportError:
    print("❌ La bibliothèque 'Pillow' n'est pas installée.")
    print("Veuillez l'installer avec la commande suivante :")
    print("   pip install Pillow")
    sys.exit(1)

# --- CONFIGURATION & CONSTANTES ---
VALID_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".bmp", ".tiff", ".svg", ".gif")
SUPPORTED_OUTPUT_FORMATS = IMAGE_OUTPUT_FORMATS.copy()


def print_banner():
    """Affiche le bandeau ASCII Art."""
    banner = r"""
 ____            _  ____                          _   _                    
/ ___| _   _  __| |/ ___|___  _ ____   _____ _ __| |_(_)___ ___  ___  _ __ 
\___ \| | | |/ _` | |   / _ \| '_ \ \ / / _ \ '__| __| / __/ __|/ _ \| '__|
 ___) | |_| | (_| | |__| (_) | | | \ V /  __/ |  | |_| \__ \__ \ (_) | |   
|____/ \__,_|\__,_|\____\___/|_| |_|\_/ \___|_|   \__|_|___/___/\___/|_|   
    """
    print(banner)


def convert_image(
    input_path,
    target_format,
    target_ext,
    output_dir,
    silent=False,
    global_info=(0, 0),
    reserved_paths=None,
    progress=None,
):
    """Convertit une image unique ou l'ignore si elle existe déjà."""
    idx, total = global_info
    try:
        original_size = os.path.getsize(input_path)

        # Nom de fichier prévisible sans horodatage pour permettre l'idempotence
        base_name = os.path.splitext(os.path.basename(input_path))[0]
        output_filename = f"{base_name}{target_ext}"
        output_path = reserve_output_path(
            os.path.join(output_dir, output_filename),
            reserved_paths,
        )

        # Vérification si déjà fait
        if os.path.exists(output_path):
            if progress:
                progress.set_item(input_path, "Déjà converti")
            return "skipped", 0, 0

        if progress:
            progress.set_item(input_path, "Ouverture")
        with open_image(input_path) as source_image:
            img = source_image.copy()

        if progress:
            progress.set_item(input_path, "Conversion")
        img = prepare_image_for_format(img, target_format)

        # Sauvegarde
        save_params = image_save_options(target_format, quality=100)

        if progress:
            progress.set_item(input_path, "Sauvegarde")
        img.save(output_path, format=target_format, **save_params)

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
    for k, v in SUPPORTED_OUTPUT_FORMATS.items():
        print(f"{k}. {v[0]}")

    choix = input("\nChoisissez le format cible (numéro) : ").strip()
    if choix not in SUPPORTED_OUTPUT_FORMATS:
        print("❌ Choix invalide.")
        sys.exit(1)
    return SUPPORTED_OUTPUT_FORMATS[choix]


def _convert_all(files, target_format, target_ext, output_dir):
    """Convertit toutes les images avec progression et statistiques."""
    total_files = len(files)
    stats = ProcessingStats(total_files)
    reserved_paths = set()
    progress = Progress(total_files, label="Conversion").start()

    try:
        for i, f in enumerate(files, 1):
            res = convert_image(
                f,
                target_format,
                target_ext,
                output_dir,
                silent=True,
                global_info=(i, total_files),
                reserved_paths=reserved_paths,
                progress=progress,
            )
            if res == "skipped":
                stats.add_skipped()
                progress.complete_file(item=f, status="Ignoré")
            elif res[0] is True:
                stats.add_success(res[1], res[2])
                progress.complete_file(item=f, status="Converti")
            else:
                stats.add_error()
                progress.complete_file(item=f, status="Erreur")
        progress.finish()
    except KeyboardInterrupt:
        progress.abort()
        print("\n\n⚠️  Interruption par l'utilisateur. Arrêt du traitement...")
    return stats


def main():
    print_banner()

    paths = sys.argv[1:]
    if not paths:
        answer = ask_path("Glissez une image ou un dossier (ou entrez le chemin)")
        if answer is None:
            return
        paths = [answer]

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
    main()

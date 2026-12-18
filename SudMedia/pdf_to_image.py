import os
import sys

from SudCore.console import configure_console_output, print_banner, run_cli
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import paths_or_prompt
from SudMedia.utils.filesystem import collect_target_files, reserve_output_path
from SudMedia.utils.image import configure_pillow, IMAGE_OUTPUT_FORMATS, image_save_options
from SudMedia.utils.image_workflow import ask_output_format, save_image
from SudMedia.utils.metrics import print_processing_summary

configure_console_output()

try:
    import pymupdf as fitz
except ImportError:
    print("❌ La bibliothèque 'PyMuPDF' n'est pas installée.")
    print("Veuillez l'installer avec la commande suivante :")
    print("   pip install PyMuPDF")
    sys.exit(1)

try:
    from PIL import Image, ImageChops
    configure_pillow(Image)
except ImportError:
    print("❌ La bibliothèque 'Pillow' n'est pas installée.")
    print("Veuillez l'installer avec la commande suivante :")
    print("   pip install Pillow")
    sys.exit(1)

# --- CONFIGURATION & CONSTANTES ---
VALID_EXTENSIONS = (".pdf",)
SUPPORTED_OUTPUT_FORMATS = {
    key: IMAGE_OUTPUT_FORMATS[key]
    for key in ("1", "2")
}


def crop_white_borders(img, padding=10):
    """
    Recadre l'image pour retirer les bordures blanches autour du contenu.
    """
    # Créer une image blanche de la même taille
    bg = Image.new(img.mode, img.size, (255, 255, 255))
    # Trouver la différence
    diff = ImageChops.difference(img, bg)
    # Augmenter le contraste de la différence pour ignorer les petits artéfacts
    diff = ImageChops.add(diff, diff, 2.0, -100)
    bbox = diff.getbbox()
    if bbox:
        left, upper, right, lower = bbox
        # Ajouter du padding pour ne pas couper au pixel près
        left = max(0, left - padding)
        upper = max(0, upper - padding)
        right = min(img.width, right + padding)
        lower = min(img.height, lower + padding)
        return img.crop((left, upper, right, lower))
    return img


def convert_pdf(
    input_path,
    target_format,
    target_ext,
    output_dir,
    dpi=150,
    auto_crop=False,
    silent=False,
    reserved_paths=None,
    progress=None,
    *,
    index=-1,
):
    """Convertit un PDF en une ou plusieurs images."""
    try:
        original_size = os.path.getsize(input_path)
        base_name = os.path.splitext(os.path.basename(input_path))[0]

        total_new_size = 0
        # PyMuPDF utilise 72 DPI par défaut.
        zoom = dpi / 72.0
        matrix = fitz.Matrix(zoom, zoom)
        save_params = image_save_options(target_format, quality=95)

        with fitz.open(input_path) as document:
            num_pages = len(document)
            for i in range(num_pages):
                page = document.load_page(i)

                if progress:
                    progress.update_item(
                        index,
                        item=input_path,
                        step=i,
                        total_steps=max(1, num_pages),
                        status=f"Page {i + 1}/{num_pages}",
                    )

                # Rendu de la page
                pix = page.get_pixmap(matrix=matrix, alpha=False)

                # Conversion vers Pillow Image
                img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)

                # Redimensionnement sur le contenu si demandé
                if auto_crop:
                    img = crop_white_borders(img)

                # Gestion du nom de fichier : s'il y a plusieurs pages, on ajoute le numéro
                page_filename = (
                    f"{base_name}_page_{i+1}{target_ext}"
                    if num_pages > 1
                    else f"{base_name}{target_ext}"
                )
                output_path = reserve_output_path(
                    os.path.join(output_dir, page_filename),
                    reserved_paths,
                )

                save_image(img, output_path, target_format, **save_params)
                total_new_size += os.path.getsize(output_path)

        return True, original_size, total_new_size
    except Exception as e:
        if not silent:
            print(f"\n❌ Erreur lors de la conversion de {input_path}: {e}")
        return False, 0, 0


def _ask_conversion_settings():
    """Demande DPI, recadrage et format cible."""
    print("\n--- 🎯 PARAMÈTRES DE CONVERSION ---")

    dpi_input = input(
        "Qualité (DPI) souhaitée (ex: 150 = Standard, 300 = Haute Qualité) [150 par défaut] : "
    ).strip()
    try:
        requested_dpi = int(dpi_input)
    except ValueError:
        requested_dpi = 0
    dpi = requested_dpi if requested_dpi > 0 else 150

    crop_input = (
        input(
            "Voulez-vous recadrer automatiquement le blanc autour du contenu ? (o/N) : "
        )
        .strip()
        .lower()
    )
    auto_crop = crop_input == "o"

    target_format, target_ext = ask_output_format(
        SUPPORTED_OUTPUT_FORMATS,
        "Choisissez le format d'image cible (numéro) [1 par défaut] : ",
        default="1",
    )
    return dpi, auto_crop, target_format, target_ext


def _ask_output_dir(paths, files):
    """Demande le dossier de sortie (avec valeur par défaut calculée)."""
    first_path = paths[0]
    if os.path.isfile(first_path):
        file_basename_no_ext = os.path.splitext(os.path.basename(first_path))[0]
        default_output_dir = os.path.join(
            os.path.dirname(os.path.abspath(first_path)),
            f"{file_basename_no_ext}_images",
        )
    elif os.path.isdir(first_path):
        default_output_dir = first_path.rstrip("/\\") + "_images"
    else:
        default_output_dir = os.path.join(
            os.path.dirname(os.path.abspath(files[0])), "pdf_images"
        )

    out_dir_input = (
        input(f"📂 Dossier de sortie [{default_output_dir}] : ")
        .strip()
        .strip('"\' ')
    )
    return out_dir_input if out_dir_input else default_output_dir


def _convert_all(files, target_format, target_ext, output_dir, dpi, auto_crop):
    """Convertit tous les PDF avec progression et statistiques."""
    def convert(path, index, *, reserved_paths, progress):
        return convert_pdf(
            path,
            target_format,
            target_ext,
            output_dir,
            dpi=dpi,
            auto_crop=auto_crop,
            silent=True,
            reserved_paths=reserved_paths,
            progress=progress,
            index=index,
        )

    return process_batch(
        files,
        convert,
        label="PDF vers image",
        success_status="Converti",
        interrupt_message="\n\n⚠️  Interruption par l'utilisateur. Arrêt du traitement...",
    )


def main():
    print_banner("SudPDF2Img")

    paths = [p.strip('"\' ') for p in sys.argv[1:] if p.strip('"\' ')]
    paths = paths_or_prompt(paths, "Entrez le chemin du PDF ou du dossier")
    if not paths:
        return

    print("🔍 Analyse des fichiers...")
    files = collect_target_files(paths, VALID_EXTENSIONS, item_label="un PDF")

    if not files:
        print("❌ Aucun fichier PDF trouvé.")
        sys.exit(1)

    if len(files) == 1:
        print(f"🚀 1 fichier PDF détecté : {os.path.basename(files[0])}")
    else:
        print(f"🚀 {len(files)} PDF détecté(s).")

    dpi, auto_crop, target_format, target_ext = _ask_conversion_settings()
    output_dir = _ask_output_dir(paths, files)

    print(f"\n📂 Dossier de sortie retenu : {output_dir}")
    confirm = (
        input(
            f"⚠️  Les PDF ({len(files)} fichier(s)) seront convertis en {target_format} à {dpi} DPI. Continuer ? (O/n) : "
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
    stats = _convert_all(files, target_format, target_ext, output_dir, dpi, auto_crop)

    print_processing_summary(
        stats,
        item_label="PDF convertis",
        original_label="Taille des PDF",
        final_label="Taille des images",
        output_path=output_dir,
        width=40,
    )
    print("🚀 Travail terminé !")


if __name__ == "__main__":
    sys.exit(run_cli(main))

import os
import io
import sys

from SudCore.console import configure_console_output, print_banner, run_cli
from SudCore.files import atomic_write_bytes
from SudCore.format import format_size
from SudMedia.utils.batch import process_batch
from SudMedia.utils.cli import paths_or_prompt
from SudMedia.utils.filesystem import collect_target_files, reserve_output_path
from SudMedia.utils.image import (
    configure_pillow,
    get_original_image_quality,
    image_save_options,
    image_workers,
    prepare_image_for_format,
    prepare_image_for_quality,
)
from SudMedia.utils.metrics import (
    analyze_quality,
    analyze_size_change,
    print_processing_summary,
    print_quality_analysis,
)
from SudMedia.utils.progress import Progress

configure_console_output()

try:
    from PIL import Image, ImageOps
    configure_pillow(Image)
except ImportError:
    print("[Erreur] La bibliotheque 'Pillow' n'est pas installee.")
    print("Veuillez l'installer avec la commande suivante :")
    print("   pip install Pillow")
    sys.exit(1)


def save_to_buffer_with_progress(image, buffer, save_format, save_params, input_path, status):
    """Encode une image en mémoire avec la progression SudMedia commune."""
    progress = Progress(1, label="Compression image").start()
    progress.set_item(input_path, status)
    try:
        image.save(buffer, format=save_format, **save_params)
        progress.complete_file(item=input_path, status="Analysé")
        progress.finish()
    except BaseException:
        progress.abort()
        raise


COMPRESSOR_EXTENSIONS = (".png", ".jpeg", ".jpg", ".webp", ".mpo", ".gif")


def _load_image(input_path):
    """Ouvre l'image et retourne (copie, format source, qualité d'origine) ou None."""
    try:
        with Image.open(input_path) as source_image:
            fmt = source_image.format.lower() if source_image.format else "inconnu"
            original_quality = get_original_image_quality(source_image)
            img = ImageOps.exif_transpose(source_image)
    except Exception as e:
        print(f"[Erreur] lors de l'ouverture de l'image : {e}")
        return None
    return img, fmt, original_quality


def _ask_compression_mode():
    """Demande interactivement le mode de compression."""
    print("\n" + "=" * 55)
    print("🎨 SÉLECTION DU MODE DE COMPRESSION")
    print("=" * 55)
    print(
        "1. SANS PERTE (Lossless) : Optimisation sans degradation (Meilleur pour garder la qualite 100%)"
    )
    print(
        "2. AVEC PERTE (Lossy)    : Reduction de la qualite pour un fichier beaucoup plus leger"
    )
    return input("\nVotre choix (1 ou 2) : ").strip()


def _compress_lossless(img, buffer, save_format, original_quality, input_path, settings):
    """Compression sans perte ; retourne la taille obtenue."""
    if not settings:
        print("\n[Traitement] Compression SANS PERTE en cours...")

    save_params = image_save_options(
        save_format,
        compression_mode="lossless",
        original_quality=original_quality,
    )
    save_to_buffer_with_progress(
        img, buffer, save_format, save_params, input_path, "Sans perte"
    )

    new_size = buffer.tell()
    if not settings:
        print("✓ Optimisation terminée.")
    return new_size


def _ask_lossy_settings():
    """Demande la qualité et l'option WebP ; retourne (analyse qualité, use_webp)."""
    print("\n--- Compression AVEC PERTE ---")
    quality_analysis = analyze_quality(
        input("Niveau de qualite souhaite (1-100, ex: 70) : ").strip(),
        default=70,
    )

    # Proposition de conversion WebP : excellent compromis poids/qualité
    format_choisi = (
        input(
            "Voulez-vous convertir en WebP pour un gain maximum ? (o/n, defaut: o) : "
        )
        .strip()
        .lower()
    )
    return quality_analysis, format_choisi != "n"


def _print_lossy_benefits(original_size, new_size, quality_analysis):
    """Affiche l'analyse des risques et bénéfices de la compression avec perte."""
    size_analysis = analyze_size_change(original_size, new_size)

    print("\n" + "= " * 15)
    print("ANALYSE DES RISQUES ET BENEFICES")
    print("= " * 15)

    print(
        "BENEFICE : Reduction du poids de "
        f"{size_analysis.reduction_percent:.2f}%"
    )
    print(f"   (De {format_size(original_size)} à {format_size(new_size)})")

    if size_analysis.variation > 0:
        print(
            "\n[Attention] La compression a AUGMENTE la taille de l'image (l'image d'origine est deja trop compressee)."
        )

    print()
    print_quality_analysis(quality_analysis)


def _compress_lossy(img, buffer, save_format, input_path, original_size, settings):
    """Compression avec perte.

    Retourne (taille, qualité, format de sauvegarde) ou None si annulée/ignorée.
    """
    if not settings:
        quality_analysis, use_webp = _ask_lossy_settings()
    else:
        quality_analysis = analyze_quality(settings.get("quality"), default=70)
        use_webp = settings.get("use_webp", True)
    quality = quality_analysis.quality

    if use_webp:
        save_format = "WEBP"

    img = prepare_image_for_quality(
        img,
        save_format,
        compression_mode="lossy",
        quality=quality,
    )

    if not settings:
        print("\n[Analyse] Calcul des risques et BENEFICES en cours...")

    save_params = image_save_options(
        save_format,
        compression_mode="lossy",
        quality=quality,
    )
    save_to_buffer_with_progress(
        img, buffer, save_format, save_params, input_path, "Avec perte"
    )

    new_size = buffer.tell()

    if not settings:
        _print_lossy_benefits(original_size, new_size, quality_analysis)
        confirmer = (
            input("\nProceder a la sauvegarde avec cette qualite ? (o/n) : ")
            .strip()
            .lower()
        )
        if confirmer != "o":
            print("Operation annulee par l'utilisateur.")
            return None
    elif new_size > original_size and settings.get("skip_if_larger", True):
        # En mode batch auto, on ignore l'image si la taille a augmenté
        print("ℹ️ Taille augmentée, passage à l'image suivante (réglages auto).")
        return None

    return new_size, quality, save_format


def _source_save_format(source_format):
    """Format de sauvegarde sans conversion demandée."""
    if source_format in ["jpg", "jpeg", "mpo"]:
        return "JPEG"
    return "WEBP" if source_format == "webp" else "PNG"


def _compressed_path(input_path, save_format):
    """Chemin à côté de l'original, avec le suffixe _min pour ne pas l'écraser."""
    filename, _ext = os.path.splitext(input_path)
    output_ext = ".jpg" if save_format == "JPEG" else f".{save_format.lower()}"
    return f"{filename}_min{output_ext}"


def _write_compressed(input_path, buffer, save_format, output_path=None):
    """Écrit le tampon à côté de l'original."""
    output_path = output_path or _compressed_path(input_path, save_format)
    atomic_write_bytes(output_path, lambda stream: stream.write(buffer.getbuffer()))
    return output_path


def compress_image(input_path, settings=None):
    quality = None
    if not os.path.exists(input_path):
        print(f"[Erreur] Le fichier {input_path} n'existe pas.")
        return None

    original_size = os.path.getsize(input_path)
    print(f"\n[Info] Fichier en cours : {os.path.basename(input_path)}")
    print(f"[Poids] Taille originale  : {format_size(original_size)}")

    loaded = _load_image(input_path)
    if loaded is None:
        return None
    img, fmt, original_quality = loaded

    if fmt not in ["png", "jpeg", "jpg", "webp", "mpo", "gif"]:
        print(
            f"[Attention] Format {fmt} non standard. L'image sera convertie automatiquement."
        )

    save_format = _source_save_format(fmt)

    img = prepare_image_for_format(img, save_format)

    choix = _ask_compression_mode() if not settings else settings.get("choix")

    buffer = io.BytesIO()

    if choix == "1":
        new_size = _compress_lossless(
            img, buffer, save_format, original_quality, input_path, settings
        )
    elif choix == "2":
        result = _compress_lossy(
            img, buffer, save_format, input_path, original_size, settings
        )
        if result is None:
            return None
        new_size, quality, save_format = result
    else:
        print("[Erreur] Choix invalide.")
        return None

    print("\n" + "-" * 55)

    # Si la taille est plus grande après compression sans perte -> aucun intérêt de la sauvegarder
    if new_size >= original_size and choix == "1":
        if not settings:
            print(
                "ℹ️ L'optimisation sans perte n'a pas permis de réduire la taille du fichier."
            )
            print(
                "   L'image originale étant déjà optimale, aucune modification n'a été appliquée."
            )
        return None

    output_path = _write_compressed(input_path, buffer, save_format)

    size_analysis = analyze_size_change(original_size, new_size)
    print(f"✓ Succès ! Fichier sauvegardé : {os.path.basename(output_path)}")
    if not settings:
        print(f"Gain d'espace total : {size_analysis.reduction_percent:.2f}%")
        print(f"Nouvelle taille : {format_size(new_size)}")

    return {
        "choix": choix,
        "quality": quality if choix == "2" else None,
        "use_webp": (save_format == "WEBP") if choix == "2" else None,
    }


def _batch_output_path(path, settings):
    """Prévoit la sortie d'une image du lot d'après ses réglages et son en-tête."""
    if settings["use_webp"]:
        return _compressed_path(path, "WEBP")
    try:
        with Image.open(path) as image:
            source_format = (image.format or "").lower()
    except (OSError, ValueError, SyntaxError):
        source_format = ""  # L'erreur sera signalée pendant le traitement
    return _compressed_path(path, _source_save_format(source_format))


def _compress_quietly(path, settings, output_path, progress):
    """Compresse une image d'un lot sans question ni message."""
    original_size = os.path.getsize(path)
    progress.set_item(path, "Compression")
    with Image.open(path) as source_image:
        source_format = (source_image.format or "").lower()
        original_quality = get_original_image_quality(source_image)
        img = ImageOps.exif_transpose(source_image)

    lossy = settings["choix"] == "2"
    mode = "lossy" if lossy else "lossless"
    save_format = _source_save_format(source_format)
    img = prepare_image_for_format(img, save_format)
    if lossy and settings["use_webp"]:
        save_format = "WEBP"
    quality = settings["quality"]
    img = prepare_image_for_quality(
        img, save_format, compression_mode=mode, quality=quality
    )
    buffer = io.BytesIO()
    img.save(
        buffer,
        format=save_format,
        **image_save_options(
            save_format,
            compression_mode=mode,
            quality=quality,
            original_quality=original_quality,
        ),
    )

    new_size = buffer.tell()
    if new_size > original_size or (new_size == original_size and not lossy):
        return "skipped", 0, 0
    _write_compressed(path, buffer, save_format, output_path)
    return True, original_size, new_size


def _compress_all(first_file, files, settings):
    """Applique les réglages de la première image au reste du lot, en parallèle."""
    # Deux sources de même nom (a.png, a.jpg) ne doivent pas viser la même sortie.
    names = set()
    output_paths = [
        reserve_output_path(_batch_output_path(path, settings), names)
        for path in [first_file, *files]
    ][1:]

    def compress(path, index, *, reserved_paths, progress):
        return _compress_quietly(path, settings, output_paths[index], progress)

    def report_error(path, error):
        print(f"\n[Erreur] {os.path.basename(path)} : {error}")

    stats = process_batch(
        files,
        compress,
        label="Compression",
        success_status="Compressé",
        interrupt_message="\n⚠️ Interruption utilisateur.",
        report_error=report_error,
        workers=image_workers(files),
    )
    print_processing_summary(stats, item_label="Autres images compressées")


def main():
    print_banner("SudCompressor")
    paths = paths_or_prompt(sys.argv[1:], "Glissez une image ou un dossier (ou entrez le chemin)")
    if not paths:
        return

    target_files = collect_target_files(
        paths,
        COMPRESSOR_EXTENSIONS,
        item_label="une image supportée",
    )

    if not target_files:
        print("[Erreur] Aucun fichier à traiter.")
        sys.exit(1)

    # Si on a plusieurs images, on propose d'appliquer les mêmes réglages
    batch_settings = None
    if len(target_files) > 1:
        rep = (
            input(
                f"\n📦 {len(target_files)} images détectées. "
                "Voulez-vous appliquer les mêmes réglages à toutes ? (o/n) : "
            )
            .strip()
            .lower()
        )
        if rep == "o":
            # On exécute la première image pour récupérer les réglages
            print("\n--- Configuration des réglages groupés ---")
            res = compress_image(target_files[0])
            if res:
                batch_settings = res
                _compress_all(target_files[0], target_files[1:], batch_settings)
            else:
                print("Abandon du traitement groupé ou erreur sur la première image.")
            sys.exit(0)

    # Traitement individuel (par défaut ou si 'n' a été répondu)
    for path in target_files:
        compress_image(path)


if __name__ == "__main__":
    sys.exit(run_cli(main))

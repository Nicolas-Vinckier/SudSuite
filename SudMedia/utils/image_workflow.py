"""Options et écriture partagées par les outils d'images."""

from SudCore.files import atomic_write_bytes

from .image import print_original_dimensions


def ask_dimensions(files, *, title, qualifier="", invalid_message):
    print(title)
    if files:
        print_original_dimensions(files)
    print("💡 Laissez une dimension vide (Entrée) pour un calcul automatique du ratio.")
    width = input(f"Largeur{qualifier} (laisser vide si auto) : ").strip()
    height = input(f"Hauteur{qualifier} (laisser vide si auto) : ").strip()
    try:
        width = int(width) if width else None
        height = int(height) if height else None
    except ValueError:
        print(invalid_message)
        raise SystemExit(1) from None
    if width is None and height is None:
        print("❌ Au moins une dimension (largeur ou hauteur) doit être spécifiée.")
        raise SystemExit(1)
    if any(dimension is not None and dimension <= 0 for dimension in (width, height)):
        print("❌ Les dimensions doivent être supérieures à 0.")
        raise SystemExit(1)
    return width, height


def ask_output_format(formats, prompt, *, indent="", default="", invalid_message="❌ Choix invalide."):
    for key, (name, _extension) in formats.items():
        print(f"{indent}{key}. {name}")
    choice = input(prompt).strip() or default
    if choice not in formats:
        print(invalid_message)
        raise SystemExit(1)
    return formats[choice]


def save_image(image, path, image_format, **options):
    """Encode l'image dans un flux avant de publier le fichier."""
    atomic_write_bytes(path, lambda stream: image.save(stream, format=image_format, **options))

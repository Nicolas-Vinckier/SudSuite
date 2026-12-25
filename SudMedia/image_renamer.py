import os
import sys
import shutil

from SudCore.console import configure_console_output, run_cli
from SudCore.files import atomic_write_bytes, clean_input_path
from SudMedia.utils.image import MEDIA_EXTENSIONS, media_date
from SudMedia.utils.progress import Progress

configure_console_output()

# --- ASCII Header ---
HEADER = r"""
  ____            _ ____                                            
 / ___| _   _  __| |  _ \ ___ _ __   __ _ _ __ ___   ___ _ __ 
 \___ \| | | |/ _` | |_) / _ \ '_ \ / _` | '_ ` _ \ / _ \ '__|
  ___) | |_| | (_| |  _ <  __/ | | | (_| | | | | | |  __/ |   
 |____/ \__,_|\__,_|_| \_\___|_| |_|\__,_|_| |_| |_|\___|_|   

"""

def format_date(dt, pattern):
    """
    Formate une date selon un motif personnalisé.
    Tokens supportés : YYYY, MM, DD, HH, mm, SS
    """
    # Remplacements
    result = pattern.replace("YYYY", dt.strftime("%Y"))
    result = result.replace("MM", dt.strftime("%m"))
    result = result.replace("DD", dt.strftime("%d"))
    result = result.replace("HH", dt.strftime("%H"))
    result = result.replace("mm", dt.strftime("%M"))
    result = result.replace("SS", dt.strftime("%S"))

    return result


def get_unique_filename(directory, base_name, extension):
    """
    Gère les collisions en utilisant le token '#' du motif ou en ajoutant un index.
    """
    full_path = os.path.join(directory, f"{base_name}{extension}")

    # Si le fichier n'existe pas, on le retourne tel quel (sans s'occuper du # si non présent)
    if not os.path.exists(full_path):
        # Si le pattern contenait un # mais qu'on n'a pas de collision, on le remplace par '1' ou on l'enlève?
        # Le plus propre est de remplacer le '#' par '1' par défaut si présent.
        clean_name = base_name.replace("#", "1")
        final_path = os.path.join(directory, f"{clean_name}{extension}")
        if not os.path.exists(final_path):
            return clean_name

    # S'il y a collision ou si on doit itérer
    counter = 1
    while True:
        if "#" in base_name:
            new_name = base_name.replace("#", str(counter))
        else:
            new_name = f"{base_name}_{counter}"

        new_path = os.path.join(directory, f"{new_name}{extension}")
        if not os.path.exists(new_path):
            return new_name
        counter += 1


def _ask_source_folder():
    """Demande un dossier valide à l'utilisateur."""
    while True:
        folder_path = clean_input_path(
            input("\n📂 Chemin du dossier à traiter (ou glissez-déposez) : ")
        )
        if os.path.isdir(folder_path):
            return folder_path
        print("❌ Dossier invalide. Veuillez réessayer.")


def _ask_rename_format():
    """Demande le motif de renommage."""
    print("\n--- Format de renommage ---")
    print(
        "Tokens : YYYY (Année), MM (Mois), DD (Jour), HH (Heure), mm (Minute), SS (Seconde)"
    )
    print(
        "Utilisez '#' pour l'index d'itération (obligatoire si plusieurs images par seconde)."
    )
    print("Exemple : YYYYMMDD_HHmmSS_#")

    default_format = "YYYYMMDD_HHmmSS_#"
    while True:
        rename_format = input(f"Format souhaité (défaut: {default_format}) : ").strip()
        if not any(character in rename_format for character in '/\\:'):
            return rename_format or default_format
        print("❌ Le motif doit former un nom de fichier sans chemin.")


def _print_preview(files, dates, rename_format, preview_limit=5):
    """Affiche la prévisualisation des premiers renommages."""
    print("\n🧐 Prévisualisation (5 premiers fichiers) :")
    for filename in files[:preview_limit]:
        _name_only, extension = os.path.splitext(filename)
        base_renamed = format_date(dates[filename], rename_format)

        # Note: La prévisualisation ne simule pas parfaitement les collisions inter-fichiers
        # car elle est individuelle, mais ça donne une idée.
        print(f"  {filename}  ->  {base_renamed}{extension}")


def _copy_renamed(files, dates, folder_path, dest_folder, rename_format):
    """Copie les fichiers renommés et retourne (copiés, erreurs)."""
    renamed_count = 0
    error_count = 0
    progress = Progress(len(files), label="Renommage").start()

    try:
        for filename in files:
            old_path = os.path.join(folder_path, filename)
            _name_only, extension = os.path.splitext(filename)
            base_new_name = format_date(dates[filename], rename_format)
            final_name = get_unique_filename(dest_folder, base_new_name, extension)
            new_path = os.path.join(dest_folder, f"{final_name}{extension}")

            try:
                with open(old_path, "rb") as source:
                    atomic_write_bytes(new_path, lambda target: shutil.copyfileobj(source, target))
                shutil.copystat(old_path, new_path)
                renamed_count += 1
                status = "Copié"
            except OSError:
                error_count += 1
                status = "Erreur"
            progress.complete_file(item=filename, status=status)
        progress.finish()
    except BaseException:
        progress.abort()
        raise
    return renamed_count, error_count


def run_rename():
    print(HEADER)

    folder_path = _ask_source_folder()

    with os.scandir(folder_path) as entries:
        files = [
            entry.name for entry in entries
            if entry.name.lower().endswith(MEDIA_EXTENSIONS) and entry.is_file()
        ]

    if not files:
        print("⚠️ Aucun fichier média trouvé dans ce dossier.")
        return

    print(f"✅ {len(files)} fichiers trouvés.")
    moments = {name: media_date(os.path.join(folder_path, name)) for name in files}
    dates = {name: date for name, (date, _origin) in moments.items()}
    origins = [origin for _date, origin in moments.values()]
    named, modified = origins.count("nom"), origins.count("modification")
    if named or modified:
        print(
            f"ℹ️ Sans date de prise de vue : {named + modified} "
            f"(date lue dans leur nom : {named}, date de modification : {modified})"
        )
    # Du plus ancien au plus récent, pour que la numérotation suive les dates
    files.sort(key=lambda name: (dates[name], name))

    rename_format = _ask_rename_format()
    _print_preview(files, dates, rename_format)

    dest_folder = folder_path.rstrip("/\\") + "_renamed"
    print(f"\n📂 Dossier de destination : {dest_folder}")

    confirm = (
        input("\n🚀 Confirmer la copie et le renommage ? (O/N) : ").strip().upper()
    )
    if confirm != "O":
        print("❌ Opération annulée.")
        return

    if not os.path.exists(dest_folder):
        os.makedirs(dest_folder)
        print(f"✅ Dossier '{os.path.basename(dest_folder)}' créé.")

    print("\n🔄 Traitement en cours...")
    renamed_count, error_count = _copy_renamed(
        files, dates, folder_path, dest_folder, rename_format
    )

    print("\n✅ Opération terminée !")
    print(f"📊 Fichiers copiés et renommés : {renamed_count}")
    print(f"📂 Retrouvez vos fichiers dans : {dest_folder}")
    if error_count > 0:
        print(f"⚠️ Erreurs rencontrées : {error_count}")


def main():
    try:
        run_rename()
    except KeyboardInterrupt:
        print("\n\n👋 Sortie du programme.")
        sys.exit(0)
    except Exception as e:
        print(f"\n💥 Une erreur inattendue est survenue : {e}")
        input("\nAppuyez sur Entrée pour quitter...")


if __name__ == "__main__":
    sys.exit(run_cli(main))

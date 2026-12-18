import os
import sys
import time

from SudCore.console import console_supports_utf8, get_emojis, safe_print
from SudCore.format import format_size


def print_header():
    print(
        r"""
 ____            ___     __          _ _   ____                   
/ ___| _   _  __| \ \   / /_ _ _   _| | |_/ ___| _   _ _ __   ___ 
\___ \| | | |/ _` |\ \ / / _` | | | | | __\___ \| | | | '_ \ / __|
 ___) | |_| | (_| | \ V / (_| | |_| | | |_ ___) | |_| | | | | (__ 
|____/ \__,_|\__,_|  \_/ \__,_|\__,_|_|\__|____/ \__, |_| |_|\___|
                                                 |___/            
    """
    )


try:
    from SudSecurity.vault import create_key, default_key_path, load_key
    from SudSecurity.vault.sync import decrypt_tree, encrypt_tree, load_state, save_state, sync_step
except ImportError:
    try:
        print_header()
    except UnicodeEncodeError:
        # Fallback if the terminal doesn't support emojis
        print("\n === [SECURE] Sud Vault Sync === \n")
    print("❌ La bibliothèque 'cryptography' est manquante.")
    print("⚠️ Veuillez l'essayer d'installer avec : py -m pip install cryptography")
    sys.exit(1)

E = get_emojis(console_supports_utf8())


def manage_key():
    """Charge la clé de chiffrement ou propose d'en générer une."""
    key_path = default_key_path()
    fernet = load_key(key_path)
    if fernet is not None:
        safe_print(f"{E['SUCCESS']} Clé de chiffrement chargée ({key_path}).")
        return fernet

    safe_print(f"{E['WARN']} Clé de chiffrement introuvable : {key_path}")
    rep = input("Voulez-vous générer une nouvelle clé ? (O/N) : ").strip().upper()
    if rep != "O":
        safe_print(f"{E['ERROR']} Opération annulée, aucune clé disponible.")
        sys.exit(1)

    fernet = create_key(key_path)
    safe_print(f"{E['SUCCESS']} Nouvelle clé générée et sauvegardée : {key_path}")
    safe_print(
        f"{E['ALERT']} ATTENTION : copiez MANUELLEMENT ce fichier sur l'autre PC"
    )
    safe_print("   pour pouvoir déchiffrer vos fichiers. Ne le perdez pas, ne le partagez pas !")
    return fernet


SYNC_MESSAGES = {
    "delete_local": ("TRASH", "[Cloud -> Local] Suppression : {path}"),
    "delete_cloud": ("TRASH", "[Local -> Cloud] Suppression : {path}.sud"),
    "add_encrypted": ("LOCK", "[Local -> Cloud] Ajout chiffré : {path}"),
    "add_decrypted": ("UNLOCK", "[Cloud -> Local] Ajout déchiffré : {path}"),
    "update_encrypted": ("SYNC", "[Local -> Cloud] Maj chiffrée : {path}"),
    "update_decrypted": ("SYNC", "[Cloud -> Local] Maj déchiffrée : {path}"),
}


def report_sync_event(event, rel_path, error=None):
    """Affiche un événement de synchronisation."""
    if event == "sync_error":
        safe_print(f"{E['WARN']} Erreur de synchronisation sur '{rel_path}': {error}")
        return
    emoji, template = SYNC_MESSAGES[event]
    safe_print(f"{E[emoji]} {template.format(path=rel_path)}")


def print_error(error):
    safe_print(f"{E['ERROR']} Erreur: {error}")


def print_summary(start_time, files_processed, total_size, size_label):
    elapsed = time.time() - start_time
    safe_print(f"\n{E['SUCCESS']} Terminé en {elapsed:.2f}s !")
    safe_print(f"{E['FILE']} Fichiers traités : {files_processed}")
    safe_print(f"{E['BOX']} {size_label} : {format_size(total_size)}\n")


def mode_encryption(fernet):
    safe_print(f"\n--- {E['LOCK']} Mode Chiffrement (Local -> Cloud) ---")
    local_dir = input(
        f"{E['FOLDER']} Entrez le chemin du dossier local (fichiers clairs) : "
    ).strip()
    cloud_dir = input(
        f"{E['CLOUD']} Entrez le chemin du dossier distant (Cloud) : "
    ).strip()

    if not os.path.isdir(local_dir):
        safe_print(f"{E['ERROR']} Dossier local introuvable.")
        return

    os.makedirs(cloud_dir, exist_ok=True)
    start_time = time.time()
    safe_print(f"\n{E['ROCKET']} Début du chiffrement...")

    def on_start(rel_path):
        safe_print(f"{E['LOCK']} Chiffrement : {rel_path} ...", end=" ")

    count, size = encrypt_tree(fernet, local_dir, cloud_dir, on_start, print_error)
    print_summary(start_time, count, size, "Taille totale traitée")


def mode_decryption(fernet):
    safe_print(f"\n--- {E['UNLOCK']} Mode Déchiffrement (Cloud -> Local) ---")
    cloud_dir = input(
        f"{E['CLOUD']} Entrez le chemin du dossier distant (Cloud) : "
    ).strip()
    local_dir = input(
        f"{E['FOLDER']} Entrez le chemin du dossier local (où recréer les fichiers clairs) : "
    ).strip()

    if not os.path.isdir(cloud_dir):
        safe_print(f"{E['ERROR']} Dossier distant introuvable.")
        return

    os.makedirs(local_dir, exist_ok=True)
    start_time = time.time()
    safe_print(f"\n{E['ROCKET']} Début du déchiffrement...")

    def on_start(rel_path):
        safe_print(f"{E['UNLOCK']} Déchiffrement : {rel_path} ...", end=" ")

    count, size = decrypt_tree(fernet, cloud_dir, local_dir, on_start, print_error)
    print_summary(start_time, count, size, "Taille totale restaurée")


def mode_sync(fernet):
    safe_print(f"\n--- {E['SYNC']} Mode Synchronisation Continue ---")
    safe_print(
        f"{E['WARN']} ATTENTION : Ce mode REPRODUIT LES SUPPRESSIONS des deux côtés."
    )
    local_dir = input(f"{E['FOLDER']} Entrez le chemin du dossier local : ").strip()
    cloud_dir = input(
        f"{E['CLOUD']} Entrez le chemin du dossier distant (Cloud) : "
    ).strip()

    os.makedirs(local_dir, exist_ok=True)
    os.makedirs(cloud_dir, exist_ok=True)

    state = load_state(local_dir)

    safe_print(
        f"\n{E['SHIELD']} Démarrage de la surveillance... (Appuyez sur Ctrl+C pour arrêter)"
    )

    try:
        while True:
            changed = sync_step(fernet, local_dir, cloud_dir, state, report_sync_event)
            if changed:
                save_state(local_dir, state)
            time.sleep(3)
    except KeyboardInterrupt:
        safe_print(
            f"\n\n{E['STOP']} Arrêt de la synchronisation continue demandé par l'utilisateur."
        )
        save_state(local_dir, state)
        safe_print(f"{E['SUCCESS']} État sauvegardé. À bientôt !")


def main():
    try:
        print_header()
    except UnicodeEncodeError:
        pass
    fernet = manage_key()

    while True:
        safe_print("\n" + "=" * 40)
        safe_print(" MENU PRINCIPAL - SUD VAULT SYNC")
        safe_print("=" * 40)
        safe_print(
            f"1. {E['LOCK']} Chiffrer un dossier complet (Local -> Cloud) [Copie]"
        )
        safe_print(
            f"2. {E['UNLOCK']} Déchiffrer un dossier complet (Cloud -> Local) [Copie]"
        )
        safe_print(
            f"3. {E['SYNC']} Lancer la Synchronisation Continue (Bidirectionnelle)"
        )
        safe_print(f"0. {E['ERROR']} Quitter")
        safe_print("=" * 40)

        choix = input(f"\n{E['POINTER']} Votre choix : ").strip()

        if choix == "1":
            mode_encryption(fernet)
        elif choix == "2":
            mode_decryption(fernet)
        elif choix == "3":
            mode_sync(fernet)
        elif choix == "0":
            safe_print(f"{E['BYE']} Au revoir !")
            break
        else:
            safe_print(f"{E['ERROR']} Option invalide.")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        safe_print(f"\n\n{E['ERROR']} Programme interrompu (Ctrl+C). À bientôt !")
        sys.exit(0)

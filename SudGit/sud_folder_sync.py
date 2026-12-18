import argparse
import json
import os
import sys
from pathlib import Path

from SudCore.console import safe_print
from SudGit.folder_sync.engine import run_once
from SudGit.folder_sync.live import run_live
from SudGit.folder_sync.models import (
    DEFAULT_EXCLUDED_DIRS,
    DEFAULT_LABELS,
    DEFAULT_TRASH_RETENTION_DAYS,
    E,
)

DEFAULT_CONFIG_PATH = Path(__file__).resolve().parent / "sud_folder_sync_config.json"


def print_banner():
    safe_print(
        r"""
 ____            _ _____     _     _            ____                  
/ ___| _   _  __| |  ___|__ | | __| | ___ _ __ / ___| _   _ _ __   ___ 
\___ \| | | |/ _` | |_ / _ \| |/ _` |/ _ \ '__|\___ \| | | | '_ \ / __|
 ___) | |_| | (_| |  _| (_) | | (_| |  __/ |    ___) | |_| | | | | (__ 
|____/ \__,_|\__,_|_|  \___/|_|\__,_|\___|_|   |____/ \__, |_| |_|\___|
                                                       |___/            
    """
    )


def normalize_root(path_text):
    return Path(path_text.strip().strip('"')).expanduser().resolve()


def load_labels(config_path=None):
    path = Path(config_path).expanduser() if config_path else DEFAULT_CONFIG_PATH
    if config_path is None and not path.exists():
        return DEFAULT_LABELS
    try:
        with path.open(encoding="utf-8-sig") as handle:
            config = json.load(handle)
    except (OSError, ValueError) as exc:
        raise ValueError(f"Configuration illisible : {path} : {exc}") from exc
    if not isinstance(config, dict):
        raise ValueError("La configuration doit être un objet JSON.")
    labels = tuple(config.get(key, default) for key, default in zip(
        ("left_label", "right_label"), DEFAULT_LABELS
    ))
    if any(not isinstance(label, str) or not label.strip()
           or not label.isprintable() for label in labels):
        raise ValueError("left_label et right_label doivent être des textes non vides sur une ligne.")
    return tuple(label.strip() for label in labels)


def validate_roots(left_root, right_root, labels=DEFAULT_LABELS):
    if not left_root.exists() or not left_root.is_dir():
        raise ValueError(f"Le dossier {labels[0]} n'existe pas : {left_root}")
    if not right_root.exists() or not right_root.is_dir():
        raise ValueError(f"Le dossier {labels[1]} n'existe pas : {right_root}")
    if left_root == right_root:
        raise ValueError("Les deux dossiers doivent être différents.")
    if left_root in right_root.parents or right_root in left_root.parents:
        raise ValueError("Les deux dossiers ne doivent pas être imbriqués.")


def ask_path(label):
    while True:
        value = input(f"{E['POINTER']} {label} : ").strip()
        if value:
            return normalize_root(value)


def ask_mode():
    safe_print("\nModes :")
    safe_print("1. Lancement unique (un seul scan puis arrêt)")
    safe_print("2. Live (boucle continue)")
    while True:
        choice = input(f"{E['POINTER']} Votre choix (1-2) : ").strip()
        if choice == "1":
            return "once"
        if choice == "2":
            return "live"
        safe_print(f"{E['ERROR']} Choix invalide.")


def ask_interval():
    value = input("Intervalle en secondes (défaut 60, minimum 10) : ").strip()
    if not value:
        return 60
    try:
        return max(10, int(value))
    except ValueError:
        safe_print(f"{E['WARN']}  Valeur invalide, intervalle réglé à 60s.")
        return 60


def ask_dry_run():
    value = input("Mode test sans copie ? (o/N) : ").strip().lower()
    return value in {"o", "oui", "y", "yes"}


def ask_direction(labels=DEFAULT_LABELS):
    safe_print("\nSens de synchronisation :")
    safe_print(f"1. {labels[0]} <-> {labels[1]} (bidirectionnel, défaut)")
    safe_print(f"2. {labels[0]} -> {labels[1]}")
    safe_print(f"3. {labels[1]} -> {labels[0]}")
    while True:
        choice = input(f"{E['POINTER']} Votre choix (1-3) : ").strip() or "1"
        if choice in {"1", "2", "3"}:
            return {"1": "both", "2": "left-to-right", "3": "right-to-left"}[choice]
        safe_print(f"{E['ERROR']} Choix invalide.")


def build_parser():
    parser = argparse.ArgumentParser(
        description="Synchronisation de deux dossiers, bidirectionnelle ou à sens unique."
    )
    parser.add_argument("left", nargs="?", help="Premier dossier à synchroniser.")
    parser.add_argument("right", nargs="?", help="Second dossier à synchroniser.")
    parser.add_argument(
        "--direction",
        choices=["both", "left-to-right", "right-to-left"],
        help="Sens de copie (défaut : both). En sens unique, la source fait référence et --prefer est ignoré.",
    )
    parser.add_argument(
        "--config",
        type=Path,
        help=f"Configuration JSON des libellés (par défaut, fichier optionnel : {DEFAULT_CONFIG_PATH.name}, à côté du script).",
    )
    parser.add_argument(
        "--mode",
        choices=["once", "live"],
        default=None,
        help="Mode de lancement : once ou live.",
    )
    mode_shortcuts = parser.add_mutually_exclusive_group()
    mode_shortcuts.add_argument(
        "--once",
        action="store_true",
        help="Raccourci pour --mode once : un seul scan puis arrêt.",
    )
    mode_shortcuts.add_argument(
        "--live",
        action="store_true",
        help="Raccourci pour --mode live : boucle continue.",
    )
    parser.add_argument(
        "--interval",
        type=int,
        default=60,
        help="Intervalle du mode live en secondes (minimum 10).",
    )
    parser.add_argument(
        "--prefer",
        choices=["newer", "left", "right"],
        default="newer",
        help="Stratégie si les deux fichiers existent mais diffèrent.",
    )
    parser.add_argument(
        "--exclude-dir",
        action="append",
        default=[],
        help="Dossier à ignorer. Peut être répété.",
    )
    parser.add_argument(
        "--dry-run",
        "--test",
        action="store_true",
        help="Mode test : affiche les opérations sans copier de fichiers.",
    )
    parser.add_argument(
        "--delete",
        action="store_true",
        help=(
            "Propage les suppressions connues grâce à l'état précédent. "
            "À tester d'abord avec --test."
        ),
    )
    parser.add_argument(
        "--trash-retention-days",
        type=int,
        default=DEFAULT_TRASH_RETENTION_DAYS,
        help="Conserve les fichiers dans le tampon pendant ce nombre de jours (défaut : 30).",
    )
    parser.add_argument(
        "--compact",
        action="store_true",
        help=(
            "En mode live, rafraîchit un panneau de statut au lieu "
            "d'ajouter des lignes à chaque passage."
        ),
    )
    return parser


def _resolve_mode(args):
    if args.once:
        return "once"
    if args.live:
        return "live"
    return args.mode or ask_mode()


def _print_run_summary(labels, direction, delete, dry_run):
    arrow = {"both": "<->", "left-to-right": "->", "right-to-left": "<-"}[direction]
    safe_print(f"\n{E['SYNC']} Sens : {labels[0]} {arrow} {labels[1]}")
    if direction != "both":
        safe_print("La source fait référence, même si la destination est plus récente.")
    safe_print(
        f"\n{E['GEAR']} Comparaison basée sur date de création + date de modification + taille."
    )
    safe_print(f"{E['WARN']}  Les suppressions ne sont propagées qu'avec --delete.")
    if delete:
        safe_print(
            f"{E['WARN']}  Propagation des suppressions active, basée sur l'état précédent."
        )
    if dry_run:
        safe_print(
            f"{E['TEST']} Mode test actif : scan complet, affichage des modifications, aucune copie."
        )


def _execute(mode, args, left_root, right_root, excluded_dirs, dry_run, interval, direction, labels):
    if mode == "live":
        run_live(
            left_root,
            right_root,
            excluded_dirs,
            args.prefer,
            dry_run,
            interval,
            args.delete,
            args.compact,
            args.trash_retention_days,
            direction=direction,
            labels=labels,
        )
    else:
        run_once(
            left_root,
            right_root,
            excluded_dirs,
            args.prefer,
            dry_run,
            args.delete,
            trash_retention_days=args.trash_retention_days,
            direction=direction,
            labels=labels,
        )


def _run(args):
    labels = load_labels(args.config)
    left_root = normalize_root(args.left) if args.left else ask_path(f"Dossier {labels[0]}")
    right_root = normalize_root(args.right) if args.right else ask_path(f"Dossier {labels[1]}")
    direction = args.direction or (
        "both" if args.left and args.right else ask_direction(labels)
    )
    mode = _resolve_mode(args)
    interval = max(10, args.interval)
    if mode == "live" and not (args.mode or args.live):
        interval = ask_interval()
    dry_run = args.dry_run if args.left and args.right else args.dry_run or ask_dry_run()
    excluded_dirs = DEFAULT_EXCLUDED_DIRS | set(args.exclude_dir)

    validate_roots(left_root, right_root, labels)
    _print_run_summary(labels, direction, args.delete, dry_run)
    _execute(mode, args, left_root, right_root, excluded_dirs, dry_run, interval, direction, labels)


def main():
    if os.name == "nt":
        os.system("color")

    print_banner()
    parser = build_parser()
    args = parser.parse_args()
    if args.trash_retention_days < 1:
        parser.error("--trash-retention-days doit être au moins 1")

    try:
        _run(args)
    except KeyboardInterrupt:
        safe_print(f"\n{E['BYE']} Arrêt demandé. Fermeture de SudFolder Sync.")
    except Exception as exc:
        safe_print(f"\n{E['ERROR']} {exc}")
        sys.exit(1)


if __name__ == "__main__":
    main()

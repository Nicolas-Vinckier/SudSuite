"""CLI du compresseur de dossiers SudMedia.

La logique réutilisable est répartie dans ``SudMedia.utils.folder_archive``.
"""

import argparse
import datetime
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path

from SudMedia.utils.folder_archive import (
    Toolchain,
    check_archive_already_extracted,
    describe_backend,
    detect_toolchain,
    execute_compression,
    execute_extraction,
    parse_threads,
    select_backend,
    smart_merge_extracted,
    verify_archive,
)
from SudCore.console import configure_console_output, run_cli
from SudCore.files import clean_input_path, resolve_input_paths
from SudMedia.utils.filesystem import (
    detect_archive_format,
    find_archive_files,
    make_staging_folder,
    remove_output_from_entries,
    resolve_archive_output_path,
    resolve_extraction_paths,
    scan_folder,
    ScannedEntry,
)
from SudCore.format import format_size
from SudMedia.utils.metrics import analyze_size_change


def print_diagnostics(tools, requested_threads, effective_threads):
    print("\n" + "=" * 60)
    print("DIAGNOSTIC PERFORMANCE")
    print("=" * 60)
    print(f"CPU logique       : {max(1, os.cpu_count() or 1)}")
    print(f"Threads demandes  : {'auto' if requested_threads == 0 else requested_threads}")
    print(f"Threads cibles    : {effective_threads}")
    print(f"7-Zip             : {tools.sevenzip or 'non detecte'}")
    print(f"XZ                : {tools.xz or 'non detecte'}")
    print("=" * 60)


def _threads_label(requested_threads):
    return "auto" if requested_threads == 0 else requested_threads


def _print_extraction_header(archive_path, final_folder, archive_format, thread_info=None):
    print("\n" + "=" * 60)
    print("DECOMPRESSION")
    print("=" * 60)
    print(f"[Source] {archive_path}")
    print(f"[Destination] {final_folder}")
    print(f"[Format] {archive_format.upper()}")
    if thread_info is not None:
        requested_threads, effective_threads = thread_info
        print(
            f"[Threads] {_threads_label(requested_threads)} (CPU logique : {effective_threads})"
        )


def _print_identical_footer(total_files, final_folder):
    print("\n" + "=" * 60)
    print("DECOMPRESSION TERMINEE")
    print("=" * 60)
    print("Statut             : Deja extrait (100% identique, checksum valide)")
    print(f"Fichiers ignores    : {total_files} (aucun doublon cree)")
    print(f"Emplacement         : {final_folder}")
    print("=" * 60)


def _print_extraction_footer(
    used_backend, elapsed, new_cnt, skipped_cnt, renamed_cnt, extracted_sz, final_folder
):
    print("\n" + "=" * 60)
    print("DECOMPRESSION TERMINEE")
    print("=" * 60)
    print(f"Moteur             : {describe_backend(used_backend)}")
    print(f"Temps total         : {elapsed:.2f} s")
    print(f"Nouveaux fichiers   : {new_cnt}")
    if skipped_cnt:
        print(f"Fichiers identiques : {skipped_cnt} (non dupliques)")
    if renamed_cnt:
        print(f"Fichiers renomes    : {renamed_cnt} (conflits evites)")
    print(f"Taille extraite     : {format_size(extracted_sz)}")
    print(f"Emplacement         : {final_folder}")
    print("=" * 60)


def decompress_single_archive(
    archive_path: Path,
    destination_input: str | None = None,
    tools: Toolchain | None = None,
    cli_args=None,
    create_subfolder: bool = True,
    quiet: bool = False,
    show_header: bool = True,
    show_footer: bool = True,
) -> tuple[str, int | None, int | None, Path]:
    """Décompresse une archive individuelle vers sa destination."""
    archive_format = detect_archive_format(archive_path)
    requested_threads, effective_threads = parse_threads(
        getattr(cli_args, "threads", "auto")
    )
    if tools is None:
        tools = detect_toolchain(cli_args)

    destination_root, final_folder = resolve_extraction_paths(
        archive_path, destination_input, create_subfolder=create_subfolder
    )
    print_header = show_header and not quiet
    print_footer = show_footer and not quiet

    # Vérification préventive : l'archive est-elle déjà 100% extraite et identique ?
    is_identical, total_files, _total_sz = check_archive_already_extracted(
        archive_path, final_folder
    )
    if is_identical:
        if print_header:
            _print_extraction_header(archive_path, final_folder, archive_format)
        if print_footer:
            _print_identical_footer(total_files, final_folder)
        return "skip-identical", total_files, 0, final_folder

    staging_folder = make_staging_folder(
        destination_root, final_folder, allow_existing_final=True
    )

    if print_header:
        _print_extraction_header(
            archive_path,
            final_folder,
            archive_format,
            (requested_threads, effective_threads),
        )

    started_at = time.perf_counter()
    try:
        used_backend, _raw_files, _raw_size = execute_extraction(
            archive_format,
            archive_path,
            staging_folder,
            tools,
            getattr(cli_args, "engine", "auto"),
            requested_threads,
            effective_threads,
            quiet=quiet,
        )
        new_cnt, skipped_cnt, renamed_cnt, extracted_sz = smart_merge_extracted(
            staging_folder, final_folder
        )
        elapsed = time.perf_counter() - started_at

        if print_footer:
            _print_extraction_footer(
                used_backend, elapsed, new_cnt, skipped_cnt, renamed_cnt,
                extracted_sz, final_folder,
            )
        return used_backend, new_cnt + renamed_cnt, extracted_sz, final_folder
    except BaseException:
        shutil.rmtree(staging_folder, ignore_errors=True)
        raise


def _resolve_batch_destination(target_folder, destination_input):
    if destination_input:
        dest_root = Path(destination_input).expanduser()
        if not dest_root.is_absolute():
            dest_root = Path.cwd() / dest_root
    else:
        dest_root = target_folder

    dest_root = dest_root.resolve()
    dest_root.mkdir(parents=True, exist_ok=True)
    return dest_root


def _print_batch_header(
    target_folder, archives, dest_root, create_subfolder, requested_threads, effective_threads
):
    print("\n" + "=" * 60)
    print("DECOMPRESSION PAR LOT")
    print("=" * 60)
    print(f"[Dossier source] {target_folder}")
    print(f"[Archives trouvees] {len(archives)}")
    print(f"[Destination] {dest_root}")
    print(
        f"[Organisation] {'Sous-dossier dedie par archive' if create_subfolder else 'Directement dans la destination'}"
    )
    print(
        f"[Threads] {_threads_label(requested_threads)} (CPU logique : {effective_threads})"
    )
    print("=" * 60)


def _print_batch_archive_result(used_backend, arch_elapsed, total_size, final_folder):
    if used_backend == "skip-identical":
        print(
            f"  -> Deja extrait (100% identique, decompresssion ignoree) -> {final_folder}"
        )
    else:
        size_label = (
            f" ({format_size(total_size)})" if total_size is not None else ""
        )
        print(f"  -> Reussie en {arch_elapsed:.2f} s{size_label} -> {final_folder}")


def _print_batch_summary(
    archives, successes, failures, total_files_count, total_extracted_size,
    total_batch_time, dest_root,
):
    print("\n" + "=" * 60)
    print("BILAN DE LA DECOMPRESSION PAR LOT")
    print("=" * 60)
    print(f"Archives traitees   : {len(archives)}")
    print(f"Succes              : {len(successes)}")
    print(f"Echecs              : {len(failures)}")
    print(f"Fichiers extraits   : {total_files_count}")
    print(f"Taille totale       : {format_size(total_extracted_size)}")
    print(f"Temps total         : {total_batch_time:.2f} s")
    print(f"Dossier destination : {dest_root}")
    if failures:
        print("\nDetails des echecs :")
        for arch, err in failures:
            print(f"  - {arch.name} : {err}")
    print("=" * 60)


def decompress_folder_archives(
    target_folder: Path,
    archives: list[Path],
    destination_input: str | None = None,
    tools: Toolchain | None = None,
    cli_args=None,
    create_subfolder: bool = True,
    quiet: bool = False,
) -> int:
    """Décompresse toutes les archives d'un dossier par lot."""
    requested_threads, effective_threads = parse_threads(
        getattr(cli_args, "threads", "auto")
    )
    if tools is None:
        tools = detect_toolchain(cli_args)

    dest_root = _resolve_batch_destination(target_folder, destination_input)

    if not quiet:
        _print_batch_header(
            target_folder, archives, dest_root, create_subfolder,
            requested_threads, effective_threads,
        )

    total_extracted_size = 0
    total_files_count = 0
    successes = []
    failures = []
    batch_start = time.perf_counter()

    for idx, archive_path in enumerate(archives, start=1):
        if not quiet:
            print(f"\n[{idx}/{len(archives)}] Archive : {archive_path.name}")
        arch_start = time.perf_counter()
        try:
            used_backend, file_count, total_size, final_folder = (
                decompress_single_archive(
                    archive_path,
                    destination_input=str(dest_root),
                    tools=tools,
                    cli_args=cli_args,
                    create_subfolder=create_subfolder,
                    quiet=quiet,
                    show_header=False,
                    show_footer=False,
                )
            )
            arch_elapsed = time.perf_counter() - arch_start
            if total_size is not None:
                total_extracted_size += total_size
            if file_count is not None:
                total_files_count += file_count
            successes.append(
                (archive_path, final_folder, arch_elapsed, total_size, used_backend)
            )
            if not quiet:
                _print_batch_archive_result(
                    used_backend, arch_elapsed, total_size, final_folder
                )
        except KeyboardInterrupt:
            if not quiet:
                print(
                    f"\n[Interruption] Operation annulee par l'utilisateur pendant '{archive_path.name}'."
                )
            return 130
        except Exception as exc:
            failures.append((archive_path, str(exc)))
            if not quiet:
                print(f"  -> Echec : {exc}")

    total_batch_time = time.perf_counter() - batch_start
    if not quiet:
        _print_batch_summary(
            archives, successes, failures, total_files_count,
            total_extracted_size, total_batch_time, dest_root,
        )
    return 0 if not failures else 1


def _collect_folder_archives(input_path, cli_args, recursive):
    archives = find_archive_files(input_path, recursive=recursive)
    if not archives and not recursive and not (cli_args and cli_args.input):
        sub_choice = (
            input(
                "Aucune archive au 1er niveau. Rechercher recursivement dans les sous-dossiers ? (o/N) : "
            )
            .strip()
            .lower()
        )
        if sub_choice in {"o", "oui", "y", "yes"}:
            archives = find_archive_files(input_path, recursive=True)
    return archives


def _ask_output_path(cli_args, prompt):
    if cli_args and cli_args.output is not None:
        return clean_input_path(cli_args.output)
    return clean_input_path(input(prompt))


def _ask_create_subfolder(cli_args):
    if getattr(cli_args, "no_subfolder", False):
        return False
    if cli_args and cli_args.input:
        return True
    subfolder_choice = (
        input("Creer un sous-dossier pour chaque archive ? (O/n, defaut = O) : ")
        .strip()
        .lower()
    )
    return subfolder_choice not in {"n", "non", "no"}


def _decompress_archives_folder(input_path, tools, cli_args, quiet):
    recursive = getattr(cli_args, "recursive", False)
    archives = _collect_folder_archives(input_path, cli_args, recursive)

    if not archives:
        if not quiet:
            print(
                f"[Info] Aucune archive (.zip, .tar.xz, .txz) trouvee dans '{input_path}'."
            )
        return 0

    if not quiet:
        print(f"[Analyse] {len(archives)} archive(s) detectee(s) dans le dossier.")
    destination_input = _ask_output_path(
        cli_args,
        "Dossier parent de destination (Entree = dans le dossier des archives) : ",
    )
    create_subfolder = _ask_create_subfolder(cli_args)

    return decompress_folder_archives(
        input_path,
        archives,
        destination_input=destination_input,
        tools=tools,
        cli_args=cli_args,
        create_subfolder=create_subfolder,
        quiet=quiet,
    )


def _decompress_archive_file(input_path, tools, cli_args, quiet):
    try:
        detect_archive_format(input_path)
    except ValueError as exc:
        print(f"[Erreur] {exc}")
        return 2

    destination_input = _ask_output_path(
        cli_args,
        "Dossier parent de destination (Entree = a cote de l'archive) : ",
    )

    create_subfolder = not getattr(cli_args, "no_subfolder", False)
    try:
        decompress_single_archive(
            input_path,
            destination_input=destination_input,
            tools=tools,
            cli_args=cli_args,
            create_subfolder=create_subfolder,
            quiet=quiet,
            show_header=True,
            show_footer=True,
        )
        return 0
    except KeyboardInterrupt:
        print(
            "\n[Interruption] Operation annulee. Extraction partielle supprimee."
        )
        return 130
    except Exception as exc:
        print(f"\n[Erreur Fatale] {exc}")
        return 1


def decompress_archive(cli_args=None):
    configure_console_output()
    quiet = bool(getattr(cli_args, "quiet", False))
    raw_input = (
        cli_args.input
        if cli_args and cli_args.input
        else input(
            "📦 Archive ou dossier d'archives a decompresser (.zip, .tar.xz ou dossier) : "
        )
    )
    input_paths = resolve_input_paths(raw_input)
    if len(input_paths) != 1:
        print("[Erreur] La decompression accepte une seule archive ou un seul dossier d'archives.")
        return 2
    input_path = input_paths[0]
    if not input_path.exists():
        print(f"[Erreur] '{input_path}' n'existe pas.")
        return 2

    requested_threads, effective_threads = parse_threads(
        getattr(cli_args, "threads", "auto")
    )
    tools = detect_toolchain(cli_args)
    if getattr(cli_args, "diagnostic", False):
        print_diagnostics(tools, requested_threads, effective_threads)

    if input_path.is_dir():
        return _decompress_archives_folder(input_path, tools, cli_args, quiet)
    return _decompress_archive_file(input_path, tools, cli_args, quiet)


def _compression_mode(mode):
    return {"1": (".zip", "Classique"), "2": (".zip", "Medium"), "3": (".tar.xz", "Ultra")}.get(
        mode, (None, None)
    )


def _split_exclusion_values(values):
    """Normalise les options d'exclusion repetables et separees par virgules."""
    normalized = []
    for raw_value in values or []:
        for value in str(raw_value).replace(";", ",").split(","):
            clean_value = value.strip().strip("\"'")
            if clean_value:
                normalized.append(clean_value)
    return normalized


def _unique_folder_archive_roots(folders):
    """Attribue un nom racine unique a chaque dossier dans une archive commune."""
    counts = {}
    roots = {}
    for folder in folders:
        base_name = folder.name or "Dossier"
        key = base_name.casefold()
        counts[key] = counts.get(key, 0) + 1
        roots[folder] = base_name if counts[key] == 1 else f"{base_name}_{counts[key]}"
    return roots


def _scan_compression_targets(
    target_folders,
    quiet=False,
    exclude_folders=None,
    exclude_files=None,
    exclude_extensions=None,
    include_folder_root=False,
):
    all_entries = []
    total_size = 0
    all_skipped = []
    archive_roots = _unique_folder_archive_roots(target_folders) if include_folder_root else {}

    for folder in target_folders:
        entries, folder_size, skipped = scan_folder(
            folder,
            quiet=quiet,
            exclude_folders=exclude_folders,
            exclude_files=exclude_files,
            exclude_extensions=exclude_extensions,
        )
        if include_folder_root:
            root_name = archive_roots[folder]
            entries = [
                ScannedEntry(
                    entry.path,
                    str(Path(root_name) / entry.arcname),
                    entry.size,
                )
                for entry in entries
            ]
        all_entries.extend(entries)
        total_size += folder_size
        all_skipped.extend(skipped)

    return all_entries, total_size, all_skipped


def _default_archive_filename(label, extension):
    return f"{label}_Archive_{datetime.datetime.now():%Y%m%d_%H%M%S}{extension}"


def _print_compression_analysis(
    target_folders,
    entries,
    total_size,
    skipped,
    tools,
    requested_threads,
    exclude_folders,
    exclude_files,
    exclude_extensions,
):
    if len(target_folders) == 1:
        print(f"\n[Analyse] Dossier : {target_folders[0].name}")
    else:
        print(f"\n[Analyse] Dossiers : {len(target_folders)}")
        for folder in target_folders:
            print(f"  - {folder}")
    print(f"[Analyse] Taille a traiter : {format_size(total_size)} ({len(entries)} fichiers)")
    if exclude_folders or exclude_files or exclude_extensions:
        print("[Analyse] Exclusions personnalisees appliquees :")
        if exclude_folders:
            print(f"  - Dossiers : {', '.join(exclude_folders)}")
        if exclude_files:
            print(f"  - Fichiers : {', '.join(exclude_files)}")
        if exclude_extensions:
            print(f"  - Extensions : {', '.join(exclude_extensions)}")
    print(f"[Analyse] CPU : {max(1, os.cpu_count() or 1)} thread(s) logique(s)")
    print(f"[Detection] 7-Zip: {tools.sevenzip or 'absent -> fallback Python pour ZIP'}")
    print(f"[Detection] XZ: {tools.xz or 'absent -> 7-Zip XZ ou fallback Python pour TAR.XZ'}")
    if skipped:
        print(f"[Attention] {len(skipped)} fichier(s) impossible(s) a analyser et ignores.")
        for path, error in skipped[:5]:
            print(f"  - {path}: {error}")


def _run_compression(
    mode,
    mode_label,
    entries,
    total_size,
    target_folder,
    output_path,
    tools,
    requested_threads,
    quiet=False,
    engine="auto",
    verify_mode="quick",
):
    try:
        backends = select_backend(mode, engine, tools)
    except RuntimeError as exc:
        print(f"[Erreur] {exc}")
        return 2

    print("\n" + "=" * 60)
    print(f"COMPRESSION {mode_label.upper()}")
    print("=" * 60)
    print(f"[Sortie] {output_path}")
    print(
        f"[Threads] {'auto' if requested_threads == 0 else requested_threads} "
        f"(CPU logique : {max(1, os.cpu_count() or 1)})"
    )
    print(f"[Strategie] {' -> '.join(describe_backend(backend) for backend in backends)}")
    print(f"[Verification] {verify_mode}")
    global_start = time.perf_counter()
    try:
        with tempfile.TemporaryDirectory(prefix="SudMedia_archive_", dir=Path(output_path).parent) as work_dir:
            staged_archive = Path(work_dir) / Path(output_path).name
            compression_start = time.perf_counter()
            used_backend = execute_compression(
                mode,
                backends,
                entries,
                total_size,
                target_folder,
                staged_archive,
                tools,
                requested_threads,
                quiet=quiet,
            )
            compression_elapsed = time.perf_counter() - compression_start
            if not staged_archive.is_file():
                raise RuntimeError("Le moteur n'a produit aucun fichier d'archive.")
            verify_archive(staged_archive, mode, verify_mode, len(entries), tools, requested_threads)
            final_size = staged_archive.stat().st_size
            os.replace(staged_archive, output_path)
        size_analysis = analyze_size_change(total_size, final_size)
        throughput = total_size / compression_elapsed if compression_elapsed > 0 else 0
        print("\n" + "=" * 60)
        print("COMPRESSION TERMINEE")
        print("=" * 60)
        print(f"Moteur             : {describe_backend(used_backend)}")
        print(f"Temps compression   : {compression_elapsed:.2f} s")
        print(f"Temps total         : {time.perf_counter() - global_start:.2f} s")
        print(f"Debit source        : {format_size(throughput)}/s")
        print(f"Taille source       : {format_size(total_size)}")
        print(f"Taille finale       : {format_size(final_size)}")
        label = "Gain d'espace" if size_analysis.variation <= 0 else "Augmentation"
        print(f"{label:<20}: {abs(size_analysis.reduction_percent):.2f}%")
        print(f"Fichiers            : {len(entries)}")
        print(f"Emplacement         : {output_path}")
        print("=" * 60)
        return 0
    except KeyboardInterrupt:
        print("\n[Interruption] Operation annulee. Archive partielle supprimee.")
        return 130
    except Exception as exc:
        print(f"\n[Erreur Fatale] {exc}")
        return 1


def _compress_one_archive(
    target_folders,
    mode,
    mode_label,
    ext,
    output_input,
    tools,
    requested_threads,
    quiet,
    exclude_folders,
    exclude_files,
    exclude_extensions,
    engine,
    verify_mode,
):
    if len(target_folders) > 1 and mode in {"1", "2"} and engine != "python":
        print("[Info] Archive ZIP multi-dossiers : utilisation du moteur Python pour conserver l'arborescence.")
        engine = "python"
    entries, total_size, skipped = _scan_compression_targets(
        target_folders,
        quiet=quiet,
        exclude_folders=exclude_folders,
        exclude_files=exclude_files,
        exclude_extensions=exclude_extensions,
        include_folder_root=len(target_folders) > 1,
    )
    _print_compression_analysis(
        target_folders,
        entries,
        total_size,
        skipped,
        tools,
        requested_threads,
        exclude_folders,
        exclude_files,
        exclude_extensions,
    )
    label = target_folders[0].name if len(target_folders) == 1 else "Dossiers"
    output_filename = _default_archive_filename(label, ext)
    default_output_dir = target_folders[0].parent
    try:
        output_path = resolve_archive_output_path(
            output_input, default_output_dir, output_filename, ext
        )
    except Exception as exc:
        print(f"[Erreur] Impossible de preparer le chemin de sortie : {exc}")
        return 2

    for folder in target_folders:
        entries, removed_size = remove_output_from_entries(entries, output_path)
        total_size -= removed_size
        if removed_size:
            print("[Analyse] Une ancienne archive de sortie situee dans la source a ete exclue.")

    return _run_compression(
        mode,
        mode_label,
        entries,
        total_size,
        str(target_folders[0] if len(target_folders) == 1 else target_folders[0].parent),
        output_path,
        tools,
        requested_threads,
        quiet=quiet,
        engine=engine,
        verify_mode=verify_mode,
    )


def _compress_separate_archives(
    target_folders,
    mode,
    mode_label,
    ext,
    output_input,
    tools,
    requested_threads,
    quiet,
    exclude_folders,
    exclude_files,
    exclude_extensions,
    engine,
    verify_mode,
):
    if output_input:
        output_root = Path(output_input).expanduser()
        if not output_root.is_absolute():
            output_root = (Path.cwd() / output_root).resolve()
        if output_root.exists() and output_root.is_file():
            print("[Erreur] Pour plusieurs archives separees, choisissez un dossier de sortie.")
            return 2
        output_root.mkdir(parents=True, exist_ok=True)
    else:
        output_root = None

    failures = 0
    for index, folder in enumerate(target_folders, start=1):
        print(f"\n[{index}/{len(target_folders)}] Dossier : {folder}")
        output_dir = output_root if output_root is not None else folder.parent
        result = _compress_one_archive(
            [folder],
            mode,
            mode_label,
            ext,
            str(output_dir),
            tools,
            requested_threads,
            quiet,
            exclude_folders,
            exclude_files,
            exclude_extensions,
            engine,
            verify_mode,
        )
        if result == 130:
            return 130
        if result != 0:
            failures += 1
    return 0 if failures == 0 else 1


def _ask_compression_mode(cli_args):
    mode = cli_args.mode if cli_args and cli_args.mode else None
    if not mode:
        print("\n1. CLASSIQUE - ZIP Deflate, priorite vitesse")
        print("2. MEDIUM    - ZIP BZip2, meilleur gain d'espace")
        print("3. ULTRA     - TAR.XZ / LZMA2, multithread si possible")
        mode = input("\nVotre choix (1, 2 ou 3) : ").strip()
    return mode


def _ask_batch_mode(cli_args, target_folders):
    batch_mode = getattr(cli_args, "batch_archive", None)
    if len(target_folders) > 1 and not batch_mode:
        print("\nPlusieurs dossiers detectes :")
        print("1. Une seule archive contenant tous les dossiers")
        print("2. Une archive par dossier")
        return {"1": "single", "2": "separate"}.get(
            input("\nVotre choix (1 ou 2) : ").strip()
        )
    return batch_mode or "single"


def _ask_compression_output(cli_args, batch_mode):
    output_prompt = (
        "Dossier de sortie (Entree = archives a cote de chaque dossier source) : "
        if batch_mode == "separate"
        else "Chemin de sortie (Entree = archive a cote du dossier source) : "
    )
    return _ask_output_path(cli_args, output_prompt)


def compress_folder(cli_args=None):
    configure_console_output()
    print("\n        SUDMEDIA FOLDER COMPRESSOR - FAST ENGINE\n")
    quiet = bool(getattr(cli_args, "quiet", False))
    raw_input = (
        cli_args.input
        if cli_args and cli_args.input
        else input(
            "📂 Dossier a compresser (glissez-deposez ou nom) : "
        )
    )
    target_folders = resolve_input_paths(raw_input)
    if not target_folders:
        print("[Erreur] Aucun dossier indique.")
        return 2
    invalid_folders = [folder for folder in target_folders if not folder.is_dir()]
    if invalid_folders:
        print(f"[Erreur] '{invalid_folders[0]}' n'est pas un dossier valide.")
        return 2

    try:
        requested_threads, effective_threads = parse_threads(getattr(cli_args, "threads", "auto"))
    except ValueError as exc:
        print(f"[Erreur] {exc}")
        return 2

    tools = detect_toolchain(cli_args)
    if getattr(cli_args, "diagnostic", False):
        print_diagnostics(tools, requested_threads, effective_threads)
    exclude_folders = _split_exclusion_values(getattr(cli_args, "exclude_folder", []))
    exclude_files = _split_exclusion_values(getattr(cli_args, "exclude_file", []))
    exclude_extensions = _split_exclusion_values(getattr(cli_args, "exclude_extension", []))

    mode = _ask_compression_mode(cli_args)
    ext, mode_label = _compression_mode(mode)
    if ext is None:
        print("[Erreur] Choix invalide.")
        return 2

    batch_mode = _ask_batch_mode(cli_args, target_folders)
    if batch_mode is None:
        print("[Erreur] Choix invalide.")
        return 2

    output_input = _ask_compression_output(cli_args, batch_mode)
    engine = getattr(cli_args, "engine", "auto")
    verify_mode = getattr(cli_args, "verify", "quick")

    compress = _compress_separate_archives if batch_mode == "separate" else _compress_one_archive
    return compress(
        target_folders,
        mode,
        mode_label,
        ext,
        output_input,
        tools,
        requested_threads,
        quiet,
        exclude_folders,
        exclude_files,
        exclude_extensions,
        engine,
        verify_mode,
    )


def build_parser():
    parser = argparse.ArgumentParser(
        description="SudMedia Folder Compressor - compression/decompression multithread"
    )
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("-a", "--action", choices=["compress", "decompress"])
    actions.add_argument("-d", "--decompress", dest="action", action="store_const", const="decompress")
    parser.add_argument("-input", "--input", "--source", "-i", nargs="+")
    parser.add_argument("-mode", "--mode", "-m", choices=["1", "2", "3"])
    parser.add_argument("-output", "--output", "--destination", "-o")
    parser.add_argument(
        "-r",
        "--recursive",
        action="store_true",
        help="Rechercher les archives recursivement dans les sous-dossiers.",
    )
    parser.add_argument(
        "--no-subfolder",
        "--flat",
        action="store_true",
        help="Extraire directement dans la destination sans creer de sous-dossier par archive.",
    )
    parser.add_argument("--threads", default="auto")
    parser.add_argument("--engine", choices=["auto", "external", "python"], default="auto")
    parser.add_argument("--verify", choices=["none", "quick", "full"], default="quick")
    parser.add_argument(
        "--batch-archive",
        choices=["single", "separate"],
        help="Avec plusieurs dossiers a compresser : single = une seule archive, separate = une archive par dossier.",
    )
    parser.add_argument("--sevenzip")
    parser.add_argument("--xz")
    parser.add_argument("--diagnostic", action="store_true")
    parser.add_argument("--quiet", action="store_true")
    parser.add_argument(
        "--exclude-folder",
        "--exclude-dir",
        action="append",
        default=[],
        help="Dossier a exclure de l'archive, par nom ou chemin relatif. Repetable, virgules acceptees.",
    )
    parser.add_argument(
        "--exclude-file",
        action="append",
        default=[],
        help="Fichier a exclure de l'archive, par nom ou chemin relatif. Repetable, virgules acceptees.",
    )
    parser.add_argument(
        "--exclude-extension",
        "--exclude-ext",
        action="append",
        default=[],
        help="Extension a exclure de l'archive, avec ou sans point. Repetable, virgules acceptees.",
    )
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    action = args.action
    if action is None and args.input:
        input_paths = resolve_input_paths(args.input)
        input_path = input_paths[0] if input_paths else Path()
        if len(input_paths) == 1 and input_path.is_file():
            try:
                detect_archive_format(input_path)
                action = "decompress"
            except ValueError:
                action = "compress"
        else:
            action = "compress"
    elif action is None:
        print("\n1. Compresser un dossier")
        print("2. Decompresser une archive ou un dossier d'archives")
        action = {"1": "compress", "2": "decompress"}.get(
            input("\nVotre choix (1 ou 2) : ").strip()
        )
        if action is None:
            print("[Erreur] Choix invalide.")
            return 2
    return decompress_archive(args) if action == "decompress" else compress_folder(args)


if __name__ == "__main__":
    sys.exit(run_cli(main))

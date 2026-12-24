"""Traitement par lot avec progression et bilan."""

from concurrent.futures import ThreadPoolExecutor, as_completed

from .metrics import ProcessingStats
from .progress import Progress


def _iter_results(files, run, workers):
    """Produit ``(chemin, appel du résultat)`` dès qu'un fichier est terminé."""
    if workers <= 1:
        for index, path in enumerate(files):
            yield path, lambda index=index, path=path: run(path, index)
        return

    executor = ThreadPoolExecutor(max_workers=workers, thread_name_prefix="sudmedia-lot")
    try:
        futures = {
            executor.submit(run, path, index): path for index, path in enumerate(files)
        }
        for future in as_completed(futures):
            yield futures[future], future.result
    finally:
        # Sur interruption, les fichiers en attente sont abandonnés ; ceux en
        # cours se terminent pour ne laisser aucune écriture partielle.
        executor.shutdown(wait=True, cancel_futures=True)


def process_batch(
    files, process_file, *, label, success_status, interrupt_message,
    report_error=None, workers=1,
):
    """Appelle le traitement de chaque fichier et cumule ses résultats.

    Avec ``workers > 1``, ``process_file`` est appelé depuis plusieurs threads :
    il ne doit partager que ``reserved_paths`` (via ``reserve_output_path``) et
    ``progress``. Le bilan et ``report_error`` restent dans le thread appelant.
    """
    stats = ProcessingStats(len(files))
    reserved_paths = set()
    progress = Progress(len(files), label=label).start()

    def run(path, index):
        return process_file(path, index, reserved_paths=reserved_paths, progress=progress)

    results = _iter_results(files, run, min(workers, len(files)))
    try:
        for path, get_result in results:
            try:
                succeeded, original_size, final_size = get_result()
            except Exception as error:
                if report_error is None:
                    raise
                stats.add_error()
                progress.complete_file(item=path, status="Erreur")
                report_error(path, error)
                continue
            if succeeded is True:
                stats.add_success(original_size, final_size)
                status = success_status
            elif succeeded == "skipped":
                stats.add_skipped()
                status = "Ignoré"
            else:
                stats.add_error()
                status = "Erreur"
            progress.complete_file(item=path, status=status)
        progress.finish()
    except KeyboardInterrupt:
        results.close()
        progress.abort()
        print(interrupt_message)
    except BaseException:
        results.close()
        progress.abort()
        raise
    return stats

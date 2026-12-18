"""Traitement par lot avec progression et bilan."""

from .metrics import ProcessingStats
from .progress import Progress


def process_batch(
    files, process_file, *, label, success_status, interrupt_message, report_error=None
):
    """Appelle le traitement de chaque fichier et cumule ses résultats."""
    stats = ProcessingStats(len(files))
    reserved_paths = set()
    progress = Progress(len(files), label=label).start()
    try:
        for index, path in enumerate(files):
            try:
                succeeded, original_size, final_size = process_file(
                    path, index, reserved_paths=reserved_paths, progress=progress
                )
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
        progress.abort()
        print(interrupt_message)
    except BaseException:
        progress.abort()
        raise
    return stats

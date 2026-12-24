//! Affichage identique à celui de la version Python.

use std::io::{self, Write};
use std::path::Path;

use crate::scan::{FolderNode, Report, TopFile};

const MAX_ERRORS_SHOWN: usize = 20;

pub fn format_size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["O", "Ko", "Mo", "Go"] {
        if value < 1024.0 {
            return format!("{value:.2} {unit}");
        }
        value /= 1024.0;
    }
    format!("{value:.2} To")
}

pub fn title(out: &mut impl Write, text: &str) -> io::Result<()> {
    let line = "=".repeat(70);
    writeln!(out, "\n{line}\n{text}\n{line}")
}

fn write_children(
    out: &mut impl Write,
    node: &FolderNode,
    prefix: &str,
    depth: usize,
    max_depth: Option<usize>,
) -> io::Result<()> {
    if max_depth.is_some_and(|limit| depth >= limit) {
        return Ok(());
    }
    for (index, child) in node.children.iter().enumerate() {
        let is_last = index + 1 == node.children.len();
        let (connector, extension) = if is_last {
            ("└── ", "    ")
        } else {
            ("├── ", "│   ")
        };
        let name = child.path.file_name().unwrap_or_default().to_string_lossy();
        write!(
            out,
            "{prefix}{connector}{name}/ [{} | {} fichier(s) | {} dossier(s)",
            format_size(child.size),
            child.file_count,
            child.dir_count
        )?;
        if node.size > 0 {
            let percent = child.size as f64 / node.size as f64 * 100.0;
            write!(out, " | {percent:.1}% du parent")?;
        }
        writeln!(out, "]")?;
        write_children(
            out,
            child,
            &format!("{prefix}{extension}"),
            depth + 1,
            max_depth,
        )?;
    }
    Ok(())
}

fn write_top_files(
    out: &mut impl Write,
    files: &[TopFile],
    limit: usize,
    root: &Path,
) -> io::Result<()> {
    if limit == 0 {
        return Ok(());
    }
    title(out, &format!("🏋️ TOP {limit} DES FICHIERS LES PLUS LOURDS"))?;
    if files.is_empty() {
        return writeln!(out, "Aucun fichier trouvé.");
    }
    for (index, file) in files.iter().enumerate() {
        let relative = file.path.strip_prefix(root).unwrap_or(&file.path);
        writeln!(
            out,
            "{:>3}. {:>12}  {}",
            index + 1,
            format_size(file.size),
            relative.display()
        )?;
    }
    Ok(())
}

fn write_errors(out: &mut impl Write, errors: &[String]) -> io::Result<()> {
    if errors.is_empty() {
        return Ok(());
    }
    title(out, "⚠️  ÉLÉMENTS NON ANALYSÉS")?;
    for error in errors.iter().take(MAX_ERRORS_SHOWN) {
        writeln!(out, "- {error}")?;
    }
    if errors.len() > MAX_ERRORS_SHOWN {
        writeln!(
            out,
            "... et {} autre(s) erreur(s).",
            errors.len() - MAX_ERRORS_SHOWN
        )?;
    }
    Ok(())
}

pub fn write_report(
    out: &mut impl Write,
    report: &Report,
    max_depth: Option<usize>,
    top_limit: usize,
    elapsed: f64,
) -> io::Result<()> {
    let root = &report.root;
    title(out, "📊 ARBORESCENCE DES POIDS")?;
    writeln!(
        out,
        "{} [{} | {} fichier(s) | {} dossier(s)]",
        root.path.display(),
        format_size(root.size),
        root.file_count,
        root.dir_count
    )?;
    write_children(out, root, "", 0, max_depth)?;
    write_top_files(out, &report.top_files, top_limit, &root.path)?;
    write_errors(out, &report.errors)?;
    title(out, "✅ ANALYSE TERMINÉE")?;
    writeln!(out, "📂 Dossier analysé     : {}", root.path.display())?;
    writeln!(out, "📦 Taille totale       : {}", format_size(root.size))?;
    writeln!(out, "📄 Nombre de fichiers  : {}", root.file_count)?;
    writeln!(out, "📁 Nombre de dossiers  : {}", root.dir_count)?;
    writeln!(out, "⚠️  Erreurs rencontrées : {}", report.errors.len())?;
    writeln!(out, "⏱️  Temps écoulé        : {elapsed:.2} secondes")?;
    writeln!(out, "{}", "=".repeat(70))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::format_size;

    #[test]
    fn tailles_comme_en_python() {
        assert_eq!(format_size(0), "0.00 O");
        assert_eq!(format_size(1023), "1023.00 O");
        assert_eq!(format_size(1536), "1.50 Ko");
        assert_eq!(format_size(5 * 1024 * 1024), "5.00 Mo");
        assert_eq!(format_size(2048 * 1024_u64.pow(4)), "2048.00 To");
    }
}

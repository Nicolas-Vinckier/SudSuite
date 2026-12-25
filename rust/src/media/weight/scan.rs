//! Parcours du dossier : tailles cumulées, plus gros fichiers et erreurs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::thread;

use crate::core::interrupt::checkpoint;

/// Pile des threads de parcours : réservée, mais utilisée seulement au besoin.
/// Elle permet de descendre dans des arborescences très profondes.
pub const STACK_SIZE: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub struct FolderNode {
    pub path: PathBuf,
    pub size: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub children: Vec<FolderNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopFile {
    pub size: u64,
    pub path: PathBuf,
}

#[derive(Debug)]
pub struct Report {
    pub root: FolderNode,
    pub top_files: Vec<TopFile>,
    pub errors: Vec<String>,
}

/// Réglages et compteurs partagés par tous les threads.
struct Context<'a> {
    excluded: &'a [&'a str],
    top_limit: usize,
    files_seen: &'a AtomicU64,
    spare_threads: AtomicIsize,
}

/// Résultat propre à un sous-dossier, fusionné ensuite dans son parent.
struct Partial {
    node: FolderNode,
    top_files: Vec<TopFile>,
    errors: Vec<String>,
}

pub fn scan(
    root: &Path,
    excluded: &[&str],
    top_limit: usize,
    threads: usize,
    files_seen: &AtomicU64,
) -> Report {
    let context = Context {
        excluded,
        top_limit,
        files_seen,
        spare_threads: AtomicIsize::new(threads.saturating_sub(1) as isize),
    };
    let mut partial = scan_folder(root, &context);
    keep_largest(&mut partial.top_files, top_limit);
    Report {
        root: partial.node,
        top_files: partial.top_files,
        errors: partial.errors,
    }
}

fn describe_error(error: &io::Error, path: &Path, missing: &str) -> String {
    let path = path.display();
    match error.kind() {
        io::ErrorKind::PermissionDenied => format!("Accès refusé : {path}"),
        io::ErrorKind::NotFound => format!("{missing} pendant l'analyse : {path}"),
        _ => format!("Erreur système sur {path} : {error}"),
    }
}

/// Garde les `limit` plus gros fichiers ; à taille égale, l'ordre des chemins tranche.
fn keep_largest(files: &mut Vec<TopFile>, limit: usize) {
    files.sort_unstable_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    files.truncate(limit);
}

/// Réserve un thread ; le compteur est rendu aussitôt s'il n'en restait pas.
fn take_thread(context: &Context) -> bool {
    let available = context.spare_threads.fetch_sub(1, Ordering::AcqRel) > 0;
    if !available {
        context.spare_threads.fetch_add(1, Ordering::AcqRel);
    }
    available
}

fn scan_folder(path: &Path, context: &Context) -> Partial {
    checkpoint();
    let mut result = Partial {
        node: FolderNode {
            path: path.to_path_buf(),
            size: 0,
            file_count: 0,
            dir_count: 0,
            children: Vec::new(),
        },
        top_files: Vec::new(),
        errors: Vec::new(),
    };

    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) => {
            result
                .errors
                .push(describe_error(&error, path, "Dossier introuvable"));
            return result;
        }
    };

    let mut folders = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                result
                    .errors
                    .push(describe_error(&error, path, "Dossier introuvable"));
                break;
            }
        };
        let name = entry.file_name();
        if context.excluded.iter().any(|excluded| name == *excluded) {
            continue;
        }
        // Sous Windows, ces informations viennent du parcours lui-même :
        // aucun accès disque supplémentaire par fichier.
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                result
                    .errors
                    .push(describe_error(&error, &entry.path(), "Introuvable"));
                continue;
            }
        };
        // Les liens (et jonctions Windows) sont ignorés : pas de boucle infinie.
        if metadata.is_dir() {
            folders.push(entry.path());
        } else if metadata.is_file() {
            let size = metadata.len();
            result.node.size += size;
            result.node.file_count += 1;
            context.files_seen.fetch_add(1, Ordering::Relaxed);
            if context.top_limit > 0 {
                result.top_files.push(TopFile {
                    size,
                    path: entry.path(),
                });
                if result.top_files.len() >= context.top_limit.saturating_mul(2).max(1024) {
                    keep_largest(&mut result.top_files, context.top_limit);
                }
            }
        }
    }

    scan_children(&folders, context, &mut result);
    // Tri stable : à taille égale, l'ordre du système de fichiers est conservé.
    result
        .node
        .children
        .sort_by_key(|child| std::cmp::Reverse(child.size));
    result
}

/// Analyse les sous-dossiers, dans un autre thread tant qu'il en reste de libres.
fn scan_children(folders: &[PathBuf], context: &Context, parent: &mut Partial) {
    thread::scope(|scope| {
        let mut pending = Vec::with_capacity(folders.len());
        for (index, folder) in folders.iter().enumerate() {
            // Le dernier dossier reste ici : ce thread n'attend pas sans rien faire.
            let is_last = index + 1 == folders.len();
            if !is_last && take_thread(context) {
                let spawned =
                    thread::Builder::new()
                        .stack_size(STACK_SIZE)
                        .spawn_scoped(scope, || {
                            let partial = scan_folder(folder, context);
                            context.spare_threads.fetch_add(1, Ordering::AcqRel);
                            partial
                        });
                match spawned {
                    Ok(handle) => pending.push(Err(handle)),
                    Err(_) => {
                        context.spare_threads.fetch_add(1, Ordering::AcqRel);
                        pending.push(Ok(scan_folder(folder, context)));
                    }
                }
            } else {
                pending.push(Ok(scan_folder(folder, context)));
            }
        }

        for child in pending {
            let mut child = match child {
                Ok(partial) => partial,
                Err(handle) => handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            };
            parent.node.size += child.node.size;
            parent.node.file_count += child.node.file_count;
            parent.node.dir_count += 1 + child.node.dir_count;
            parent.node.children.push(child.node);
            parent.errors.append(&mut child.errors);
            parent.top_files.append(&mut child.top_files);
        }
    });
    if context.top_limit > 0 {
        keep_largest(&mut parent.top_files, context.top_limit);
    }
}

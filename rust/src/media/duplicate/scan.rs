//! Recherche des doublons. Rien n'est modifié ici.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use crate::core::files::{collect_files, modified_ns, sha256_file};
use crate::core::parallel::{self, FILE_WORKERS};
use crate::media::image::{self, hash::difference_hash};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub size: u64,
    pub modified_ns: i64,
}

#[derive(Debug)]
pub struct Group {
    /// Pour les doublons exacts, le premier fichier (le plus ancien) est conservé.
    pub files: Vec<Candidate>,
    /// Écart visuel maximal ; `None` pour des doublons exacts.
    pub distance: Option<u32>,
}

impl Group {
    pub fn recoverable_bytes(&self) -> u64 {
        self.files.iter().skip(1).map(|file| file.size).sum()
    }
}

pub struct Report {
    pub scanned_files: usize,
    pub exact_groups: Vec<Group>,
    pub similar_groups: Vec<Group>,
    pub errors: Vec<String>,
}

pub fn candidate(path: &Path) -> io::Result<Candidate> {
    let metadata = fs::metadata(path)?;
    Ok(Candidate {
        path: path.to_path_buf(),
        size: metadata.len(),
        modified_ns: modified_ns(&metadata)?,
    })
}

/// Regroupe par clé en gardant l'ordre de première apparition.
fn group_by<K: std::hash::Hash + Eq, T>(items: impl IntoIterator<Item = (K, T)>) -> Vec<Vec<T>> {
    let mut positions = HashMap::new();
    let mut groups: Vec<Vec<T>> = Vec::new();
    for (key, item) in items {
        let position = *positions.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[position].push(item);
    }
    groups
}

/// Sépare les réussites des erreurs, notées avec le chemin concerné.
fn successes<T>(
    files: &[PathBuf],
    results: Vec<io::Result<T>>,
    errors: &mut Vec<String>,
) -> Vec<T> {
    let mut values = Vec::new();
    for (path, result) in files.iter().zip(results) {
        match result {
            Ok(value) => values.push(value),
            Err(error) => errors.push(format!("{} : {error}", path.display())),
        }
    }
    values
}

fn exact_groups(files: &[PathBuf], errors: &mut Vec<String>) -> Vec<Group> {
    let sizes = files.iter().map(|path| candidate(path)).collect();
    let candidates = successes(files, sizes, errors);
    // Une taille unique suffit à écarter un fichier sans le lire.
    let same_size: Vec<PathBuf> =
        group_by(candidates.into_iter().map(|file| (file.size, file.path)))
            .into_iter()
            .filter(|group| group.len() > 1)
            .flatten()
            .collect();
    let hashes = parallel::map(&same_size, FILE_WORKERS, |path| {
        let hash = sha256_file(path)?;
        Ok((hash, candidate(path)?))
    });
    let mut groups: Vec<Group> = group_by(successes(&same_size, hashes, errors))
        .into_iter()
        .filter(|files| files.len() > 1)
        .map(|mut files| {
            files.sort_by_cached_key(|file| {
                (file.modified_ns, file.path.to_string_lossy().to_lowercase())
            });
            Group {
                files,
                distance: None,
            }
        })
        .collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group.recoverable_bytes()));
    groups
}

fn visual_hash(path: &Path) -> io::Result<u64> {
    // Un fichier corrompu ne doit pas interrompre toute l'analyse.
    catch_unwind(AssertUnwindSafe(|| image::open(path).map(difference_hash)))
        .unwrap_or_else(|_| Err(io::Error::other("image illisible")))
}

fn find(parents: &mut [usize], mut index: usize) -> usize {
    while parents[index] != index {
        parents[index] = parents[parents[index]];
        index = parents[index];
    }
    index
}

/// Réunit les images proches de proche en proche, dans l'ordre du parcours.
fn group_similar(images: Vec<(u64, Candidate)>, threshold: u32) -> Vec<Group> {
    let hashes: Vec<u64> = images.iter().map(|(hash, _)| *hash).collect();
    let mut parents: Vec<usize> = (0..hashes.len()).collect();
    // Comparer deux empreintes coûte une instruction : inutile d'indexer.
    for (index, hash) in hashes.iter().enumerate() {
        for (previous, other) in hashes[..index].iter().enumerate() {
            if (hash ^ other).count_ones() <= threshold {
                let (first, second) = (find(&mut parents, index), find(&mut parents, previous));
                parents[second] = first;
            }
        }
    }
    let members: Vec<_> = images
        .into_iter()
        .enumerate()
        .map(|(index, image)| (find(&mut parents, index), image))
        .collect();
    let mut groups: Vec<Group> = group_by(members)
        .into_iter()
        .filter(|images| images.len() > 1)
        .map(|images| {
            let distance = images
                .iter()
                .enumerate()
                .flat_map(|(index, (first, _))| {
                    images[index + 1..]
                        .iter()
                        .map(move |(second, _)| (first ^ second).count_ones())
                })
                .max();
            Group {
                files: images.into_iter().map(|(_, file)| file).collect(),
                distance,
            }
        })
        .collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group.files.len()));
    groups
}

/// Analyse une sélection ; `similarity` est l'écart visuel maximal recherché.
pub fn scan_duplicates(paths: &[PathBuf], similarity: Option<u32>) -> Report {
    let files = collect_files(paths);
    let mut errors = Vec::new();
    let exact_groups = exact_groups(&files, &mut errors);
    let similar_groups = match similarity {
        None => Vec::new(),
        Some(threshold) => {
            let redundant: HashSet<&PathBuf> = exact_groups
                .iter()
                .flat_map(|group| group.files.iter().skip(1))
                .map(|file| &file.path)
                .collect();
            let images: Vec<PathBuf> = files
                .iter()
                .filter(|path| {
                    image::IMAGE_EXTENSIONS.contains(&image::extension(path).as_str())
                        && !redundant.contains(path)
                })
                .cloned()
                .collect();
            let hashes = parallel::map(&images, image::workers(&images), |path| {
                Ok((visual_hash(path)?, candidate(path)?))
            });
            group_similar(successes(&images, hashes, &mut errors), threshold)
        }
    };
    Report {
        scanned_files: files.len(),
        exact_groups,
        similar_groups,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_reunies_de_proche_en_proche() {
        let images = [0b0000, 0xffff_0000, 0b0011, 0b1111, 0xffff_0001]
            .into_iter()
            .enumerate()
            .map(|(index, hash)| {
                let path = PathBuf::from(index.to_string());
                (
                    hash,
                    Candidate {
                        path,
                        size: 1,
                        modified_ns: 0,
                    },
                )
            })
            .collect();
        let groups = group_similar(images, 2);
        let names = |group: &Group| -> Vec<String> {
            group
                .files
                .iter()
                .map(|file| file.path.display().to_string())
                .collect()
        };
        assert_eq!(names(&groups[0]), ["0", "2", "3"]);
        assert_eq!(groups[0].distance, Some(4));
        assert_eq!(names(&groups[1]), ["1", "4"]);
        assert_eq!(groups[1].distance, Some(1));
    }
}

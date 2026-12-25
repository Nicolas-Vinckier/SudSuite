//! Primitives sûres pour manipuler des fichiers.

use std::collections::HashSet;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local};
use serde_json::Value;
use sha2::{Digest, Sha256};

const IGNORED_DIRECTORIES: [&str; 10] = [
    ".git",
    ".idea",
    ".next",
    ".venv",
    ".vscode",
    "__pycache__",
    "build",
    "dist",
    "node_modules",
    "venv",
];

/// Retire les espaces et la paire de guillemets d'un chemin glissé-déposé.
pub fn clean_input_path(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.to_string();
        }
    }
    value.to_string()
}

/// Sépare plusieurs chemins glissés-déposés, entre guillemets s'ils ont des espaces.
pub fn split_paths(value: &str) -> Vec<String> {
    let value = value.trim();
    if expand_user(&clean_input_path(value)).exists() {
        return vec![clean_input_path(value)];
    }
    let mut paths = vec![String::new()];
    let mut quote = None;
    for character in value.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character.is_whitespace() => paths.push(String::new()),
            _ => paths.last_mut().unwrap().push(character),
        }
    }
    paths.retain(|path| !path.is_empty());
    paths
}

/// Dossier temporaire, supprimé avec son contenu quoi qu'il arrive.
pub struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    pub fn new(parent: &Path) -> io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        loop {
            let count = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".sudsuite_{}_{count}", std::process::id()));
            match fs::create_dir(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result.map(|()| TemporaryFolder(path)),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn expand_user(path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path,
    }
}

/// Retire le préfixe `\\?\` ajouté par Windows aux chemins canoniques.
fn without_verbatim(path: &Path) -> PathBuf {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.to_path_buf();
    };
    let mut base = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => std::ffi::OsString::from(format!("{}:", letter as char)),
        Prefix::VerbatimUNC(server, share) => {
            let mut base = std::ffi::OsString::from(r"\\");
            base.push(server);
            base.push(r"\");
            base.push(share);
            base
        }
        _ => return path.to_path_buf(),
    };
    base.push(r"\");
    PathBuf::from(base).join(
        components
            .filter(|component| !matches!(component, Component::RootDir))
            .collect::<PathBuf>(),
    )
}

/// Chemin absolu sans lien symbolique ; la partie qui n'existe pas est gardée telle quelle.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        if let Ok(real) = fs::canonicalize(ancestor) {
            let rest = absolute.strip_prefix(ancestor).unwrap_or(Path::new(""));
            let real = without_verbatim(&real);
            return Ok(if rest.as_os_str().is_empty() {
                real
            } else {
                real.join(rest)
            });
        }
    }
    Ok(absolute)
}

/// Indique si deux chemins sont identiques ou imbriqués l'un dans l'autre.
pub fn paths_overlap(first: &Path, second: &Path) -> io::Result<bool> {
    let normalize = |path| -> io::Result<PathBuf> {
        let path = resolve(path)?;
        Ok(if cfg!(windows) {
            PathBuf::from(path.to_string_lossy().to_lowercase())
        } else {
            path
        })
    };
    let (first, second) = (normalize(first)?, normalize(second)?);
    Ok(first.starts_with(&second) || second.starts_with(&first))
}

/// Dossier technique ou caché, ignoré par les outils.
pub fn is_ignored_directory(name: &str) -> bool {
    IGNORED_DIRECTORIES.contains(&name) || name.starts_with('.') || name.starts_with("__")
}

/// Retourne les fichiers uniques d'une sélection, dans le même ordre que Python.
///
/// Les dossiers techniques ou cachés et les liens vers des dossiers sont ignorés.
/// Un fichier atteint par plusieurs chemins n'apparaît qu'une fois.
pub fn collect_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn add(
        path: PathBuf,
        identity: PathBuf,
        seen: &mut HashSet<PathBuf>,
        files: &mut Vec<PathBuf>,
    ) {
        if seen.insert(identity) {
            files.push(path);
        }
    }

    /// `real` est le chemin sans lien de `folder` : ses fichiers ordinaires
    /// sont ainsi identifiés sans accès disque supplémentaire.
    fn visit(folder: &Path, real: &Path, seen: &mut HashSet<PathBuf>, files: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        let mut folders = Vec::new();
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            if kind.is_dir() {
                if !is_ignored_directory(&name.to_string_lossy()) {
                    folders.push(name);
                }
            } else if !(kind.is_symlink() && entry.path().is_dir()) {
                names.push((name, kind.is_symlink()));
            }
        }
        names.sort();
        folders.sort();
        for (name, is_link) in names {
            let path = folder.join(&name);
            let identity = if is_link {
                resolve(&path).unwrap_or_else(|_| path.clone())
            } else {
                real.join(&name)
            };
            add(path, identity, seen, files);
        }
        for name in folders {
            visit(&folder.join(&name), &real.join(&name), seen, files);
        }
    }

    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for path in paths {
        let real = resolve(path).unwrap_or_else(|_| path.clone());
        if path.is_file() {
            add(path.clone(), real, &mut seen, &mut files);
        } else {
            visit(path, &real, &mut seen, &mut files);
        }
    }
    files
}

/// `nom.ext` devient `nom_2.ext`.
fn numbered(path: &Path, index: usize) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    path.with_file_name(format!("{stem}_{index}{extension}"))
}

/// Trouve un nom disponible (`nom_2.ext`, `nom_3.ext`...) sans rien écraser.
pub fn unique_path(path: &Path) -> PathBuf {
    Names::default().reserve_free(path)
}

/// Noms de sortie déjà attribués pendant ce lot.
#[derive(Default)]
pub struct Names(Mutex<HashSet<String>>);

impl Names {
    /// Réserve un nom unique dans le lot, qu'il existe déjà ou non sur le disque.
    pub fn reserve(&self, path: &Path) -> PathBuf {
        self.find(path, |_| true)
    }

    /// Réserve un nom absent du lot et du disque.
    pub fn reserve_free(&self, path: &Path) -> PathBuf {
        self.find(path, |path| path.symlink_metadata().is_err())
    }

    fn find(&self, path: &Path, accept: impl Fn(&Path) -> bool) -> PathBuf {
        let mut used = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut candidate = path.to_path_buf();
        let mut index = 2;
        // Le nom est réservé sans tenir compte de la casse, comme sous Windows.
        while !accept(&candidate) || !used.insert(candidate.to_string_lossy().to_lowercase()) {
            candidate = numbered(path, index);
            index += 1;
        }
        candidate
    }
}

/// Copie un fichier avec sa date de modification.
pub fn copy_with_date(source: &Path, target: &Path) -> io::Result<()> {
    let copied = fs::copy(source, target)?;
    let metadata = fs::metadata(source)?;
    if copied != metadata.len() {
        return Err(io::Error::other("source modifiée pendant la copie"));
    }
    // Windows conserve déjà la date de modification pendant la copie.
    if cfg!(not(windows)) {
        let file = OpenOptions::new().write(true).open(target)?;
        file.set_modified(metadata.modified()?)?;
    }
    Ok(())
}

/// Cause d'un échec, en clair pour les erreurs les plus courantes de Windows.
pub fn reason(error: &io::Error) -> String {
    let text = match error.raw_os_error() {
        Some(32 | 33) if cfg!(windows) => "Ouvert dans un autre logiciel, à fermer.",
        Some(39 | 112) if cfg!(windows) => "Le disque de destination est plein.",
        Some(5) if cfg!(windows) => "Windows refuse l'accès à ce fichier.",
        _ => return error.to_string(),
    };
    text.into()
}

/// Copie vers un nouveau fichier : jamais de copie partielle ni d'écrasement.
pub fn copy_new(source: &Path, target: &Path) -> io::Result<()> {
    let mut name = std::ffi::OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = target.with_file_name(name);
    let copy = || {
        copy_with_date(source, &temporary)?;
        if target.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&temporary, target)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Déplace un fichier, par copie puis suppression si le disque est différent.
pub fn move_file(source: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(source, target) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_then_remove(source, target)
        }
        result => result,
    }
}

fn copy_then_remove(source: &Path, target: &Path) -> io::Result<()> {
    let copy = || {
        fs::copy(source, target)?;
        let modified = fs::metadata(source)?.modified()?;
        let file = OpenOptions::new().write(true).open(target)?;
        file.set_modified(modified)?;
        file.sync_all()?;
        // L'original n'est supprimé qu'après relecture de la copie.
        if sha256_file(source)? != sha256_file(target)? {
            return Err(io::Error::other("la copie diffère de l'original"));
        }
        fs::remove_file(source)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(target);
    })
}

/// Date ISO 8601 au format de `datetime.isoformat()` de Python.
pub fn iso_timestamp(date: &DateTime<Local>) -> String {
    date.format("%Y-%m-%dT%H:%M:%S%.6f%:z").to_string()
}

/// Empreinte SHA-256 calculée en flux, sans charger le fichier en mémoire.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        super::interrupt::checkpoint();
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => digest.update(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

pub fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Date de modification en nanosecondes depuis 1970 (négative avant).
pub fn modified_ns(metadata: &fs::Metadata) -> io::Result<i64> {
    let modified = metadata.modified()?;
    Ok(match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i64,
        Err(before) => -(before.duration().as_nanos() as i64),
    })
}

/// Écrit dans un fichier temporaire voisin, puis remplace la destination d'un coup.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    atomic_write_with(path, |file| file.write_all(data))
}

/// Comme `atomic_write`, pour un contenu produit au fur et à mesure.
pub fn atomic_write_with<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::path::absolute(path)?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
    };
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = write(&mut file).and_then(|()| Ok(file.sync_all()?));
    drop(file);
    written
        .and_then(|()| Ok(fs::rename(&temporary, &path)?))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

/// Écrit un JSON indenté aux clés triées, au même format que la version Python.
pub fn atomic_write_json(path: &Path, value: &Value) -> io::Result<()> {
    let mut data = serde_json::to_vec_pretty(value)?;
    data.push(b'\n');
    atomic_write(path, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nettoyage_des_chemins() {
        assert_eq!(clean_input_path("  \"C:\\x y\" "), "C:\\x y");
        assert_eq!(clean_input_path("'a'"), "a");
        assert_eq!(clean_input_path("l'eau"), "l'eau");
        assert_eq!(clean_input_path("\""), "\"");
    }

    #[test]
    fn ecriture_atomique_et_empreinte() {
        let folder = env::temp_dir().join(format!("sudsuite_files_{}", std::process::id()));
        let path = folder.join("a").join("test.txt");
        atomic_write(&path, b"ancien").unwrap();
        atomic_write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // Un dossier ne peut pas être remplacé, et aucun temporaire ne reste.
        assert!(atomic_write(&folder.join("a"), b"x").is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(
            resolve(&path).unwrap(),
            resolve(&folder).unwrap().join("a").join("test.txt")
        );
        assert!(!resolve(&folder.join("absent"))
            .unwrap()
            .to_string_lossy()
            .contains('?'));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn noms_libres_et_deplacement_par_copie() {
        let folder = env::temp_dir().join(format!("sudsuite_move_{}", std::process::id()));
        let source = folder.join("a.txt");
        atomic_write(&source, b"abc").unwrap();
        let old = UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let file = OpenOptions::new().write(true).open(&source).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        let target = unique_path(&source);
        assert_eq!(target, folder.join("a_2.txt"));
        copy_then_remove(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), old);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn copie_sans_ecrasement_et_dossiers_imbriques() {
        let folder = env::temp_dir().join(format!("sudsuite_copy_{}", std::process::id()));
        let (source, target) = (folder.join("a"), folder.join("b"));
        atomic_write(&source, b"abc").unwrap();
        copy_new(&source, &target).unwrap();
        fs::write(&source, "nouveau").unwrap();
        assert!(copy_new(&source, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        let overlap = |first: &str, second: &str| {
            paths_overlap(&folder.join(first), &folder.join(second)).unwrap()
        };
        assert!(overlap("x", "x") && overlap("x", "x/y") && overlap("x/y/z", "x"));
        assert!(overlap("x", "z/../x/y"));
        assert!(!overlap("x", "xy") && !overlap("x/a", "x/b"));
        assert_eq!(overlap("Photos", "photos/tri"), cfg!(windows));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn meme_fichier_par_plusieurs_chemins() {
        let folder = env::temp_dir().join(format!("sudsuite_collect_{}", std::process::id()));
        atomic_write(&folder.join("sous").join("a.txt"), b"abc").unwrap();
        let selection = [
            folder.clone(),
            folder.join("sous"),
            folder.join("sous").join("..").join("sous").join("a.txt"),
        ];
        assert_eq!(collect_files(&selection).len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn noms_uniques_entre_threads() {
        let folder = std::env::temp_dir().join(format!("sudsuite_noms_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.png"), "").unwrap();
        fs::write(folder.join("a_3.png"), "").unwrap();
        let names = Names::default();
        let items: Vec<usize> = (0..40).collect();
        let paths = crate::core::parallel::map(&items, 8, |index| {
            names.reserve_free(&folder.join(if index % 2 == 0 { "a.png" } else { "A.png" }))
        });
        let unique: HashSet<_> = paths
            .iter()
            .map(|path| path.to_string_lossy().to_lowercase())
            .collect();
        assert_eq!(unique.len(), 40);
        assert!(paths.iter().all(|path| !path.exists()));
        let names = Names::default();
        assert_eq!(names.reserve(&folder.join("a.png")), folder.join("a.png"));
        assert_eq!(names.reserve(&folder.join("a.png")), folder.join("a_2.png"));
        fs::remove_dir_all(folder).unwrap();
    }
}

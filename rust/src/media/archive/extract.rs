//! Extraction sûre : les fichiers sont préparés à part puis fusionnés sans écrasement.

use std::fs::{self, File, FileTimes};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Local, NaiveDate, TimeZone};
use liblzma::bufread::XzDecoder;
use liblzma::stream::MtStreamBuilder;
use zip::ZipArchive;

use crate::core::files::{sha256_file, unique_path, TemporaryFolder};
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::progress::ByteProgress;

const BUFFER: usize = 1024 * 1024;
const SMALL_FILE: u64 = 1024 * 1024;
/// Au-delà, liblzma décompresse avec moins de threads.
const XZ_MEMORY: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarXz,
}

pub fn detect(path: &Path) -> Option<Format> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        Some(Format::Zip)
    } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        Some(Format::TarXz)
    } else {
        None
    }
}

/// Nom du dossier d'origine, sans l'extension ni la date ajoutée à la compression.
pub fn base_name(archive: &Path) -> String {
    let name = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let length = if name.to_lowercase().ends_with(".tar.xz") {
        7
    } else {
        4
    };
    let name = &name[..name.len() - length];
    let marker = "_archive";
    let position = name.to_ascii_lowercase().rfind(marker);
    let name = match position {
        Some(position) if is_date_suffix(&name[position + marker.len()..]) => &name[..position],
        _ => name,
    };
    // Windows refuse un dossier terminé par un point ou une espace.
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "Archive_decompressee"
    } else {
        name
    }
    .to_string()
}

/// Vide, ou `_AAAAMMJJ_HHMMSS`.
fn is_date_suffix(text: &str) -> bool {
    let shape: String = text
        .chars()
        .map(|character| {
            if character.is_ascii_digit() {
                '0'
            } else {
                character
            }
        })
        .collect();
    shape.is_empty() || shape == "_00000000_000000"
}

pub fn zip_error(error: zip::result::ZipError) -> io::Error {
    match error {
        zip::result::ZipError::Io(error) => error,
        zip::result::ZipError::UnsupportedArchive(zip::result::ZipError::PASSWORD_REQUIRED) => {
            io::Error::other("Archive protégée par un mot de passe, non prise en charge.")
        }
        error => io::Error::other(format!("Archive ZIP invalide : {error}")),
    }
}

/// Chemin d'une entrée ; refuse tout ce qui sortirait du dossier d'extraction.
fn safe_path(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let refused = || io::Error::other(format!("Chemin dangereux refusé dans l'archive : {name}"));
    let mut path = folder.to_path_buf();
    if name.starts_with(['/', '\\']) {
        return Err(refused());
    }
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(refused()),
            _ if part.contains('\0') || (cfg!(windows) && part.contains(':')) => {
                return Err(refused());
            }
            _ => path.push(part),
        }
    }
    Ok(path)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub already_extracted: bool,
    pub created: usize,
    pub identical: usize,
    pub renamed: usize,
    pub size: u64,
}

impl Outcome {
    pub fn add(&mut self, other: &Outcome) {
        self.created += other.created;
        self.identical += other.identical;
        self.renamed += other.renamed;
        self.size += other.size;
    }
}

/// Extrait `archive` dans `target`, en préparant les fichiers sous `root`.
pub fn extract(
    archive: &Path,
    root: &Path,
    target: &Path,
    workers: usize,
    show: bool,
) -> io::Result<Outcome> {
    let format = detect(archive).ok_or_else(|| io::Error::other("Format non pris en charge."))?;
    let staging = TemporaryFolder::new(root)?;
    match format {
        Format::Zip => {
            let members = inspect_zip(archive, target)?;
            if is_already_extracted(&members, workers) {
                return Ok(Outcome {
                    already_extracted: true,
                    ..Outcome::default()
                });
            }
            extract_zip(archive, staging.path(), &members, workers, show)?;
        }
        Format::TarXz => extract_tar(archive, staging.path(), workers, show)?,
    }
    let mut outcome = Outcome::default();
    merge(staging.path(), target, &mut outcome)?;
    Ok(outcome)
}

struct Member {
    index: usize,
    /// Emplacement définitif du fichier.
    target: PathBuf,
    size: u64,
    crc: u32,
}

fn open_zip(path: &Path) -> io::Result<ZipArchive<BufReader<File>>> {
    ZipArchive::new(BufReader::new(File::open(path)?)).map_err(zip_error)
}

/// Contrôle toutes les entrées avant d'écrire quoi que ce soit.
fn inspect_zip(path: &Path, target: &Path) -> io::Result<Vec<Member>> {
    let mut archive = open_zip(path)?;
    let mut members = Vec::new();
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index).map_err(zip_error)?;
        let name = file.name().map_err(zip_error)?.into_owned();
        let path = safe_path(target, &name)?;
        if file.is_symlink() {
            return Err(io::Error::other(format!(
                "Lien refusé par sécurité : {name}"
            )));
        }
        if !file.is_dir() {
            members.push(Member {
                index,
                target: path,
                size: file.size(),
                crc: file.crc32(),
            });
        }
    }
    Ok(members)
}

fn is_already_extracted(members: &[Member], workers: usize) -> bool {
    let same_size = |member: &Member| {
        fs::metadata(&member.target).is_ok_and(|data| data.is_file() && data.len() == member.size)
    };
    let same_content = |member: &Member| -> io::Result<bool> {
        let mut digest = crc32fast::Hasher::new();
        let mut file = File::open(&member.target)?;
        let mut buffer = vec![0; BUFFER];
        loop {
            match file.read(&mut buffer)? {
                0 => return Ok(digest.finalize() == member.crc),
                count => digest.update(&buffer[..count]),
            }
        }
    };
    !members.is_empty()
        && members.iter().all(same_size)
        && parallel::map(members, workers, |member| {
            same_content(member).unwrap_or(false)
        })
        .into_iter()
        .all(|identical| identical)
}

/// Écrit un fichier extrait avec sa date ; deux entrées de même nom sont gardées.
fn write_file(target: &Path, mut content: impl Read, date: Option<SystemTime>) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut path = target.to_path_buf();
    let mut output = loop {
        match File::create_new(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                path = unique_path(target)
            }
            output => break output?,
        }
    };
    let mut buffer = vec![0; 128 * 1024];
    loop {
        match content.read(&mut buffer)? {
            0 => break,
            count => output.write_all(&buffer[..count])?,
        }
    }
    if let Some(date) = date {
        let _ = output.set_times(FileTimes::new().set_modified(date));
    }
    Ok(())
}

fn extract_zip(
    path: &Path,
    staging: &Path,
    members: &[Member],
    workers: usize,
    show: bool,
) -> io::Result<()> {
    let total = members.iter().map(|member| member.size).sum();
    let progress = ByteProgress::new("Décompression", total, show);
    let results = parallel::map_with(
        members,
        workers,
        || open_zip(path),
        |archive, member| {
            if interrupt::requested() {
                return Err(io::Error::other("Opération interrompue."));
            }
            let archive = archive
                .as_mut()
                .map_err(|error| io::Error::other(error.to_string()))?;
            let file = archive.by_index(member.index).map_err(zip_error)?;
            let name = file.name().map_err(zip_error)?.into_owned();
            let date = file.last_modified().and_then(system_date);
            set_mode(&safe_path(staging, &name)?, file.unix_mode(), |target| {
                write_file(target, progress.track(file), date)
            })
            .map_err(|error| io::Error::other(format!("{name} : {error}")))
        },
    );
    results.into_iter().collect()
}

/// Date locale d'une entrée ZIP.
fn system_date(date: zip::DateTime) -> Option<SystemTime> {
    let (month, day) = (date.month().into(), date.day().into());
    let naive = NaiveDate::from_ymd_opt(date.year().into(), month, day)?.and_hms_opt(
        date.hour().into(),
        date.minute().into(),
        date.second().into(),
    )?;
    Some(Local.from_local_datetime(&naive).earliest()?.into())
}

/// Écrit le fichier puis applique ses droits (sans effet sous Windows).
fn set_mode(
    target: &Path,
    mode: Option<u32>,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write(target)?;
    #[cfg(unix)]
    if let Some(mode) = mode.map(|mode| mode & 0o777).filter(|mode| *mode != 0) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(target, fs::Permissions::from_mode(mode | 0o600));
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// Ouvre une archive TAR.XZ, décompressée sur plusieurs threads si possible.
pub fn open_tar(path: &Path, workers: usize) -> io::Result<tar::Archive<XzReader>> {
    let input = BufReader::with_capacity(BUFFER, File::open(path)?);
    Ok(tar::Archive::new(XzReader {
        decoder: Some(decoder(input, workers)?),
        workers,
    }))
}

fn decoder(input: BufReader<File>, workers: usize) -> io::Result<XzDecoder<BufReader<File>>> {
    let stream = MtStreamBuilder::new()
        .threads(workers as u32)
        .memlimit_threading(XZ_MEMORY)
        .memlimit_stop(u64::MAX)
        .decoder()?;
    Ok(XzDecoder::new_stream(input, stream))
}

/// Lit à la suite tous les flux XZ d'un fichier, comme la commande `xz`.
pub struct XzReader {
    decoder: Option<XzDecoder<BufReader<File>>>,
    workers: usize,
}

impl Read for XzReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while let Some(decoder) = &mut self.decoder {
            let count = decoder.read(buffer)?;
            if count > 0 || buffer.is_empty() {
                return Ok(count);
            }
            let Some(decoder) = self.decoder.take() else {
                break;
            };
            let mut input = decoder.into_inner();
            // Des zéros peuvent séparer les flux.
            loop {
                let data = input.fill_buf()?;
                let zeros = data.iter().take_while(|byte| **byte == 0).count();
                let done = zeros < data.len() || data.is_empty();
                input.consume(zeros);
                if done {
                    break;
                }
            }
            if !input.fill_buf()?.is_empty() {
                self.decoder = Some(self::decoder(input, self.workers)?);
            }
        }
        Ok(0)
    }
}

/// Petit fichier lu en mémoire, à écrire par un autre thread.
struct Pending {
    name: String,
    target: PathBuf,
    data: Vec<u8>,
    mode: Option<u32>,
    date: Option<SystemTime>,
}

fn extract_tar(path: &Path, staging: &Path, workers: usize, show: bool) -> io::Result<()> {
    if show {
        println!("[Décompression] Extraction du TAR.XZ...");
    }
    let failure: Mutex<Option<io::Error>> = Mutex::new(None);
    let (sender, receiver) = mpsc::sync_channel::<Pending>(64);
    let receiver = Mutex::new(receiver);
    // Le flux se lit dans l'ordre, mais fermer un fichier est lent sous Windows.
    let result = thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let next = receiver.lock().map(|receiver| receiver.recv());
                let Ok(Ok(file)) = next else {
                    return;
                };
                let written = set_mode(&file.target, file.mode, |target| {
                    write_file(target, &*file.data, file.date)
                });
                if let (Err(error), Ok(mut failure)) = (written, failure.lock()) {
                    failure.get_or_insert(io::Error::other(format!("{} : {error}", file.name)));
                }
            });
        }
        read_tar(path, staging, workers, sender)
    });
    match failure.into_inner() {
        Ok(Some(error)) => Err(error),
        _ => result,
    }
}

fn read_tar(
    path: &Path,
    staging: &Path,
    workers: usize,
    sender: mpsc::SyncSender<Pending>,
) -> io::Result<()> {
    let progress = ByteProgress::new("Décompression", 0, false);
    let mut archive = open_tar(path, workers)?;
    for entry in archive.entries()? {
        let mut entry = entry
            .map_err(|error| io::Error::other(format!("Archive TAR.XZ invalide : {error}")))?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let target = safe_path(staging, &name)?;
        let header = entry.header();
        let kind = header.entry_type();
        if kind.is_dir() {
            fs::create_dir_all(target)?;
            continue;
        }
        if !kind.is_file() && !kind.is_contiguous() {
            return Err(io::Error::other(format!(
                "Lien ou entrée spéciale refusée : {name}"
            )));
        }
        let date = header
            .mtime()
            .ok()
            .map(|time| UNIX_EPOCH + Duration::from_secs(time));
        let mode = header.mode().ok();
        let size = entry.size();
        let context = |error| io::Error::other(format!("{name} : {error}"));
        if size <= SMALL_FILE {
            let mut data = Vec::with_capacity(size as usize);
            progress
                .track(&mut entry)
                .read_to_end(&mut data)
                .map_err(context)?;
            let file = Pending {
                name,
                target,
                data,
                mode,
                date,
            };
            sender
                .send(file)
                .map_err(|_| io::Error::other("arrêt inattendu"))?;
        } else {
            set_mode(&target, mode, |target| {
                write_file(target, progress.track(entry), date)
            })
            .map_err(context)?;
        }
    }
    // Une archive tronquée juste après le dernier fichier doit aussi être refusée.
    io::copy(&mut archive.into_inner(), &mut io::sink())?;
    Ok(())
}

/// Déplace les fichiers préparés : un fichier identique est ignoré, un fichier
/// différent de même nom est gardé à côté sous un autre nom.
fn merge(staging: &Path, target: &Path, outcome: &mut Outcome) -> io::Result<()> {
    if target.symlink_metadata().is_err() {
        // Rien à comparer : un seul déplacement au lieu d'un par fichier.
        count_files(staging, outcome)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        return fs::rename(staging, target);
    }
    for entry in fs::read_dir(staging)? {
        let entry = entry?;
        let (source, target) = (entry.path(), target.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            merge(&source, &target, outcome)?;
            continue;
        }
        let size = entry.metadata()?.len();
        let free = if target.symlink_metadata().is_err() {
            outcome.created += 1;
            target
        } else if is_identical(&source, size, &target)? {
            outcome.identical += 1;
            continue;
        } else {
            outcome.renamed += 1;
            unique_path(&target)
        };
        fs::rename(&source, free)?;
        outcome.size += size;
    }
    Ok(())
}

fn count_files(folder: &Path, outcome: &mut Outcome) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            count_files(&entry.path(), outcome)?;
        } else {
            outcome.created += 1;
            outcome.size += entry.metadata()?.len();
        }
    }
    Ok(())
}

fn is_identical(source: &Path, size: u64, target: &Path) -> io::Result<bool> {
    let metadata = fs::metadata(target)?;
    Ok(
        metadata.is_file()
            && metadata.len() == size
            && sha256_file(source)? == sha256_file(target)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flux_xz_successifs() {
        let path = std::env::temp_dir().join(format!("sudsuite_flux_{}", std::process::id()));
        let compress = |data: &[u8]| {
            let mut encoder = liblzma::write::XzEncoder::new(Vec::new(), 1);
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        };
        let data = [compress(b"un "), vec![0; 8], compress(b"deux"), vec![0; 4]].concat();
        let read = |data: &[u8]| {
            fs::write(&path, data).unwrap();
            let mut text = String::new();
            open_tar(&path, 3)?
                .into_inner()
                .read_to_string(&mut text)
                .map(|_| text)
        };
        assert_eq!(read(&data).unwrap(), "un deux");
        assert!(read(&data[..data.len() - 20]).is_err());
        assert!(read(&[data, b"reste".to_vec()].concat()).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn noms_et_chemins() {
        for (name, expected) in [
            ("Projet_Archive_20240101_120000.zip", "Projet"),
            ("Projet_archive.TAR.XZ", "Projet"),
            ("Mon_Archive_perso.txz", "Mon_Archive_perso"),
            ("Été_Archive_2024.zip", "Été_Archive_2024"),
            ("_Archive.zip", "Archive_decompressee"),
            ("fin. .zip", "fin"),
        ] {
            assert_eq!(base_name(Path::new(name)), expected);
        }
        let folder = Path::new("dossier");
        assert_eq!(
            safe_path(folder, "./a\\b//c").unwrap(),
            folder.join("a").join("b").join("c")
        );
        for name in ["../a", "a/../../b", "/a", "\\a", "a\0"] {
            assert!(safe_path(folder, name).is_err(), "{name}");
        }
        assert_eq!(safe_path(folder, "C:/a").is_err(), cfg!(windows));
        assert_eq!(detect(Path::new("a.rar")), None);
    }
}

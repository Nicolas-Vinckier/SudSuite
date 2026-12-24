//! Création et contrôle des archives ZIP et TAR.XZ.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Cursor, Read, Seek, Write};
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Datelike, Local, Timelike};
use clap::ValueEnum;
use liblzma::stream::MtStreamBuilder;
use liblzma::write::XzEncoder;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::extract::{open_tar, zip_error};
use super::scan::{Entry, Sources};
use crate::core::files::TemporaryFolder;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::progress::ByteProgress;

/// Au-delà, un fichier compressé passe par le disque plutôt que par la mémoire.
const IN_MEMORY: u64 = 32 * 1024 * 1024;
/// Un bloc XZ par thread si possible ; trop petits, ils compressent moins bien.
const MIN_BLOCK: u64 = 8 * 1024 * 1024;
const MAX_BLOCK: u64 = 24 * 1024 * 1024;
const BUFFER: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ZipFast,
    ZipSmall,
    TarXz,
}

impl Kind {
    pub fn from_mode(mode: &str) -> Option<Kind> {
        match mode {
            "1" => Some(Kind::ZipFast),
            "2" => Some(Kind::ZipSmall),
            "3" => Some(Kind::TarXz),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        if self == Kind::TarXz {
            "tar.xz"
        } else {
            "zip"
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::ZipFast => "CLASSIQUE (ZIP Deflate)",
            Kind::ZipSmall => "MEDIUM (ZIP BZip2)",
            Kind::TarXz => "ULTRA (TAR.XZ)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Verify {
    /// Aucun contrôle
    None,
    /// Nombre de fichiers ou début de l'archive
    Quick,
    /// Relecture complète avec les sommes de contrôle
    Full,
}

/// Prépare l'archive à part : `output` n'est remplacé que si tout a réussi.
pub fn create(
    sources: &Sources,
    kind: Kind,
    output: &Path,
    workers: usize,
    verify: Verify,
    show: bool,
) -> io::Result<u64> {
    let parent = output.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let folder = TemporaryFolder::new(parent)?;
    let staged = folder.path().join("archive");
    let progress = ByteProgress::new("Compression", sources.size, show);
    match kind {
        Kind::TarXz => write_tar_xz(sources, &staged, workers, &progress)?,
        _ => write_zip(sources, kind, folder.path(), &staged, workers, &progress)?,
    }
    drop(progress);
    check(&staged, kind, sources.entries.len(), verify, workers)?;
    fs::rename(&staged, output)?;
    Ok(fs::metadata(output)?.len())
}

fn context(entry: &Entry, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{} : {error}", entry.path.display()))
}

/// Compresse chaque fichier dans un petit ZIP, puis les assemble sans recompresser.
fn write_zip(
    sources: &Sources,
    kind: Kind,
    folder: &Path,
    staged: &Path,
    workers: usize,
    progress: &ByteProgress,
) -> io::Result<()> {
    let writer = Mutex::new(ZipWriter::new(BufWriter::with_capacity(
        BUFFER,
        File::create(staged)?,
    )));
    let results = parallel::map(&sources.entries, workers, |entry| {
        if interrupt::requested() {
            return Err(io::Error::other("Opération interrompue."));
        }
        if entry.size <= IN_MEMORY {
            append(
                &writer,
                compress_entry(entry, kind, Cursor::new(Vec::new()), progress)?,
            )
        } else {
            let file = tempfile_in(folder)?;
            append(&writer, compress_entry(entry, kind, file, progress)?)
        }
        .map_err(|error| context(entry, error))
    });
    results.into_iter().collect::<io::Result<()>>()?;
    let writer = writer
        .into_inner()
        .map_err(|_| io::Error::other("arrêt inattendu"))?;
    writer.finish().map_err(zip_error)?.into_inner()?.sync_all()
}

fn tempfile_in(folder: &Path) -> io::Result<File> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(folder.join(format!("{count}.part")))
}

fn append<W: Write + Seek, R: Read + Seek>(
    writer: &Mutex<ZipWriter<W>>,
    part: R,
) -> io::Result<()> {
    let part = ZipArchive::new(part).map_err(zip_error)?;
    let mut writer = writer
        .lock()
        .map_err(|_| io::Error::other("arrêt inattendu"))?;
    writer.merge_archive(part).map_err(zip_error)
}

fn compress_entry<W: Read + Write + Seek>(
    entry: &Entry,
    kind: Kind,
    output: W,
    progress: &ByteProgress,
) -> io::Result<W> {
    let source = File::open(&entry.path).map_err(|error| context(entry, error))?;
    let metadata = source.metadata()?;
    let (method, level) = match kind {
        Kind::ZipFast => (CompressionMethod::Deflated, 6),
        _ => (CompressionMethod::Bzip2, 7),
    };
    let mut options = SimpleFileOptions::default()
        .compression_method(method)
        .compression_level(Some(level))
        .unix_permissions(permissions(&metadata))
        // Le fichier peut grossir pendant la lecture : marge avant la limite de 4 Go.
        .large_file(entry.size >= 3 << 30);
    if let Some(date) = metadata.modified().ok().and_then(zip_date) {
        options = options.last_modified_time(date);
    }
    let mut writer = ZipWriter::new(output);
    writer
        .start_file(&*entry.name, options)
        .map_err(zip_error)?;
    let mut reader = progress.track(BufReader::with_capacity(BUFFER, source));
    io::copy(&mut reader, &mut writer).map_err(|error| context(entry, error))?;
    writer.finish().map_err(zip_error)
}

fn permissions(metadata: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    if metadata.permissions().readonly() {
        0o444
    } else {
        0o644
    }
}

/// Date locale, limitée aux années permises par le format ZIP.
fn zip_date(time: std::time::SystemTime) -> Option<zip::DateTime> {
    let date = DateTime::<Local>::from(time);
    zip::DateTime::from_date_and_time(
        u16::try_from(date.year()).ok()?,
        date.month() as u8,
        date.day() as u8,
        date.hour() as u8,
        date.minute() as u8,
        date.second() as u8,
    )
    .ok()
}

fn write_tar_xz(
    sources: &Sources,
    staged: &Path,
    workers: usize,
    progress: &ByteProgress,
) -> io::Result<()> {
    let stream = MtStreamBuilder::new()
        .threads(workers as u32)
        .preset(6)
        .block_size((sources.size / workers.max(1) as u64).clamp(MIN_BLOCK, MAX_BLOCK))
        .check(liblzma::stream::Check::Crc64)
        .encoder()?;
    let output = BufWriter::with_capacity(BUFFER, File::create(staged)?);
    let mut archive = tar::Builder::new(XzEncoder::new_stream(output, stream));
    for entry in &sources.entries {
        let source = File::open(&entry.path).map_err(|error| context(entry, error))?;
        let metadata = source.metadata()?;
        let mut header = tar::Header::new_gnu();
        header.set_size(metadata.len());
        header.set_mode(permissions(&metadata));
        let modified = metadata.modified().ok();
        let modified = modified.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
        header.set_mtime(modified.map_or(0, |time| time.as_secs()));
        let mut reader = progress.track(source.take(metadata.len()));
        let mut counted = Counted {
            reader: &mut reader,
            count: 0,
        };
        archive
            .append_data(&mut header, &entry.name, &mut counted)
            .map_err(|error| context(entry, error))?;
        // La taille est déjà écrite : un fichier raccourci décalerait toute l'archive.
        if counted.count != metadata.len() {
            return Err(context(entry, "fichier modifié pendant la lecture"));
        }
    }
    archive.into_inner()?.finish()?.into_inner()?.sync_all()
}

struct Counted<R> {
    reader: R,
    count: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buffer)?;
        self.count += count as u64;
        Ok(count)
    }
}

/// Contrôle l'archive créée avant de la publier.
fn check(
    path: &Path,
    kind: Kind,
    expected: usize,
    verify: Verify,
    workers: usize,
) -> io::Result<()> {
    if verify == Verify::None {
        return Ok(());
    }
    let count = if kind == Kind::TarXz {
        let mut archive = open_tar(path, workers)?;
        let mut count = 0;
        for entry in archive.entries()? {
            let mut entry = entry?;
            if verify == Verify::Quick {
                return Ok(());
            }
            io::copy(&mut entry, &mut io::sink())?;
            count += 1;
        }
        // Lit la fin du flux, où se trouvent les dernières sommes de contrôle.
        io::copy(&mut archive.into_inner(), &mut io::sink())?;
        count
    } else {
        let open = || {
            let file = BufReader::new(File::open(path)?);
            ZipArchive::new(file).map_err(zip_error)
        };
        let count = open()?.len();
        if verify == Verify::Full {
            let indices: Vec<usize> = (0..count).collect();
            parallel::map_with(&indices, workers, open, |archive, index| {
                let archive = archive
                    .as_mut()
                    .map_err(|error| io::Error::other(error.to_string()))?;
                let mut file = archive.by_index(*index).map_err(zip_error)?;
                io::copy(&mut file, &mut io::sink())
            })
            .into_iter()
            .collect::<io::Result<Vec<_>>>()?;
        }
        count
    };
    if count != expected {
        return Err(io::Error::other(format!(
            "Archive incomplète : {count} fichier(s), {expected} attendu(s)."
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controle_des_archives_abimees() {
        let folder = std::env::temp_dir().join(format!("sudsuite_controle_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("source");
        let data: Vec<u8> = (0..200_000_u32)
            .flat_map(|value| value.wrapping_mul(value).to_le_bytes())
            .collect();
        fs::write(&path, &data).unwrap();
        let size = data.len() as u64;
        let entry = Entry {
            path,
            name: "a".repeat(150) + "/é",
            size,
        };
        let sources = Sources {
            entries: vec![entry],
            size,
            skipped: Vec::new(),
        };
        for kind in [Kind::ZipFast, Kind::ZipSmall, Kind::TarXz] {
            let output = folder.join("archive");
            fs::write(&output, "précédente").unwrap();
            create(&sources, kind, &output, 2, Verify::Full, false).unwrap();
            assert!(check(&output, kind, 2, Verify::Full, 1).is_err());
            let mut damaged = fs::read(&output).unwrap();
            let middle = damaged.len() / 2;
            damaged[middle] ^= 0xff;
            fs::write(&output, &damaged).unwrap();
            assert!(check(&output, kind, 1, Verify::Quick, 1).is_ok());
            assert!(
                check(&output, kind, 1, Verify::Full, 1).is_err(),
                "{kind:?}"
            );
            fs::write(&output, &damaged[..20]).unwrap();
            assert!(check(&output, kind, 1, Verify::Quick, 1).is_err());
        }
        // Un échec garde l'ancienne archive et ne laisse aucun fichier temporaire.
        let output = folder.join("archive");
        fs::write(&output, "précédente").unwrap();
        fs::remove_file(&sources.entries[0].path).unwrap();
        for kind in [Kind::ZipFast, Kind::TarXz] {
            let error = create(&sources, kind, &output, 2, Verify::Quick, false).unwrap_err();
            assert!(error.to_string().contains("source"), "{error}");
        }
        assert_eq!(fs::read_to_string(&output).unwrap(), "précédente");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}

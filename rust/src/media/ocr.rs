//! Sud OCR : extrait le texte des images et des PDF.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use std::time::Duration;

use chrono::Local;
use clap::Parser;

use super::image::save::flatten;
use super::image::{extension, read, workers_for_pixels, IMAGE_EXTENSIONS};
use super::join;
use super::pdf::{Cache, Document};
use crate::core::console::{ask_path, parse_args, print_banner};
use crate::core::files::{
    atomic_write, clean_input_path, collect_files, expand_user, reason, Names, TemporaryFolder,
};
use crate::core::interrupt;
use crate::core::output;
use crate::core::parallel;
use crate::core::process;
use crate::core::stage::{self, Place, Way};

pub const EXTENSIONS: [&str; 11] = join(&["pdf"], &IMAGE_EXTENSIONS);
const TIMEOUT: Duration = Duration::from_secs(300);
/// En dessous, une page de PDF est considérée comme une image à reconnaître.
const MIN_NATIVE_CHARACTERS: usize = 20;
/// Un SVG est rendu assez grand pour que son texte soit reconnu.
const SVG_WIDTH: u32 = 2000;

#[derive(Parser)]
#[command(about = "Extrait le texte des images et des PDF.")]
struct Cli {
    /// Images, PDF ou dossiers
    paths: Vec<String>,
    /// Dossier de sortie
    #[arg(short, long)]
    output: Option<String>,
    /// Langues Tesseract
    #[arg(short, long, default_value = "fra+eng")]
    language: String,
    /// Résolution des pages PDF scannées
    #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u32).range(72..=600))]
    dpi: u32,
    /// Chemin vers tesseract.exe
    #[arg(long)]
    tesseract: Option<String>,
}

struct Engine {
    program: Option<PathBuf>,
    language: String,
    dpi: u32,
}

impl Engine {
    fn recognize(&self, image: &Path, dpi: Option<u32>) -> io::Result<String> {
        let Some(program) = &self.program else {
            return Err(io::Error::other(
                "Tesseract est nécessaire, car ce contenu est une image sans texte",
            ));
        };
        let mut command = process::command(program);
        command
            .arg(image)
            .args(["stdout", "-l", &self.language, "--psm", "3"]);
        if let Some(dpi) = dpi {
            command.args(["--dpi", &dpi.to_string()]);
        }
        // Les pages sont déjà réparties entre les cœurs.
        command.env("OMP_THREAD_LIMIT", "1");
        let output = process::run(&mut command, TIMEOUT)
            .map_err(|error| io::Error::new(error.kind(), format!("Tesseract : {error}")))?;
        if !output.status.success() {
            let detail = process::failure(&output);
            return Err(io::Error::other(format!("Échec de Tesseract : {detail}")));
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim()
            .replace("\r\n", "\n"))
    }

    fn page<'a>(
        &self,
        document: &'a Document,
        index: usize,
        folder: &Path,
        cache: &Cache<'a>,
    ) -> io::Result<String> {
        let native = document.text(index)?;
        if is_usable(&native) {
            return Ok(section(index, "texte PDF", &native));
        }
        let text = if self.program.is_some() {
            let image = folder.join(format!("page_{index}.png"));
            document
                .render(index, self.dpi, cache)?
                .save(&image)
                .map_err(io::Error::other)?;
            let text = self.recognize(&image, Some(self.dpi));
            let _ = fs::remove_file(&image);
            text
        } else {
            self.recognize(folder, None)
        };
        let text = text.map_err(|error| {
            io::Error::new(error.kind(), format!("page {} : {error}", index + 1))
        })?;
        Ok(section(index, "ocr", &text))
    }

    /// Texte du document, page par page ; celui d'un PDF est préféré à l'OCR.
    fn extract(&self, path: &Path, workers: usize) -> io::Result<String> {
        let temporary = TemporaryFolder::new(&std::env::temp_dir())?;
        match extension(path).as_str() {
            "pdf" => {
                let document = Document::open(path)?;
                let pages: Vec<usize> = (0..document.pages()).collect();
                let workers = workers.min(workers_for_pixels(document.largest_page(self.dpi)));
                let sections = parallel::map_with(&pages, workers, Cache::new, |cache, index| {
                    if interrupt::requested() {
                        return Err(io::Error::other("Opération interrompue."));
                    }
                    self.page(&document, *index, temporary.path(), cache)
                });
                Ok(sections
                    .into_iter()
                    .collect::<io::Result<Vec<_>>>()?
                    .join("\n\n"))
            }
            "svg" => {
                let image = temporary.path().join("image.png");
                let picture = read(path, (Some(SVG_WIDTH), None))?;
                // Un texte noir sur fond transparent serait illisible.
                flatten(&picture.image)
                    .save(&image)
                    .map_err(io::Error::other)?;
                Ok(section(0, "ocr", &self.recognize(&image, None)?))
            }
            _ => Ok(section(0, "ocr", &self.recognize(path, None)?)),
        }
    }
}

/// Vrai si Tesseract peut lire les images sur ce PC.
pub fn is_available() -> bool {
    process::find_program(&["tesseract"], &["Tesseract-OCR"]).is_some()
}

/// Un texte dont les caractères sont inconnus ne vaut pas mieux qu'une image.
fn is_usable(text: &str) -> bool {
    let unknown = text.matches(char::REPLACEMENT_CHARACTER).count();
    let known = text.chars().count() - unknown;
    known >= MIN_NATIVE_CHARACTERS && known > unknown
}

fn section(index: usize, source: &str, text: &str) -> String {
    format!("--- Page {} ({source}) ---\n\n{}", index + 1, text.trim())
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudOCR");
    let cli: Cli = match parse_args("ocr", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let mut paths = cli.paths;
    if paths.is_empty() {
        match ask_path("Source", "📂 Image, PDF ou dossier", Place::Any)? {
            Some(path) => paths.push(path),
            None => return Ok(0),
        }
    }
    let program = match &cli.tesseract {
        Some(path) => {
            let program = expand_user(&clean_input_path(path));
            if !program.is_file() {
                say!("❌ Exécutable Tesseract introuvable : {path}");
                return Ok(2);
            }
            Some(program)
        }
        None => process::find_program(&["tesseract"], &["Tesseract-OCR"]),
    };
    if program.is_none() {
        say!("⚠️  Tesseract absent : seul le texte déjà présent dans les PDF sera extrait.");
    }
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|path| expand_user(&clean_input_path(path)))
        .collect();
    for path in paths.iter().filter(|path| !path.exists()) {
        say!("⚠️ Introuvable : {}", path.display());
    }
    let mut files = collect_files(&paths);
    files.retain(|path| EXTENSIONS.contains(&&*extension(path)));
    if files.is_empty() {
        say!("❌ Aucune image ni aucun PDF à traiter.");
        return Ok(1);
    }
    let output = std::path::absolute(match &cli.output {
        Some(path) => expand_user(&clean_input_path(path)),
        None => output::folder("Textes extraits").unwrap_or_else(|| {
            PathBuf::from(Local::now().format("SudOCR_%Y%m%d_%H%M%S").to_string())
        }),
    })?;

    let engine = Engine {
        program,
        language: cli.language,
        dpi: cli.dpi,
    };
    let names = Names::default();
    let _guard = interrupt::guard();
    let (workers, page_workers) = parallel::split(files.len(), workers_for_pixels(0));
    say!("Extraction du texte : {} document(s)...", files.len());
    let results = parallel::map(&files, workers, |path| {
        if interrupt::requested() {
            return Err(io::Error::other("Opération interrompue."));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        stage::status(&format!("Lecture de {name}..."));
        let text = engine.extract(path, page_workers).inspect_err(|error| {
            if !interrupt::requested() {
                stage::deed(Way::Failed, &name, &reason(error), 0);
            }
        })?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let target = names.reserve_free(&output.join(format!("{stem}_ocr.txt")));
        atomic_write(&target, format!("{}\n", text.trim_end()).as_bytes())?;
        say!("📄 {}", target.display());
        let shown = target.file_name().unwrap_or_default().to_string_lossy();
        stage::deed(Way::Done, &name, &shown, 0);
        Ok(())
    });
    let errors: Vec<_> = files
        .iter()
        .zip(&results)
        .filter_map(|(path, result)| Some((path, result.as_ref().err()?)))
        .collect();
    let line = "=".repeat(52);
    say!(
        "\n{line}\n✅ Documents traités : {}/{}",
        files.len() - errors.len(),
        files.len()
    );
    say!("📂 Sortie : {}", output.display());
    if !errors.is_empty() {
        say!("⚠️  Erreurs : {}", errors.len());
        for (path, error) in &errors {
            say!("    • {} : {error}", path.display());
        }
    }
    say!("{line}");
    Ok(if interrupt::requested() {
        130
    } else {
        u8::from(!errors.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::is_usable;

    #[test]
    fn texte_exploitable() {
        assert!(is_usable("Un vrai texte de plus de vingt caractères"));
        assert!(!is_usable("Trop court"));
        assert!(!is_usable(&("�".repeat(60) + "quelques lettres seulement")));
    }
}

//! Sud DOCX Optimizer : allège les images d'un document Word.

mod package;
mod pictures;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use clap::{Parser, ValueEnum};

use super::image::extension;
use crate::core::console::{ask_path, parse_args, print_banner};
use crate::core::files::{
    atomic_write, clean_input_path, collect_files, expand_user, reason, resolve, unique_path,
};
use crate::core::format::{format_size, format_size_short};
use crate::core::interrupt;
use crate::core::output;
use crate::core::question::Question;
use crate::core::stage::{self, Place, Way};
use package::Package;
use pictures::{optimize, Action, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Recompression PNG uniquement
    Lossless,
    /// Conversion JPEG prudente des photos en PNG
    Smart,
    /// Tous les PNG opaques et les JPEG existants
    Aggressive,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Lossless => "sans perte",
            Mode::Smart => "intelligent",
            Mode::Aggressive => "agressif",
        }
    }

    fn default_gain(self) -> f64 {
        match self {
            Mode::Lossless => 0.0,
            Mode::Smart => 10.0,
            Mode::Aggressive => 1.0,
        }
    }
}

#[derive(Parser)]
#[command(about = "Réduit la taille des documents Word en traitant leurs images.")]
struct Cli {
    /// Fichiers DOCX ou dossiers
    paths: Vec<String>,
    /// Fichier de sortie (un seul DOCX) ou dossier
    #[arg(short, long)]
    output: Option<String>,
    /// Mode d'optimisation (smart par défaut)
    #[arg(long, value_enum)]
    mode: Option<Mode>,
    /// Qualité JPEG
    #[arg(long, default_value_t = 85, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: u8,
    /// Gain minimum en % pour accepter une perte de qualité
    #[arg(long, value_parser = percent)]
    min_gain: Option<f64>,
}

fn percent(text: &str) -> Result<f64, String> {
    match text.parse() {
        Ok(value) if (0.0..=100.0).contains(&value) => Ok(value),
        _ => Err("un nombre entre 0 et 100 est attendu".to_string()),
    }
}

fn ask_mode() -> io::Result<Mode> {
    plain!("\n🎚️  MODE D'OPTIMISATION");
    plain!("1. Sans perte  : recompression PNG uniquement");
    plain!("2. Intelligent : PNG et conversion JPEG prudente (recommandé)");
    plain!("3. Agressif    : tous les PNG opaques et les JPEG existants");
    let options = [
        ("1", "Sans perte", "Recompresse seulement les PNG."),
        (
            "2",
            "Intelligent",
            "PNG et conversion JPEG prudente, recommandé.",
        ),
        (
            "3",
            "Agressif",
            "Tous les PNG opaques et les JPEG existants.",
        ),
    ];
    Ok(
        match &*Question::new("Mode")
            .default("2")
            .choose("Votre choix [2] : ", &options)?
        {
            "1" => Mode::Lossless,
            "3" => Mode::Aggressive,
            _ => Mode::Smart,
        },
    )
}

fn target(source: &Path, output: Option<&str>, multiple: bool) -> io::Result<PathBuf> {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let path = match output.map(|output| expand_user(&clean_input_path(output))) {
        None => {
            let date = Local::now().format("%Y%m%d_%H%M%S");
            let name = format!("{stem}_Optimized_{date}.docx");
            output::folder("Documents Word allégés")
                .map_or_else(|| source.with_file_name(&name), |folder| folder.join(&name))
        }
        Some(folder) if multiple || extension(&folder) != "docx" => {
            folder.join(format!("{stem}_Optimized.docx"))
        }
        Some(file) => file,
    };
    // L'original et les fichiers existants ne sont jamais remplacés.
    Ok(unique_path(&std::path::absolute(path)?))
}

/// Écrit une copie allégée et renvoie les tailles avant et après.
fn process(source: &Path, target: &Path, settings: &Settings) -> io::Result<(u64, u64)> {
    let data = fs::read(source)?;
    let mut package = Package::open(&data)?;
    let media = package.media();
    let changes = optimize(&media, settings)?;
    let result = if changes.is_empty() {
        None
    } else {
        Some(package.rewrite(&changes)?)
    };
    let optimized = result.as_deref().unwrap_or(&data);
    atomic_write(target, optimized)?;
    let (before, after) = (data.len() as u64, optimized.len() as u64);

    let count = |action| {
        changes
            .iter()
            .filter(|change| change.action == action)
            .count()
    };
    say!("   Médias internes       : {}", media.len());
    say!("   Médias optimisés      : {}", changes.len());
    say!("   PNG → JPEG            : {}", count(Action::PngToJpeg));
    say!("   PNG sans perte        : {}", count(Action::Png));
    say!("   JPEG recompressés     : {}", count(Action::Jpeg));
    say!("   Taille avant          : {}", format_size(before));
    say!("   Taille après          : {}", format_size(after));
    if after < before {
        let percent = 100.0 * (before - after) as f64 / before as f64;
        say!(
            "   ✅ Gain               : {} ({percent:.2} %)",
            format_size(before - after)
        );
    } else {
        say!("   ℹ️  Gain               : aucun changement utile");
    }
    say!("   📂 Sortie             : {}", target.display());
    Ok((before, after))
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudDOCX");
    let cli: Cli = match parse_args("docx", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let interactive = cli.paths.is_empty();
    let mut paths = cli.paths;
    if interactive {
        match ask_path(
            "Document ou dossier",
            "📄 DOCX ou dossier à optimiser",
            Place::Any,
        )? {
            Some(path) => paths.push(path),
            None => return Ok(0),
        }
    }
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|path| expand_user(&clean_input_path(path)))
        .collect();
    for path in paths.iter().filter(|path| !path.exists()) {
        say!("⚠️ Introuvable : {}", path.display());
    }
    let mut files = collect_files(&paths);
    files.retain(|path| {
        // `~$nom.docx` est le verrou d'un document ouvert dans Word.
        let locked = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("~$"));
        extension(path) == "docx" && !locked
    });
    if files.is_empty() {
        say!("❌ Aucun fichier DOCX trouvé.");
        return Ok(1);
    }
    let mode = match cli.mode {
        Some(mode) => mode,
        None if interactive => ask_mode()?,
        None => Mode::Smart,
    };
    let settings = Settings {
        mode,
        quality: cli.quality,
        min_gain: cli.min_gain.unwrap_or(mode.default_gain()),
    };
    say!("\n🔒 L'original ne sera jamais modifié.");
    say!(
        "⚙️  Mode : {} | qualité JPEG : {} | gain min. : {} %",
        mode.name(),
        settings.quality,
        settings.min_gain
    );

    let line = "=".repeat(60);
    let (mut done, mut before, mut after) = (0, 0, 0);
    for path in &files {
        interrupt::checkpoint();
        say!("\n{line}\n📄 {}", path.display());
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        stage::status(&format!("Allègement de {name}..."));
        let result = resolve(path).and_then(|source| {
            let target = target(&source, cli.output.as_deref(), files.len() > 1)?;
            process(&source, &target, &settings)
        });
        match result {
            Ok(sizes) => {
                done += 1;
                before += sizes.0;
                after += sizes.1;
                let shown = [sizes.0, sizes.1].map(format_size_short);
                let note = if sizes.1 < sizes.0 {
                    format!("{} → {}", shown[0], shown[1])
                } else {
                    "Déjà léger, copié tel quel".into()
                };
                stage::deed(Way::Done, &name, &note, 0);
            }
            Err(error) => {
                say!("❌ {error}");
                stage::deed(Way::Failed, &name, &reason(&error), 0);
            }
        }
    }
    let errors = files.len() - done;
    say!("\n{line}\n📊 BILAN SUD DOCX OPTIMIZER");
    say!("   Documents réussis     : {done}/{}", files.len());
    if errors > 0 {
        say!("   Erreurs               : {errors}");
    }
    say!("   Taille totale avant   : {}", format_size(before));
    say!("   Taille totale après   : {}\n{line}", format_size(after));
    Ok(u8::from(errors > 0))
}

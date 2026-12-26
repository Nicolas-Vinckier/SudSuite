//! Sud Video, Sud Transcode et Sud Sound : allègent, convertissent, et
//! extraient le son. FFmpeg fait le travail.

mod ffmpeg;

use std::io;
use std::path::{Path, PathBuf};

use super::batch::{process_long, Outcome};
use super::questions::{ask_format, confirm};
use super::{file_size, inputs, Inputs};
use crate::core::console::print_banner;
use crate::core::output;
use crate::core::question::{steps, Question};
use crate::media::image::extension;
use crate::media::{join, VIDEO_EXTENSIONS};
pub use ffmpeg::is_available;
use ffmpeg::{Engine, Quality, Target};

pub const VIDEOS: [&str; 13] = join(
    &VIDEO_EXTENSIONS,
    &["webm", "m4v", "mpg", "mpeg", "3gp", "mts", "m2ts"],
);
const SOUNDS: [&str; 9] = [
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma", "aiff",
];
pub const EXTENSIONS: [&str; 22] = join(&VIDEOS, &SOUNDS);
const CONVERSIONS: [Target; 7] = [
    Target::Mp4,
    Target::Mkv,
    Target::Webm,
    Target::Mp3,
    Target::M4a,
    Target::Wav,
    Target::Flac,
];
const EXTRACTIONS: [Target; 4] = [Target::Mp3, Target::M4a, Target::Wav, Target::Flac];

/// Ce qui distingue les trois outils.
struct Tool {
    key: &'static str,
    banner: &'static str,
    extensions: &'static [&'static str],
    /// Dossier des résultats : réunis, voisin d'un dossier, voisin d'un fichier.
    places: [&'static str; 3],
    progress: &'static str,
    done: &'static str,
    ask: fn(&[PathBuf]) -> io::Result<Target>,
}

fn is_sound(path: &Path) -> bool {
    SOUNDS.contains(&&*extension(path))
}

fn ask_quality() -> io::Result<Quality> {
    let options = [
        ("1", "Fidèle", "Différence invisible, gain modéré."),
        ("2", "Équilibrée", "Bien plus légère, presque identique."),
        ("3", "Légère", "Le plus petit fichier, perte visible."),
    ];
    let plain = "\n--- 🎯 QUALITÉ ---\n1. Fidèle\n2. Équilibrée\n3. Légère\n\
                 Votre choix (par défaut 2) : ";
    Ok(match &*Question::new("Qualité").choose(plain, &options)? {
        "1" => Quality::High,
        "3" => Quality::Low,
        _ => Quality::Medium,
    })
}

fn ask_light(files: &[PathBuf]) -> io::Result<Target> {
    let quality = ask_quality()?;
    if files.iter().all(|path| is_sound(path)) {
        return Ok(Target::LightSound(quality));
    }
    let options = [
        ("1", "Inchangée", ""),
        ("2", "1080p", "Télévision et ordinateur."),
        ("3", "720p", "Téléphone et messagerie."),
        ("4", "480p", "Le plus léger."),
    ];
    let plain = "\n--- 📏 DÉFINITION MAXIMALE ---\n1. Inchangée\n2. 1080p\n3. 720p\n4. 480p\n\
                 Votre choix (par défaut 1) : ";
    let side = match &*Question::new("Définition").choose(plain, &options)? {
        "2" => Some(1080),
        "3" => Some(720),
        "4" => Some(480),
        _ => None,
    };
    Ok(Target::Light { quality, side })
}

pub fn compress(arguments: &[String]) -> io::Result<u8> {
    launch(
        arguments,
        &Tool {
            key: "video",
            banner: "SudVideo",
            extensions: &EXTENSIONS,
            places: ["Vidéos et sons allégés", "_compressed", "compressed"],
            progress: "Allègement",
            done: "Fichiers allégés",
            ask: ask_light,
        },
    )
}

pub fn convert(arguments: &[String]) -> io::Result<u8> {
    launch(
        arguments,
        &Tool {
            key: "transcode",
            banner: "SudTranscode",
            extensions: &EXTENSIONS,
            places: ["Vidéos et sons convertis", "_convert", "converted"],
            progress: "Conversion",
            done: "Fichiers convertis",
            ask: |_| ask_format(&CONVERSIONS, Target::name),
        },
    )
}

pub fn extract(arguments: &[String]) -> io::Result<u8> {
    launch(
        arguments,
        &Tool {
            key: "sound",
            banner: "SudSound",
            extensions: &VIDEOS,
            places: ["Sons extraits", "_audio", "audio"],
            progress: "Extraction",
            done: "Sons extraits",
            ask: |_| ask_format(&EXTRACTIONS, Target::name),
        },
    )
}

/// Format obtenu pour ce fichier : dans un lot à alléger, un son reste un son.
fn target_for(path: &Path, target: Target) -> Target {
    match target {
        Target::Light { quality, .. } if is_sound(path) => Target::LightSound(quality),
        _ => target,
    }
}

fn is_light(target: Target) -> bool {
    matches!(target, Target::Light { .. } | Target::LightSound(_))
}

fn launch(arguments: &[String], tool: &Tool) -> io::Result<u8> {
    print_banner(tool.banner);
    let answers = steps(|| {
        let inputs: Inputs = match inputs(tool.key, arguments, tool.extensions)? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let Some(engine) = Engine::find() else {
            say!("❌ FFmpeg est introuvable. Installez-le, puis rouvrez SudSuite :");
            say!("   winget install Gyan.FFmpeg.Essentials");
            return Ok(Err(2));
        };
        let target = (tool.ask)(&inputs.files)?;
        let [task, suffix, neighbour] = tool.places;
        let folder = inputs.output_folder(task, suffix, neighbour);
        say!("\n📂 Dossier de sortie : {}", folder.display());
        if !confirm("Continuer", "🚀 Lancer le traitement ?")? {
            return Ok(Err(0));
        }
        Ok(Ok((inputs, engine, target, folder)))
    })?;
    let (inputs, engine, target, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    // Une conversion relancée reprend où elle s'était arrêtée ; un allègement
    // peut être refait avec d'autres réglages.
    let resumes = !is_light(target) && output::folder(tool.places[0]).is_none();
    let targets = inputs.targets(&folder, resumes, |path| {
        target_for(path, target).extension()
    });
    std::fs::create_dir_all(&folder)?;
    // FFmpeg occupe déjà tous les cœurs : un fichier à la fois.
    let stats = process_long(tool.progress, &inputs.files, 1, |path, tell| {
        let output = &targets[path];
        let target = target_for(path, target);
        let same = !is_light(target) && extension(path) == target.extension();
        if same && engine.is_ready(path, target)? {
            return Ok(Outcome::Skipped("Déjà dans ce format"));
        }
        if output.exists() {
            return Ok(Outcome::PRESENT);
        }
        let original = file_size(path)?;
        let accept = |size| !is_light(target) || size < original;
        Ok(match engine.convert(path, output, target, accept, tell)? {
            Some(size) => Outcome::Done {
                original,
                size,
                animated: false,
            },
            None => Outcome::Skipped("Déjà léger : aucun gain"),
        })
    });
    Ok(stats.report(tool.done, Some(&folder)))
}

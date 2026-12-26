//! Sud Cutout : supprime l'arrière-plan des images, sans rien envoyer.

mod model;

use std::io;
use std::path::Path;

use image::{DynamicImage, RgbaImage};

use super::batch::{process, Outcome};
use super::questions::confirm;
use super::{file_size, inputs};
use crate::core::console::print_banner;
use crate::core::files::atomic_write;
use crate::core::format::format_size_short;
use crate::core::question::{steps, Question};
use crate::core::{interrupt, output};
use crate::media::image::read;
use crate::media::image::save::{encode, flatten, Format, Mode};
pub use model::is_ready;
use model::Model;

pub const EXTENSIONS: [&str; 8] = super::convert::EXTENSIONS;
const TASK: &str = "Images détourées";
const JPEG_QUALITY: u8 = 95;

/// Transparent en PNG, ou blanc en JPEG.
fn ask_background() -> io::Result<Format> {
    let options = [
        ("1", "Transparent", "En PNG, à poser sur une autre image."),
        ("2", "Blanc", "En JPEG, pour une annonce ou un document."),
    ];
    let plain = "\n--- 🎨 NOUVEAU FOND ---\n1. Transparent (PNG)\n2. Blanc (JPEG)\n\
                 Votre choix (par défaut 1) : ";
    Ok(match &*Question::new("Fond").choose(plain, &options)? {
        "2" => Format::Jpeg,
        _ => Format::Png,
    })
}

/// Garde le sujet ; `None` si le modèle n'en trouve pas.
fn cut(model: &Model, image: &DynamicImage) -> io::Result<Option<RgbaImage>> {
    let Some(mask) = model.mask(&flatten(image))? else {
        return Ok(None);
    };
    let mut result = image.to_rgba8();
    for (pixel, opacity) in result.pixels_mut().zip(mask.pixels()) {
        // Ce qui était déjà transparent le reste.
        pixel.0[3] = (u16::from(pixel.0[3]) * u16::from(opacity.0[0]) / 255) as u8;
    }
    Ok(Some(result))
}

fn treat(model: &Model, source: &Path, target: &Path, format: Format) -> io::Result<Outcome> {
    if target.exists() {
        return Ok(Outcome::PRESENT);
    }
    let picture = read(source, (None, None))?;
    let Some(result) = cut(model, &picture.image)? else {
        return Ok(Outcome::Skipped("Aucun sujet trouvé"));
    };
    // Le résultat est en couleurs : un profil en gris ne lui convient plus.
    let icc = picture.icc.filter(|_| picture.image.color().has_color());
    let data = encode(
        &result.into(),
        icc.as_deref(),
        format,
        Mode::Best(JPEG_QUALITY),
    )?;
    atomic_write(target, &data)?;
    Ok(Outcome::Done {
        original: file_size(source)?,
        size: data.len() as u64,
        animated: picture.animated,
    })
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudCutout");
    let answers = steps(|| {
        let inputs = match inputs("cutout", arguments, &EXTENSIONS)? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let format = ask_background()?;
        if !is_ready() {
            let prompt = format!(
                "📥 Le modèle de détourage ({}) est à télécharger une fois, depuis GitHub. \
                 Vos images restent sur ce PC. Le télécharger ?",
                format_size_short(model::SIZE)
            );
            if !confirm("Télécharger", &prompt)? {
                return Ok(Err(0));
            }
        }
        let folder = inputs.output_folder(TASK, "_cutout", "cutout");
        say!("\n📂 Dossier de sortie : {}", folder.display());
        let prompt = format!("🚀 Détourer {} image(s) ?", inputs.files.len());
        if !confirm("Détourer", &prompt)? {
            return Ok(Err(0));
        }
        Ok(Ok((inputs, format, folder)))
    })?;
    let (inputs, format, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    if !is_ready() {
        if let Err(error) = model::download() {
            if interrupt::requested() {
                say!("\n⚠️ Téléchargement interrompu.");
                return Ok(130);
            }
            return Err(io::Error::other(format!(
                "Le modèle n'a pas pu être téléchargé : {error}"
            )));
        }
        say!("✅ Modèle téléchargé.");
    }
    let model = Model::load()?;
    // Un dossier de résultats commun peut contenir l'image d'un autre lot.
    let resumes = output::folder(TASK).is_none();
    let targets = inputs.targets(&folder, resumes, |_| format.extension().into());
    // Le modèle occupe déjà tous les cœurs : une image à la fois.
    let stats = process("Détourage", &inputs.files, 1, |path| {
        treat(&model, path, &targets[path], format)
    });
    Ok(stats.report("Images détourées", Some(&folder)))
}

//! Sud Convert : convertit des images d'un format à l'autre.

use std::io;
use std::path::Path;

use super::batch::{process, Outcome};
use super::questions::{ask_format, confirm};
use super::{file_size, inputs};
use crate::core::console::print_banner;
use crate::core::files::atomic_write;
use crate::core::output;
use crate::core::question::steps;
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::{read, workers};

pub const EXTENSIONS: [&str; 8] = ["png", "jpeg", "jpg", "webp", "bmp", "tiff", "svg", "gif"];
const TASK: &str = "Images converties";
const JPEG_QUALITY: u8 = 100;

fn convert(source: &Path, target: &Path, format: Format) -> io::Result<Outcome> {
    // Une relance reprend là où la précédente s'est arrêtée.
    if target.exists() {
        return Ok(Outcome::PRESENT);
    }
    let picture = read(source, (None, None))?;
    let data = encode(
        &picture.image,
        picture.icc.as_deref(),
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
    print_banner("SudConverter");
    let answers = steps(|| {
        let inputs = match inputs("convert", arguments, &EXTENSIONS)? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let format = ask_format(&Format::ALL, Format::name)?;
        let folder = inputs.output_folder(TASK, "_convert", "converted");
        say!("\n📂 Dossier de sortie : {}", folder.display());
        let prompt = format!(
            "⚠️  Les images seront converties en {}. Continuer ?",
            format.name()
        );
        if !confirm("Convertir", &prompt)? {
            return Ok(Err(0));
        }
        Ok(Ok((inputs, format, folder)))
    })?;
    let (inputs, format, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    // Un dossier de résultats commun peut contenir l'image d'un autre lot.
    let resumes = output::folder(TASK).is_none();
    let targets = inputs.targets(&folder, resumes, |_| format.extension().into());
    let stats = process(
        "Conversion",
        &inputs.files,
        workers(&inputs.files),
        |path| convert(path, &targets[path], format),
    );
    Ok(stats.report("Images converties", Some(&folder)))
}

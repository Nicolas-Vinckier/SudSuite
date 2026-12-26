//! Sud Master : redimensionne, convertit et compresse en une seule fois.

use std::io;
use std::path::{Path, PathBuf};

use super::batch::{process, Outcome};
use super::questions::{ask_format, ask_quality, ask_resize, Dimensions};
use super::{file_size, inputs, parent, stem, Inputs};
use crate::core::console::{ask_yes_no, print_banner};
use crate::core::files::{atomic_write, clean_input_path, expand_user, Names};
use crate::core::output;
use crate::core::question::{steps, Question};
use crate::core::stage::Place;
use crate::media::image::resize::{resize, Method};
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::{extension, read, workers_for};

const EXTENSIONS: [&str; 8] = ["png", "jpeg", "jpg", "webp", "bmp", "tiff", "svg", "gif"];
const TASK: &str = "Images transformées";
const OUTPUTS: [Format; 5] = [
    Format::Png,
    Format::Jpeg,
    Format::WebP,
    Format::Bmp,
    Format::Tiff,
];

struct Workflow {
    resize: Option<(Dimensions, Method)>,
    convert: Option<Format>,
    compress: Option<Mode>,
    single: bool,
}

fn ask_workflow(files: &[PathBuf]) -> io::Result<Option<Workflow>> {
    plain!("\n--- 🛠️ OPÉRATIONS À EFFECTUER ---");
    let do_resize = ask_yes_no("Redimensionner", "📏 Redimensionner ?", false)?;
    let do_convert = ask_yes_no("Convertir", "🔄 Convertir le format ?", false)?;
    let do_compress = ask_yes_no("Compresser", "🗜️ Compresser ?", false)?;
    if !do_resize && !do_convert && !do_compress {
        return Ok(None);
    }
    let resize = do_resize.then(|| ask_resize(files)).transpose()?;
    let convert = do_convert
        .then(|| ask_format(&OUTPUTS, Format::name))
        .transpose()?;
    let compress = if do_compress {
        plain!("\n--- 🗜️ COMPRESSION ---");
        plain!("1. SANS PERTE (Optimisation)");
        plain!("2. AVEC PERTE (Réduction de la qualité)");
        Some(
            if Question::new("Mode").pick(
                "Mode (1 ou 2) : ",
                &[
                    (true, "Sans perte", "L'image reste identique."),
                    (
                        false,
                        "Avec perte",
                        "Bien plus léger, avec une qualité réglable.",
                    ),
                ],
            )? {
                Mode::Best(100)
            } else {
                Mode::Lossy(ask_quality(75)?)
            },
        )
    } else {
        None
    };
    Ok(Some(Workflow {
        resize,
        convert,
        compress,
        single: files.len() == 1,
    }))
}

fn ask_folder(inputs: &Inputs) -> io::Result<PathBuf> {
    if let [file] = &inputs.files[..] {
        return Ok(output::folder(TASK).unwrap_or_else(|| parent(file).to_path_buf()));
    }
    let default = inputs.output_folder(TASK, "_MASTER", "output_processed");
    let shown = default.display().to_string();
    let answer = Question::new("Dossier de sortie")
        .hint("Laissez vide pour garder le dossier proposé.")
        .default(&shown)
        .place(Place::Folder)
        .text(&format!("\n📂 Dossier de sortie (par défaut : {shown}) : "))?;
    let answer = clean_input_path(&answer);
    if answer.is_empty() {
        Ok(default)
    } else {
        std::path::absolute(expand_user(&answer))
    }
}

fn transform(
    path: &Path,
    workflow: &Workflow,
    folder: &Path,
    names: &Names,
) -> io::Result<Outcome> {
    let target = workflow.resize.map_or((None, None), |(target, _)| target);
    let picture = read(path, target)?;
    let mut image = picture.image;
    let mut suffix = String::new();
    if let Some((target, method)) = workflow.resize {
        image = resize(image, target, method)?;
        suffix = format!("_{}x{}", image.width(), image.height());
    }
    if workflow.compress.is_some() {
        suffix += "_min";
    }
    if !workflow.single {
        suffix.clear();
    } else if suffix.is_empty() && workflow.convert.is_none() {
        suffix = "_new".to_string();
    }
    let format = workflow
        .convert
        .unwrap_or_else(|| Format::of(picture.format));
    // Sans conversion, l'extension d'origine est gardée (.jpeg, .JPG...).
    let extension = match (workflow.convert, picture.format) {
        (None, Some(_)) => extension(path),
        _ => format.extension().to_string(),
    };
    let mode = workflow.compress.unwrap_or(Mode::Best(95));
    let data = encode(&image, picture.icc.as_deref(), format, mode)?;
    let output = names.reserve_free(&folder.join(format!("{}{suffix}.{extension}", stem(path))));
    atomic_write(&output, &data)?;
    Ok(Outcome::Done {
        original: file_size(path)?,
        size: data.len() as u64,
        animated: picture.animated,
    })
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudMaster");
    let answers = steps(|| {
        let inputs = match inputs("master", arguments, &EXTENSIONS)? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let Some(workflow) = ask_workflow(&inputs.files)? else {
            say!("⚠️ Aucune opération sélectionnée.");
            return Ok(Err(0));
        };
        let folder = ask_folder(&inputs)?;
        Ok(Ok((inputs, workflow, folder)))
    })?;
    let (inputs, workflow, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    let names = Names::default();
    let target = workflow.resize.map_or((None, None), |(target, _)| target);
    let pixels = u64::from(target.0.unwrap_or(0)) * u64::from(target.1.unwrap_or(0));
    let stats = process(
        "Image Master",
        &inputs.files,
        workers_for(&inputs.files, pixels),
        |path| transform(path, &workflow, &folder, &names),
    );
    Ok(stats.report("Images traitées", Some(&folder)))
}

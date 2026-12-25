//! Sud Resize : redimensionne des images et les enregistre en PNG.

use std::io;

use chrono::Local;

use super::batch::{process, Outcome};
use super::questions::{ask_resize, confirm};
use super::{file_size, inputs, parent, stem};
use crate::core::console::print_banner;
use crate::core::files::{atomic_write, Names};
use crate::core::output;
use crate::core::question::steps;
use crate::media::image::resize::resize;
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::{read, workers_for};

pub const EXTENSIONS: [&str; 7] = ["png", "jpeg", "jpg", "webp", "bmp", "tiff", "svg"];
const TASK: &str = "Images redimensionnées";

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudResizer");
    let answers = steps(|| {
        let inputs = match inputs("resize", arguments, &EXTENSIONS)? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let (target, method) = ask_resize(&inputs.files)?;
        let single = inputs.files.len() == 1;
        let folder = if single {
            output::folder(TASK).unwrap_or_else(|| parent(&inputs.files[0]).to_path_buf())
        } else {
            inputs.output_folder(TASK, "_resized", "resized")
        };
        say!("\n📂 Dossier de sortie : {}", folder.display());
        let prompt = format!("🚀 Prêt à traiter {} image(s) ?", inputs.files.len());
        if !confirm("Redimensionner", &prompt)? {
            return Ok(Err(0));
        }
        Ok(Ok((inputs, target, method, single, folder)))
    })?;
    let (inputs, target, method, single, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    let date = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let names = Names::default();
    let pixels = u64::from(target.0.unwrap_or(0)) * u64::from(target.1.unwrap_or(0));
    let stats = process(
        "Redimensionnement",
        &inputs.files,
        workers_for(&inputs.files, pixels),
        |path| {
            let picture = read(path, target)?;
            let image = resize(picture.image, target, method)?;
            let name = if single {
                format!("{}_resized.png", stem(path))
            } else {
                format!(
                    "{}_{}x{}_{date}.png",
                    stem(path),
                    image.width(),
                    image.height()
                )
            };
            let data = encode(&image, picture.icc.as_deref(), Format::Png, Mode::Best(100))?;
            atomic_write(&names.reserve_free(&folder.join(name)), &data)?;
            Ok(Outcome::Done {
                original: file_size(path)?,
                size: data.len() as u64,
                animated: picture.animated,
            })
        },
    );
    Ok(stats.report("Images redimensionnées", Some(&folder)))
}

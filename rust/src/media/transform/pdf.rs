//! Sud PDF to Image : enregistre chaque page d'un PDF en image.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use image::{DynamicImage, RgbImage};

use super::batch::{process, Outcome};
use super::questions::{ask_format, confirm};
use super::{file_size, inputs, stem};
use crate::core::console::{ask_yes_no, print_banner};
use crate::core::files::{atomic_write, clean_input_path, expand_user, Names};
use crate::core::interrupt;
use crate::core::output;
use crate::core::parallel;
use crate::core::progress::Progress;
use crate::core::question::{between, steps, Question};
use crate::core::stage::Place;
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::workers_for_pixels;
use crate::media::pdf::{Cache, Document};

const DEFAULT_DPI: u32 = 150;
const JPEG_QUALITY: u8 = 95;
/// Pixels gardés autour du contenu recadré.
const PADDING: u32 = 10;

struct Settings {
    dpi: u32,
    crop: bool,
    format: Format,
}

/// Retire les bords blancs ; une page vide est gardée entière.
fn crop_white(page: RgbImage) -> RgbImage {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in page.enumerate_pixels() {
        // Les gris très clairs d'un scan comptent comme du blanc.
        if pixel.0.iter().any(|value| *value < 155) {
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
        }
    }
    if right == 0 {
        return page;
    }
    let (left, top) = (left.saturating_sub(PADDING), top.saturating_sub(PADDING));
    let (right, bottom) = (
        (right + PADDING).min(page.width()),
        (bottom + PADDING).min(page.height()),
    );
    image::imageops::crop_imm(&page, left, top, right - left, bottom - top).to_image()
}

fn convert(
    path: &Path,
    base: &Path,
    settings: &Settings,
    names: &Names,
    (workers, show): (usize, bool),
) -> io::Result<Outcome> {
    let document = Document::open(path)?;
    let pages: Vec<usize> = (0..document.pages()).collect();
    let extension = settings.format.extension();
    let base_name = base.file_name().unwrap_or_default().to_string_lossy();
    let workers = workers.min(workers_for_pixels(document.largest_page(settings.dpi)));
    let progress = Mutex::new(show.then(|| Progress::new("Pages", pages.len())));
    let sizes = parallel::map_with(&pages, workers, Cache::new, |cache, index| {
        if interrupt::requested() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Opération interrompue.",
            ));
        }
        let mut page = document.render(*index, settings.dpi, cache)?;
        if settings.crop {
            page = crop_white(page);
        }
        let image = DynamicImage::from(page);
        let data = encode(&image, None, settings.format, Mode::Best(JPEG_QUALITY))?;
        let name = if pages.len() > 1 {
            format!("{base_name}_page_{}.{extension}", index + 1)
        } else {
            format!("{base_name}.{extension}")
        };
        atomic_write(&names.reserve_free(&base.with_file_name(&name)), &data)?;
        if let Ok(Some(progress)) = progress.lock().as_deref_mut() {
            progress.advance(&name);
        }
        Ok(data.len() as u64)
    });
    let size = sizes.into_iter().sum::<io::Result<u64>>()?;
    Ok(Outcome::Done {
        original: file_size(path)?,
        size,
        animated: false,
    })
}

fn ask_settings() -> io::Result<Settings> {
    plain!("\n--- 🎯 PARAMÈTRES DE CONVERSION ---");
    let answer = Question::new("Résolution")
        .hint("En points par pouce : 150 suffit à l'écran, 300 pour imprimer.")
        .default("150")
        .check(&between(1, 2400))
        .text("Résolution en DPI (150 = standard, 300 = haute qualité) [150] : ")?;
    let dpi = match answer.as_str() {
        "" => DEFAULT_DPI,
        text => match text.parse() {
            Ok(dpi @ 1..=2400) => dpi,
            _ => {
                say!("⚠️ Résolution invalide, utilisation de {DEFAULT_DPI} DPI.");
                DEFAULT_DPI
            }
        },
    };
    let crop = ask_yes_no(
        "Recadrer le blanc",
        "Recadrer le blanc autour du contenu ?",
        false,
    )?;
    let format = ask_format(&[Format::Png, Format::Jpeg], Format::name)?;
    Ok(Settings { dpi, crop, format })
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudPDF2Img");
    let answers = steps(|| {
        let inputs = match inputs("pdf2img", arguments, &["pdf"])? {
            Ok(inputs) => inputs,
            Err(code) => return Ok(Err(code)),
        };
        let settings = ask_settings()?;
        let default = output::folder_for("Images de PDF", &inputs.first).unwrap_or_else(|| {
            let neighbour = format!("{}_images", stem(&inputs.first));
            inputs.output_folder("", "_images", &neighbour)
        });
        let shown = default.display().to_string();
        let answer = Question::new("Dossier de sortie")
            .hint("Laissez vide pour garder le dossier proposé.")
            .default(&shown)
            .place(Place::Folder)
            .text(&format!("\n📂 Dossier de sortie [{shown}] : "))?;
        let answer = clean_input_path(&answer);
        let folder = if answer.is_empty() {
            default
        } else {
            std::path::absolute(expand_user(&answer))?
        };
        let count = inputs.files.len();
        let name = settings.format.name();
        let prompt = format!(
            "⚠️  {count} PDF en {name} à {} DPI. Continuer ?",
            settings.dpi
        );
        if !confirm("Convertir", &prompt)? {
            return Ok(Err(0));
        }
        Ok(Ok((inputs, settings, folder)))
    })?;
    let (inputs, settings, folder) = match answers {
        Ok(answers) => answers,
        Err(code) => return Ok(code),
    };
    let count = inputs.files.len();
    // Deux PDF de même nom gardent des pages distinctes.
    let names = Names::default();
    let bases: HashMap<&PathBuf, PathBuf> = inputs
        .files
        .iter()
        .map(|path| (path, names.reserve(&folder.join(stem(path)))))
        .collect();
    let (workers, page_workers) = parallel::split(count, workers_for_pixels(0));
    let stats = process("PDF vers images", &inputs.files, workers, |path| {
        let base = &bases[&path.to_path_buf()];
        convert(path, base, &settings, &names, (page_workers, count == 1))
    });
    Ok(stats.report("PDF convertis", Some(&folder)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn recadrage() {
        let mut page = RgbImage::from_pixel(100, 80, Rgb([255; 3]));
        assert_eq!(crop_white(page.clone()).dimensions(), (100, 80));
        page.put_pixel(50, 5, Rgb([250, 250, 0]));
        page.put_pixel(60, 40, Rgb([0; 3]));
        // Le haut est limité par le bord de la page.
        let cropped = crop_white(page);
        assert_eq!(cropped.dimensions(), (31, 51));
        assert_eq!(cropped.get_pixel(10, 5).0, [250, 250, 0]);
    }
}

//! Modèle de détourage : téléchargement et calcul, sur ce PC.
//!
//! ISNet (« isnet-general-use », licence Apache 2.0) sépare le sujet du décor.
//! Il n'est pas dans le programme : il est téléchargé une fois, puis gardé
//! parmi les réglages.

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use image::{DynamicImage, GrayImage, RgbImage};
use rten_tensor::{AsView, NdTensor};
use sha2::{Digest, Sha256};

use crate::core::files::atomic_write_with;
use crate::core::install::{fetch, setting, settings_file, MODELS};
use crate::core::interrupt;
use crate::core::progress::ByteProgress;
use crate::media::image::resize::{resize, Method};

const NAME: &str = "isnet-general-use.onnx";
const ADDRESS: &str =
    "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx";
const SHA256: &str = "60920e99c45464f2ba57bee2ad08c919a52bbf852739e96947fbb4358c0d964a";
pub const SIZE: u64 = 178_648_008;
/// Côté des images vues par le modèle.
const SIDE: u32 = 1024;
/// Le modèle est sûr de lui à 1 ; en dessous, il n'a vu aucun sujet.
const SEEN: f32 = 0.5;

fn file() -> PathBuf {
    settings_file(MODELS).join(NAME)
}

/// Le modèle est déjà sur ce PC.
pub fn is_ready() -> bool {
    fs::metadata(file()).is_ok_and(|data| data.len() == SIZE)
}

/// Télécharge le modèle ; il n'est mis en place qu'une fois contrôlé.
pub fn download() -> io::Result<()> {
    let _guard = interrupt::guard();
    let progress = ByteProgress::new("Téléchargement", SIZE, true);
    atomic_write_with(&file(), |file| {
        let mut digest = Sha256::new();
        let mut received = Ok(());
        let fetched = fetch(&setting("SUDSUITE_TEST_MODEL", ADDRESS), |stdout| {
            let mut reader = progress.track(stdout).take(SIZE + 1);
            let mut buffer = vec![0; 1 << 16];
            received = loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break Ok(()),
                    Ok(count) => {
                        digest.update(&buffer[..count]);
                        if let Err(error) = file.write_all(&buffer[..count]) {
                            break Err(error);
                        }
                    }
                    Err(error) => break Err(error),
                }
            };
        });
        // Un disque plein arrête aussi curl : sa propre erreur n'explique rien.
        received.and(fetched)?;
        if format!("{:x}", digest.finalize()) != SHA256 {
            return Err(io::Error::other(
                "le fichier reçu ne correspond pas à son empreinte.",
            ));
        }
        Ok(())
    })
}

pub struct Model(rten::Model);

impl Model {
    pub fn load() -> io::Result<Self> {
        let file = file();
        rten::Model::load_file(&file).map(Model).map_err(|error| {
            io::Error::other(format!(
                "Modèle illisible : supprimez {}, puis relancez. ({error})",
                file.display()
            ))
        })
    }

    /// Opacité de chaque pixel, à la taille de l'image ; `None` sans sujet.
    pub fn mask(&self, picture: &RgbImage) -> io::Result<Option<GrayImage>> {
        let stretch = |image: DynamicImage, width, height| {
            resize(image, (Some(width), Some(height)), Method::Stretch)
        };
        let small = stretch(picture.clone().into(), SIDE, SIDE)?.to_rgb8();
        let brightest = small.iter().copied().max().unwrap_or(0).max(1);
        let side = SIDE as usize;
        let input = NdTensor::from_fn([1, 3, side, side], |[_, channel, y, x]| {
            let value = small.as_raw()[(y * side + x) * 3 + channel];
            f32::from(value) / f32::from(brightest) - 0.5
        });
        let failed = |error: &dyn std::fmt::Display| {
            io::Error::other(format!("le modèle a échoué ({error})"))
        };
        let (from, to) = (self.0.input_ids()[0], self.0.output_ids()[0]);
        let [output] = self
            .0
            .run_n(vec![(from, input.view().into())], [to], None)
            .map_err(|error| failed(&error))?;
        let output = output
            .into_tensor::<f32>()
            .ok_or_else(|| failed(&"résultat inattendu"))?
            .into_data();
        let (low, high) = output
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), value| {
                (low.min(*value), high.max(*value))
            });
        if high < SEEN {
            return Ok(None);
        }
        let scale = 255.0 / (high - low).max(f32::EPSILON);
        let pixels = output
            .iter()
            .map(|value| ((value - low) * scale).round() as u8);
        let mask = GrayImage::from_raw(SIDE, SIDE, pixels.collect())
            .ok_or_else(|| failed(&"résultat inattendu"))?;
        stretch(mask.into(), picture.width(), picture.height()).map(|mask| Some(mask.to_luma8()))
    }
}

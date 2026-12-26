//! Moteur de Sud Compressor, sans affichage : il sert au terminal et à la fenêtre.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::Instant;

use image::RgbaImage;

use super::super::batch::Outcome;
use super::super::{file_size, stem};
use crate::core::files::{atomic_write, collect_files, Names};
use crate::core::{interrupt, parallel};
use crate::media::image::save::{encode, Format, Mode};
use crate::media::image::{extension, format_of, read, read_data, workers, Picture};

pub const EXTENSIONS: [&str; 6] = ["png", "jpeg", "jpg", "webp", "mpo", "gif"];
const SUFFIX: &str = "_min";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settings {
    Lossless,
    Lossy { quality: u8, webp: bool },
}

impl Settings {
    fn mode(self) -> Mode {
        match self {
            Settings::Lossless => Mode::Best(100),
            Settings::Lossy { quality, .. } => Mode::Lossy(quality),
        }
    }

    /// Format de sortie d'une image, WebP si la conversion est demandée.
    fn format(self, path: &Path) -> Format {
        if matches!(self, Settings::Lossy { webp: true, .. }) {
            return Format::WebP;
        }
        match Format::of(format_of(path)) {
            format @ (Format::Jpeg | Format::WebP) => format,
            _ => Format::Png,
        }
    }

    pub fn output(self, path: &Path) -> PathBuf {
        path.with_file_name(format!(
            "{}{SUFFIX}.{}",
            stem(path),
            self.format(path).extension()
        ))
    }

    pub fn encode(self, path: &Path) -> io::Result<(Vec<u8>, bool)> {
        let picture = read(path, (None, None))?;
        Ok((self.encode_picture(path, &picture)?, picture.animated))
    }

    fn encode_picture(self, path: &Path, picture: &Picture) -> io::Result<Vec<u8>> {
        encode(
            &picture.image,
            picture.icc.as_deref(),
            self.format(path),
            self.mode(),
        )
    }
}

/// Images à alléger parmi des fichiers et des dossiers.
///
/// Un résultat précédent (`photo_min.jpg` à côté de `photo.png`) est écarté :
/// relancer l'outil sur un dossier ne recompresse pas ses propres sorties.
pub fn find_images(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = collect_files(paths);
    files.retain(|path| EXTENSIONS.contains(&&*extension(path)));
    let key = |path: &Path, stem: &str| path.with_file_name(stem.to_lowercase());
    let sources: HashSet<PathBuf> = files.iter().map(|path| key(path, &stem(path))).collect();
    files.retain(|path| {
        stem(path)
            .strip_suffix(SUFFIX)
            .is_none_or(|source| !sources.contains(&key(path, source)))
    });
    files
}

pub fn total_size(files: &[PathBuf]) -> u64 {
    files.iter().filter_map(|path| file_size(path).ok()).sum()
}

/// Sorties d'un lot : `a.png` et `a.jpg` ne visent jamais le même fichier.
/// Sans `folder`, elles vont à côté des originaux et remplacent un ancien résultat.
pub fn outputs(
    files: &[PathBuf],
    settings: Settings,
    folder: Option<&Path>,
) -> HashMap<PathBuf, PathBuf> {
    let names = Names::default();
    files
        .iter()
        .map(|path| {
            let output = settings.output(path);
            let output = match (folder, output.file_name()) {
                (Some(folder), Some(name)) => names.reserve_free(&folder.join(name)),
                _ => names.reserve(&output),
            };
            (path.clone(), output)
        })
        .collect()
}

/// Compresse une image ; rien n'est écrit si elle n'y gagne pas.
pub fn compress(path: &Path, output: &Path, settings: Settings) -> io::Result<Outcome> {
    let original = file_size(path)?;
    let (data, animated) = settings.encode(path)?;
    let size = data.len() as u64;
    if size >= original {
        return Ok(Outcome::Skipped("Déjà légère"));
    }
    atomic_write(output, &data)?;
    Ok(Outcome::Done {
        original,
        size,
        animated,
    })
}

/// Bilan d'un lot. Les tailles comptent aussi les images déjà optimales.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub total: usize,
    pub done: usize,
    pub skipped: usize,
    pub animated: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub original: u64,
    pub size: u64,
    pub seconds: f64,
    pub interrupted: bool,
}

impl Summary {
    pub fn saved(&self) -> u64 {
        self.original.saturating_sub(self.size)
    }

    fn add(&mut self, path: &Path, result: io::Result<Outcome>) {
        match result {
            Ok(Outcome::Done {
                original,
                size,
                animated,
            }) => {
                self.done += 1;
                self.original += original;
                self.size += size;
                self.animated += usize::from(animated);
            }
            Ok(Outcome::Skipped(_)) => {
                let size = file_size(path).unwrap_or(0);
                self.skipped += 1;
                self.original += size;
                self.size += size;
            }
            Err(error) => self.errors.push((path.to_path_buf(), error.to_string())),
        }
    }
}

/// Part gagnée, en pourcentage entier ; négative si le poids augmente.
pub fn gain(original: u64, size: u64) -> i64 {
    if original == 0 {
        return 0;
    }
    (100.0 * (1.0 - size as f64 / original as f64)).round() as i64
}

pub enum Event {
    /// Image terminée et nombre d'images déjà traitées.
    File(PathBuf, usize),
    End(Summary),
}

/// Traite un lot en arrière-plan. `interrupt::request` l'arrête après les
/// images en cours ; `End` arrive toujours en dernier.
pub fn start(
    files: Vec<PathBuf>,
    settings: Settings,
    folder: Option<PathBuf>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Receiver<Event> {
    let (sender, receiver) = channel();
    // Prise ici : un arrêt demandé juste après l'appel n'est pas perdu.
    let guard = interrupt::guard();
    thread::spawn(move || {
        let _guard = guard;
        let started = Instant::now();
        let outputs = outputs(&files, settings, folder.as_deref());
        let state = std::sync::Mutex::new((0, Summary::default()));
        parallel::map(&files, workers(&files), |path| {
            if interrupt::requested() {
                return;
            }
            let result = compress(path, &outputs[path], settings);
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            state.0 += 1;
            state.1.add(path, result);
            let _ = sender.send(Event::File(path.clone(), state.0));
            drop(state);
            wake();
        });
        let (done, mut summary) = state.into_inner().unwrap_or_else(|e| e.into_inner());
        summary.total = files.len();
        summary.interrupted = done < files.len();
        summary.seconds = started.elapsed().as_secs_f64();
        let _ = sender.send(Event::End(summary));
        wake();
    });
    receiver
}

/// Essai demandé : une image et les réglages à lui appliquer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub path: PathBuf,
    pub settings: Settings,
}

/// Poids obtenu et, pour la fenêtre, images avant et après.
pub struct Trial {
    pub original: u64,
    pub size: u64,
    pub views: Option<Views>,
}

/// L'image entière réduite, et son centre à taille réelle : une image réduite
/// masque les défauts de la compression.
pub struct Views {
    pub whole: [RgbaImage; 2],
    pub detail: [RgbaImage; 2],
}

const VIEW: u32 = 1400;

fn views(before: &image::DynamicImage, data: &[u8]) -> io::Result<Views> {
    let after = read_data(data)?.0.image;
    let whole = |image: &image::DynamicImage| {
        if image.width().max(image.height()) <= VIEW {
            image.to_rgba8()
        } else {
            image.thumbnail(VIEW, VIEW).to_rgba8()
        }
    };
    let detail = |image: &image::DynamicImage| {
        let (width, height) = (image.width().min(VIEW), image.height().min(VIEW));
        let (x, y) = ((image.width() - width) / 2, (image.height() - height) / 2);
        image.crop_imm(x, y, width, height).to_rgba8()
    };
    Ok(Views {
        whole: [whole(before), whole(&after)],
        detail: [detail(before), detail(&after)],
    })
}

/// Essaie des réglages en arrière-plan ; seule la dernière demande compte.
pub struct Trials {
    requests: Sender<Request>,
    results: Receiver<(Request, io::Result<Trial>)>,
    wanted: Option<Request>,
    latest: Option<(Request, io::Result<Trial>)>,
}

impl Trials {
    pub fn new(with_views: bool, wake: impl Fn() + Send + 'static) -> Self {
        let (requests, inbox) = channel::<Request>();
        let (outbox, results) = channel();
        thread::spawn(move || {
            let mut opened: Option<(PathBuf, Picture)> = None;
            while let Ok(mut request) = inbox.recv() {
                while let Ok(newer) = inbox.try_recv() {
                    request = newer;
                }
                let result = attempt(&mut opened, &request, with_views);
                if outbox.send((request, result)).is_err() {
                    return;
                }
                wake();
            }
        });
        Trials {
            requests,
            results,
            wanted: None,
            latest: None,
        }
    }

    /// Demande un essai, sauf s'il est déjà demandé.
    pub fn ask(&mut self, request: Request) {
        if self.wanted.as_ref() != Some(&request) {
            let _ = self.requests.send(request.clone());
            self.wanted = Some(request);
        }
    }

    /// Récupère les essais terminés ; vrai s'il y en a un nouveau.
    pub fn refresh(&mut self) -> bool {
        let newest = self.results.try_iter().last();
        let changed = newest.is_some();
        if changed {
            self.latest = newest;
        }
        changed
    }

    /// Dernier essai de l'image `path`, et s'il correspond à la dernière demande.
    pub fn latest(&self, path: &Path) -> Option<(&io::Result<Trial>, bool)> {
        let (request, result) = self.latest.as_ref()?;
        (request.path == path).then(|| (result, self.wanted.as_ref() == Some(request)))
    }
}

fn attempt(
    opened: &mut Option<(PathBuf, Picture)>,
    request: &Request,
    with_views: bool,
) -> io::Result<Trial> {
    let path = &request.path;
    if opened.as_ref().is_none_or(|(current, _)| current != path) {
        *opened = None;
        *opened = Some((path.clone(), read(path, (None, None))?));
    }
    let Some((_, picture)) = opened else {
        return Err(io::ErrorKind::NotFound.into());
    };
    let data = request.settings.encode_picture(path, picture)?;
    Ok(Trial {
        original: file_size(path)?,
        size: data.len() as u64,
        views: if with_views {
            Some(views(&picture.image, &data)?)
        } else {
            None
        },
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use image::{Rgb, RgbImage};

    use super::*;

    const LOSSY: Settings = Settings::Lossy {
        quality: 40,
        webp: false,
    };

    /// `a.png` (allégeable), `b.jpg` (déjà optimale), `c.png` (abîmée).
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("sudsuite_moteur_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let photo = RgbImage::from_fn(120, 90, |x, y| {
            Rgb([(x * 2) as u8, (y * 2) as u8, (x * y % 251) as u8])
        });
        photo.save(folder.join("a.png")).unwrap();
        let light = encode(&photo.into(), None, Format::Jpeg, Mode::Lossy(5)).unwrap();
        fs::write(folder.join("b.jpg"), light).unwrap();
        fs::write(folder.join("c.png"), b"invalide").unwrap();
        folder
    }

    #[test]
    fn lot_bilan_et_relance() {
        let folder = folder("lot");
        let files = find_images(std::slice::from_ref(&folder));
        assert_eq!(files.len(), 3);
        let events: Vec<Event> = start(files.clone(), LOSSY, None, || ()).iter().collect();
        assert_eq!(events.len(), 4);
        let Some(Event::End(summary)) = events.last() else {
            panic!("bilan attendu en dernier");
        };
        assert_eq!((summary.total, summary.done, summary.skipped), (3, 1, 1));
        assert_eq!(summary.errors.len(), 1);
        assert!(!summary.interrupted);
        let size = |name: &str| fs::metadata(folder.join(name)).unwrap().len();
        assert_eq!(summary.original, size("a.png") + size("b.jpg"));
        assert_eq!(summary.size, size("a_min.png") + size("b.jpg"));
        assert!(!folder.join("b_min.jpg").exists());
        // La sortie n'est pas reprise avec le dossier, mais peut l'être seule.
        assert_eq!(find_images(std::slice::from_ref(&folder)), files);
        assert_eq!(find_images(&[folder.join("a_min.png")]).len(), 1);
        // Dans un dossier commun, un résultat précédent n'est jamais remplacé.
        let results = folder.join("résultats");
        for name in ["a_min.png", "a_min_2.png"] {
            let events = start(files.clone(), LOSSY, Some(results.clone()), || ());
            assert_eq!(events.iter().count(), 4);
            assert!(results.join(name).is_file());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn essai_identique_au_resultat() {
        let folder = folder("essai");
        let path = folder.join("a.png");
        let mut trials = Trials::new(true, || ());
        for quality in [90, 70, 40] {
            trials.ask(Request {
                path: path.clone(),
                settings: Settings::Lossy {
                    quality,
                    webp: false,
                },
            });
        }
        while !trials.latest(&path).is_some_and(|(_, current)| current) {
            trials.refresh();
            thread::sleep(Duration::from_millis(5));
        }
        let trial = trials.latest(&path).unwrap().0.as_ref().unwrap();
        assert_eq!(trial.size, LOSSY.encode(&path).unwrap().0.len() as u64);
        let views = trial.views.as_ref().unwrap();
        assert_eq!(views.whole[1].dimensions(), (120, 90));
        assert_ne!(views.detail[0], views.detail[1]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pourcentage_gagne() {
        assert_eq!(gain(460, 112), 76);
        assert_eq!(gain(100, 130), -30);
        assert_eq!(gain(0, 0), 0);
    }
}

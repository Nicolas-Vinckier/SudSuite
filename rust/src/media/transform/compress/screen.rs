//! Sud Compressor dans un terminal : étapes, avancement et bilan sur un écran.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};

use super::super::questions::quality_risk;
use super::super::{absolute, file_name, parent, Cli};
use super::engine::{
    find_images, gain, start, total_size, Event, Request, Settings, Summary, Trials,
};
use crate::core::console::parse_args;
use crate::core::files::split_paths;
use crate::core::format::{format_duration, format_size_short};
use crate::core::interrupt;
use crate::core::process::open_folder;
use crate::core::screen::{
    bar, header, is_interrupt, keys, Line, Screen, BAD, GOOD, MUTED, SUN, TEXT,
};

const TITLE: &str = "Alléger des images";
const PLACE: &str = "Images / compressor";
const REFRESH: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Source,
    Mode,
    Quality,
    Format,
    Launch,
}

enum Action {
    Stay,
    Quit,
    Launch,
}

struct Form {
    step: Step,
    input: String,
    message: Option<String>,
    source: PathBuf,
    files: Vec<PathBuf>,
    size: u64,
    lossy: bool,
    quality: u8,
    webp: bool,
    trials: Trials,
}

impl Form {
    fn new() -> Self {
        Form {
            step: Step::Source,
            input: String::new(),
            message: None,
            source: PathBuf::new(),
            files: Vec::new(),
            size: 0,
            lossy: true,
            quality: 80,
            webp: true,
            trials: Trials::new(false, || ()),
        }
    }

    fn open(&mut self, paths: &[String]) -> io::Result<()> {
        let paths = absolute(paths)?;
        self.message = None;
        if let Some(missing) = paths.iter().find(|path| !path.exists()) {
            self.message = Some(format!("Introuvable : {}", missing.display()));
            return Ok(());
        }
        let files = find_images(&paths);
        if files.is_empty() {
            self.message = Some("Aucune image PNG, JPEG, WebP ou GIF à cet endroit.".into());
            return Ok(());
        }
        self.source = paths[0].clone();
        self.size = total_size(&files);
        self.files = files;
        self.step = Step::Mode;
        self.try_settings();
        Ok(())
    }

    fn settings(&self) -> Settings {
        if self.lossy {
            Settings::Lossy {
                quality: self.quality,
                webp: self.webp,
            }
        } else {
            Settings::Lossless
        }
    }

    fn try_settings(&mut self) {
        if let Some(path) = self.files.first().cloned() {
            let settings = self.settings();
            self.trials.ask(Request { path, settings });
        }
    }

    fn steps(&self) -> &'static [Step] {
        if self.lossy {
            &[
                Step::Source,
                Step::Mode,
                Step::Quality,
                Step::Format,
                Step::Launch,
            ]
        } else {
            &[Step::Source, Step::Mode, Step::Launch]
        }
    }

    fn go(&mut self, forward: bool) {
        let steps = self.steps();
        let at = steps
            .iter()
            .position(|step| *step == self.step)
            .unwrap_or(0);
        let next = if forward {
            at + 1
        } else {
            at.saturating_sub(1)
        };
        self.step = steps[next.min(steps.len() - 1)];
    }

    fn press(&mut self, key: &KeyEvent) -> io::Result<Action> {
        if is_interrupt(key) {
            return Ok(Action::Quit);
        }
        if self.step == Step::Source {
            match key.code {
                KeyCode::Esc => return Ok(Action::Quit),
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(letter) => self.input.push(letter),
                KeyCode::Enter if matches!(self.input.trim(), "" | "0") => {
                    return Ok(Action::Quit);
                }
                KeyCode::Enter => self.open(&split_paths(&self.input.clone()))?,
                _ => {}
            }
            return Ok(Action::Stay);
        }
        let quality = |change: i16| (i16::from(self.quality) + change).clamp(1, 100) as u8;
        match (key.code, self.step) {
            (KeyCode::Esc | KeyCode::Up | KeyCode::Char('0'), _) => self.go(false),
            (KeyCode::Enter, Step::Launch) => return Ok(Action::Launch),
            (KeyCode::Enter | KeyCode::Down, step) if step != Step::Launch => self.go(true),
            (KeyCode::Left | KeyCode::Right, Step::Mode) => self.lossy = !self.lossy,
            (KeyCode::Left | KeyCode::Right, Step::Format) => self.webp = !self.webp,
            (KeyCode::Left, Step::Quality) => self.quality = quality(-1),
            (KeyCode::Right, Step::Quality) => self.quality = quality(1),
            (KeyCode::PageDown, Step::Quality) => self.quality = quality(-10),
            (KeyCode::PageUp, Step::Quality) => self.quality = quality(10),
            _ => {}
        }
        self.try_settings();
        Ok(Action::Stay)
    }

    fn lines(&self, width: usize) -> Vec<Line> {
        let mut lines = header(TITLE, PLACE, width).to_vec();
        let steps = self.steps();
        let current = steps.iter().position(|step| *step == self.step);
        for (index, step) in steps.iter().enumerate() {
            if Some(index) == current {
                let rows = self.question(*step, width);
                lines.push(Line::new().raised());
                for (row, line) in rows.into_iter().enumerate() {
                    let (mark, label) = if row == 0 {
                        ("›", label(*step))
                    } else {
                        ("", "")
                    };
                    let start = Line::new().bold(format!("{mark:<3}"), SUN);
                    lines.push(join(start.bold(format!("{label:<12}"), TEXT), line).raised());
                }
                lines.push(Line::new().raised());
                lines.push(Line::new());
            } else {
                let answered = Some(index) < current;
                let start = if answered {
                    Line::new().bold("✓  ", GOOD)
                } else {
                    Line::new().add("·  ", MUTED)
                };
                let start = start.add(format!("{:<12}", label(*step)), MUTED);
                let answer = if answered {
                    Line::new().add(self.answer(*step), TEXT)
                } else {
                    Line::new()
                };
                lines.push(join(start, answer));
                if answered && *step == Step::Source {
                    lines.push(
                        Line::new()
                            .add(" ".repeat(15), TEXT)
                            .add(self.count(), MUTED),
                    );
                }
                lines.push(Line::new());
            }
        }
        lines.push(match self.step {
            Step::Source => keys(&[("Entrée", "valider"), ("Échap", "quitter")]),
            Step::Quality => keys(&[
                ("← →", "régler"),
                ("Page ↑ ↓", "par 10"),
                ("Entrée", "valider"),
                ("↑", "revenir"),
            ]),
            Step::Launch => keys(&[("Entrée", "lancer"), ("↑", "revenir")]),
            _ => keys(&[("← →", "changer"), ("Entrée", "valider"), ("↑", "revenir")]),
        });
        lines
    }

    fn count(&self) -> String {
        format!(
            "{}, {}",
            images(self.files.len()),
            format_size_short(self.size)
        )
    }

    fn answer(&self, step: Step) -> String {
        match step {
            Step::Source => self.source.display().to_string(),
            Step::Mode if self.lossy => "Avec perte".into(),
            Step::Mode => "Sans perte".into(),
            Step::Quality => format!("{} sur 100", self.quality),
            Step::Format if self.webp => "Convertir en WebP".into(),
            Step::Format => "Garder le format".into(),
            Step::Launch => String::new(),
        }
    }

    fn question(&self, step: Step, width: usize) -> Vec<Line> {
        let option = |text: &str, chosen: bool| {
            if chosen {
                Line::new().bold(format!("● {text}    "), SUN)
            } else {
                Line::new().add(format!("○ {text}    "), MUTED)
            }
        };
        let mut lines = match step {
            Step::Source => {
                // La fin d'un long chemin est la partie utile à relire.
                let room = width.saturating_sub(17);
                let length = self.input.chars().count();
                let input: String = self
                    .input
                    .chars()
                    .skip(length.saturating_sub(room))
                    .collect();
                let hint = self.message.as_ref().map_or_else(
                    || Line::new().add("Glissez ici une image ou un dossier.", MUTED),
                    |message| Line::new().add(message, BAD),
                );
                return vec![Line::new().add(input, TEXT).add("█", SUN), hint];
            }
            Step::Mode => vec![
                join(
                    option("Avec perte", self.lossy),
                    option("Sans perte", !self.lossy),
                ),
                Line::new().add(
                    if self.lossy {
                        "Bien plus léger, avec une qualité réglable."
                    } else {
                        "L'image reste identique, le gain est plus faible."
                    },
                    TEXT,
                ),
            ],
            Step::Quality => {
                let (risk, description) = quality_risk(self.quality);
                let color = match risk {
                    "FAIBLE" => GOOD,
                    "MODÉRÉ" => SUN,
                    _ => BAD,
                };
                vec![
                    Line::new()
                        .bold(self.quality.to_string(), SUN)
                        .add(" sur 100", TEXT),
                    bar(
                        f64::from(self.quality) / 100.0,
                        width.saturating_sub(17).min(60),
                        SUN,
                    ),
                    Line::new()
                        .add("Risque ", TEXT)
                        .bold(risk.to_lowercase(), color),
                    Line::new().add(description, TEXT),
                ]
            }
            Step::Format => vec![
                join(
                    option("Convertir en WebP", self.webp),
                    option("Garder le format", !self.webp),
                ),
                Line::new().add(
                    "Le WebP est plus léger, mais certains vieux logiciels ne l'ouvrent pas.",
                    TEXT,
                ),
            ],
            Step::Launch => vec![
                Line::new().bold(format!("Alléger {}", images(self.files.len())), SUN),
                Line::new().add(
                    "Résultats à côté des originaux, avec le suffixe _min.",
                    TEXT,
                ),
                Line::new().add(
                    "Les originaux ne changent pas ; un ancien résultat est remplacé.",
                    TEXT,
                ),
            ],
        };
        lines.push(self.trial());
        lines
    }

    /// Poids obtenu sur la première image avec les réglages en cours.
    fn trial(&self) -> Line {
        let Some(path) = self.files.first() else {
            return Line::new();
        };
        let name = file_name(path);
        match self.trials.latest(path) {
            Some((Ok(trial), true)) => {
                let sizes = format!(
                    "Essai sur {name} : {} → {}",
                    format_size_short(trial.original),
                    format_size_short(trial.size)
                );
                let line = Line::new().add(sizes, MUTED);
                match gain(trial.original, trial.size) {
                    gain @ 1.. => line.bold(format!(", {gain} % de moins"), GOOD),
                    _ => line.add(", déjà optimale : elle ne sera pas copiée", MUTED),
                }
            }
            Some((Err(error), true)) => Line::new().add(format!("{name} : {error}"), BAD),
            _ => Line::new().add(format!("Essai sur {name}..."), MUTED),
        }
    }
}

fn label(step: Step) -> &'static str {
    match step {
        Step::Source => "Source",
        Step::Mode => "Mode",
        Step::Quality => "Qualité",
        Step::Format => "Format",
        Step::Launch => "Lancer",
    }
}

fn images(count: usize) -> String {
    format!("{count} image{}", if count > 1 { "s" } else { "" })
}

fn join(mut first: Line, second: Line) -> Line {
    first.append(second);
    first
}

struct Batch {
    total: usize,
    done: usize,
    last: String,
    started: Instant,
}

impl Batch {
    fn lines(&self, width: usize) -> Vec<Line> {
        let mut lines = header(TITLE, PLACE, width).to_vec();
        let elapsed = self.started.elapsed().as_secs_f64();
        let left = elapsed / self.done.max(1) as f64 * (self.total - self.done) as f64;
        let state = if interrupt::requested() {
            "Arrêt après les images en cours...".to_string()
        } else if self.done == 0 {
            "Compression en cours".to_string()
        } else {
            format!("Encore {} environ", format_duration(left))
        };
        let count = format!("{} / {}", self.done, self.total);
        let gap = width.saturating_sub(state.chars().count() + count.len());
        lines.push(
            Line::new()
                .bold(state, TEXT)
                .add(" ".repeat(gap), TEXT)
                .add(count, TEXT),
        );
        lines.push(bar(self.done as f64 / self.total.max(1) as f64, width, SUN));
        lines.push(Line::new().add(&*self.last, MUTED));
        lines.push(Line::new());
        lines.push(keys(&[("Échap", "arrêter")]));
        lines
    }
}

fn outcome(summary: &Summary) -> String {
    let done = summary.done + summary.skipped + summary.errors.len();
    if summary.interrupted {
        format!("Arrêté après {done} images sur {}", summary.total)
    } else {
        format!("Terminé en {}", format_duration(summary.seconds))
    }
}

fn report(summary: &Summary, folder: &Path, width: usize) -> Vec<Line> {
    let mut lines = header(TITLE, PLACE, width).to_vec();
    let complete = !summary.interrupted && summary.errors.is_empty();
    let (mark, color) = if complete { ("✓", GOOD) } else { ("!", SUN) };
    let done = summary.done + summary.skipped + summary.errors.len();
    lines.push(Line::new().bold(format!("{mark} {}", outcome(summary)), color));
    lines.push(bar(done as f64 / summary.total.max(1) as f64, width, color));
    lines.push(Line::new());
    let column = (width / 4).max(12);
    let gained = format!("gagnés, {} %", gain(summary.original, summary.size));
    let before = format!("au lieu de {}", format_size_short(summary.original));
    let figures = [
        (format_size_short(summary.saved()), &*gained, SUN),
        (format_size_short(summary.size), &*before, TEXT),
        (summary.done.to_string(), "allégées", TEXT),
        (summary.skipped.to_string(), "déjà optimales", TEXT),
    ];
    let (mut values, mut labels) = (Line::new(), Line::new());
    for (value, label, color) in figures {
        values = values.bold(format!("{value:<column$}"), color);
        labels = labels.add(format!("{label:<column$}"), MUTED);
    }
    lines.extend([values, labels, Line::new()]);
    if !summary.errors.is_empty() {
        lines.push(Line::new().bold(format!("Non traitées : {}", summary.errors.len()), BAD));
        for (path, error) in summary.errors.iter().take(4) {
            lines.push(Line::new().add(format!("{} : {error}", file_name(path)), TEXT));
        }
        if summary.errors.len() > 4 {
            lines.push(Line::new().add("...", MUTED));
        }
        lines.push(Line::new());
    }
    if summary.animated > 0 {
        let text = format!(
            "Animations réduites à leur première image : {}",
            summary.animated
        );
        lines.extend([Line::new().add(text, SUN), Line::new()]);
    }
    if summary.done > 0 {
        lines.push(Line::new().add("À côté des originaux, avec le suffixe _min :", MUTED));
        lines.push(Line::new().add(folder.display().to_string(), TEXT));
        lines.push(Line::new());
    }
    for (key, action) in [
        ("1", "Ouvrir le dossier"),
        ("2", "Alléger d'autres images"),
        ("0", "Quitter"),
    ] {
        lines.push(
            Line::new()
                .bold(format!("{key}  "), SUN)
                .add(action, TEXT)
                .raised(),
        );
    }
    lines
}

fn follow(screen: &mut Screen, events: &Receiver<Event>, total: usize) -> io::Result<Summary> {
    let mut batch = Batch {
        total,
        done: 0,
        last: String::new(),
        started: Instant::now(),
    };
    loop {
        for event in events.try_iter() {
            match event {
                Event::File(path, done) => {
                    batch.done = done;
                    batch.last = file_name(&path);
                }
                Event::End(summary) => return Ok(summary),
            }
        }
        screen.draw(&batch.lines(screen.width()))?;
        if let Some(key) = screen.key(REFRESH)? {
            if key.code == KeyCode::Esc || is_interrupt(&key) {
                interrupt::request();
            }
        }
    }
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    let cli: Cli = match parse_args("compressor", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let mut form = Form::new();
    if !cli.paths.is_empty() {
        form.open(&cli.paths)?;
        if let Some(message) = &form.message {
            println!("❌ {message}");
            return Ok(1);
        }
    }
    let mut screen = Screen::open()?;
    loop {
        form.trials.refresh();
        screen.draw(&form.lines(screen.width()))?;
        let mut action = Action::Stay;
        // Un chemin collé arrive touche par touche : une seule mise à jour suffit.
        let mut key = screen.key(REFRESH)?;
        while let Some(pressed) = key {
            action = form.press(&pressed)?;
            let more = matches!(action, Action::Stay) && screen.pending();
            key = if more {
                screen.key(Duration::ZERO)?
            } else {
                None
            };
        }
        match action {
            Action::Stay => continue,
            Action::Quit => return Ok(0),
            Action::Launch => {}
        }
        let events = start(form.files.clone(), form.settings(), || ());
        let summary = follow(&mut screen, &events, form.files.len())?;
        let folder = if form.source.is_dir() {
            form.source.clone()
        } else {
            parent(&form.source).to_path_buf()
        };
        let again = loop {
            screen.draw(&report(&summary, &folder, screen.width()))?;
            let Some(key) = screen.key(Duration::from_secs(1))? else {
                continue;
            };
            match key.code {
                _ if is_interrupt(&key) => break false,
                KeyCode::Char('1') => drop(open_folder(&folder)),
                KeyCode::Char('2') => break true,
                KeyCode::Char('0') | KeyCode::Esc => break false,
                _ => {}
            }
        };
        if again {
            form.step = Step::Source;
            form.input.clear();
            continue;
        }
        drop(screen);
        // L'écran disparaît : le résultat reste lisible dans le terminal.
        println!(
            "{} : {} gagnés, {} sur {} allégées. {}",
            outcome(&summary),
            format_size_short(summary.saved()),
            summary.done,
            images(summary.total),
            folder.display()
        );
        return Ok(if summary.interrupted {
            130
        } else {
            u8::from(!summary.errors.is_empty())
        });
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    fn text(lines: &[Line]) -> String {
        lines.iter().map(Line::text).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn parcours_au_clavier() {
        let folder = std::env::temp_dir().join(format!("sudsuite_écran_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let photo = image::RgbImage::from_fn(60, 40, |x, y| image::Rgb([x as u8, y as u8, 9]));
        photo.save(folder.join("vue.png")).unwrap();
        let mut form = Form::new();
        let mut press = |code| {
            let action = form
                .press(&KeyEvent::new(code, KeyModifiers::NONE))
                .unwrap();
            (action, text(&form.lines(90)))
        };
        for letter in "absent".chars() {
            press(KeyCode::Char(letter));
        }
        assert!(press(KeyCode::Enter).1.contains("Introuvable"));
        for _ in 0..6 {
            press(KeyCode::Backspace);
        }
        for letter in format!("\"{}\"", folder.display()).chars() {
            press(KeyCode::Char(letter));
        }
        assert!(press(KeyCode::Enter).1.contains("1 image, "));
        // Sans perte, il n'y a ni qualité ni format à choisir.
        assert!(!press(KeyCode::Right).1.contains("Qualité"));
        press(KeyCode::Left);
        assert!(press(KeyCode::Enter).1.contains("Risque faible"));
        assert!(press(KeyCode::PageDown).1.contains("70 sur 100"));
        press(KeyCode::Enter);
        press(KeyCode::Right);
        assert!(press(KeyCode::Enter).1.contains("Alléger 1 image"));
        assert!(matches!(press(KeyCode::Enter).0, Action::Launch));
        assert!(press(KeyCode::Up).1.contains("● Garder le format"));
        let expected = Settings::Lossy {
            quality: 70,
            webp: false,
        };
        assert_eq!(form.settings(), expected);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn bilan_avec_erreur_et_arret() {
        let summary = Summary {
            total: 48,
            done: 10,
            skipped: 1,
            errors: vec![("c.png".into(), "illisible".into())],
            original: 1000,
            size: 290,
            interrupted: true,
            ..Summary::default()
        };
        let text = text(&report(&summary, Path::new("Photos"), 90));
        for expected in ["Arrêté après 12 images sur 48", "71 %", "c.png : illisible"] {
            assert!(text.contains(expected), "{text}");
        }
    }
}

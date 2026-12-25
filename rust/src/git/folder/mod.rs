//! SudFolder Sync : synchronise deux dossiers, dans un sens ou dans les deux.

mod engine;
mod live;
mod scan;
mod state;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::{Parser, ValueEnum};
use serde_json::Value;

use crate::core::console::{parse_args, print_banner};
use crate::core::files::{expand_user, resolve};
use crate::core::interrupt;
use crate::core::launcher::{data_folder, STATE_FOLDER};
use crate::core::question::{between, is_folder, steps, Question};
use crate::core::stage::Place;
use engine::Job;
use state::Store;

// Même liste que DEFAULT_EXCLUDED_DIRS dans SudGit/folder_sync/models.py.
const EXCLUDED: [&str; 10] = [
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
    STATE_FOLDER,
];
const CONFIG_NAME: &str = "sud_folder_sync_config.json";
const MINIMUM_INTERVAL: u64 = 10;
const DEFAULT_INTERVAL: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Labels {
    left: String,
    right: String,
}

impl Labels {
    fn get(&self, side: Side) -> &str {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Prefer {
    Newer,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Direction {
    Both,
    LeftToRight,
    RightToLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Mode {
    Once,
    Live,
}

#[derive(Parser)]
#[command(about = "Synchronisation de deux dossiers, bidirectionnelle ou à sens unique.")]
struct Cli {
    /// Premier dossier à synchroniser
    left: Option<String>,
    /// Second dossier à synchroniser
    right: Option<String>,
    /// Sens de copie ; en sens unique, la source fait référence et --prefer est ignoré
    #[arg(long)]
    direction: Option<Direction>,
    /// Configuration JSON des libellés (défaut : SudGit/sud_folder_sync_config.json)
    #[arg(long)]
    config: Option<String>,
    /// Mode de lancement
    #[arg(long)]
    mode: Option<Mode>,
    /// Raccourci pour --mode once : un seul scan puis arrêt
    #[arg(long, conflicts_with = "live")]
    once: bool,
    /// Raccourci pour --mode live : boucle continue
    #[arg(long)]
    live: bool,
    /// Intervalle du mode live en secondes (minimum 10)
    #[arg(long, allow_negative_numbers = true)]
    interval: Option<i64>,
    /// Stratégie si les deux fichiers existent mais diffèrent
    #[arg(long, default_value = "newer")]
    prefer: Prefer,
    /// Dossier à ignorer ; peut être répété
    #[arg(long)]
    exclude_dir: Vec<String>,
    /// Mode test : affiche les opérations sans rien modifier
    #[arg(long, visible_alias = "test")]
    dry_run: bool,
    /// Propage les suppressions connues grâce à l'état précédent (à tester d'abord avec --test)
    #[arg(long)]
    delete: bool,
    /// Durée de conservation des fichiers supprimés, en jours
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
    trash_retention_days: u32,
    /// En mode live, rafraîchit une seule ligne de statut
    #[arg(long)]
    compact: bool,
}

fn error(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn normalize_root(text: &str) -> io::Result<PathBuf> {
    resolve(&expand_user(text.trim().trim_matches('"')))
}

fn load_labels(explicit: Option<&str>) -> io::Result<Labels> {
    let path = match explicit {
        Some(path) => expand_user(path),
        None => data_folder("SudGit").join(CONFIG_NAME),
    };
    let default = |key: &str| -> &'static str {
        if key == "left_label" {
            "Gauche"
        } else {
            "Droite"
        }
    };
    if explicit.is_none() && !path.exists() {
        return Ok(Labels {
            left: default("left_label").into(),
            right: default("right_label").into(),
        });
    }
    let unreadable = |cause: String| {
        error(format!(
            "Configuration illisible : {} : {cause}",
            path.display()
        ))
    };
    let data = fs::read(&path).map_err(|cause| unreadable(cause.to_string()))?;
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    let config: Value =
        serde_json::from_slice(data).map_err(|cause| unreadable(cause.to_string()))?;
    let Value::Object(config) = config else {
        return Err(error("La configuration doit être un objet JSON."));
    };
    let label = |key: &str| {
        let value = config.get(key).map_or(Some(default(key)), Value::as_str);
        value
            .filter(|text| !text.trim().is_empty() && !text.contains(char::is_control))
            .map(|text| text.trim().to_string())
            .ok_or_else(|| {
                error("left_label et right_label doivent être des textes non vides sur une ligne.")
            })
    };
    Ok(Labels {
        left: label("left_label")?,
        right: label("right_label")?,
    })
}

fn validate_roots(left: &Path, right: &Path, labels: &Labels) -> io::Result<()> {
    for (root, label) in [(left, &labels.left), (right, &labels.right)] {
        if !root.is_dir() {
            return Err(error(format!(
                "Le dossier {label} n'existe pas : {}",
                root.display()
            )));
        }
    }
    if left == right {
        return Err(error("Les deux dossiers doivent être différents."));
    }
    if left.starts_with(right) || right.starts_with(left) {
        return Err(error("Les deux dossiers ne doivent pas être imbriqués."));
    }
    Ok(())
}

fn root_or_ask(argument: Option<&String>, label: &str) -> io::Result<PathBuf> {
    if let Some(path) = argument.filter(|path| !path.is_empty()) {
        return normalize_root(path);
    }
    loop {
        let answer = Question::new(label)
            .hint("Glissez ici le dossier, ou tapez son chemin.")
            .place(Place::Folder)
            .check(&is_folder)
            .text(&format!("👉 Dossier {label} : "))?;
        if !answer.is_empty() {
            return normalize_root(&answer);
        }
    }
}

fn ask_mode() -> io::Result<Mode> {
    plain!("\nModes :");
    plain!("1. Lancement unique (un seul scan puis arrêt)");
    plain!("2. Live (boucle continue)");
    let options = [
        ("1", "Une fois", "Un seul passage, puis arrêt."),
        ("2", "En continu", "Jusqu'à Ctrl+C."),
    ];
    loop {
        match &*Question::new("Mode").choose("👉 Votre choix (1-2) : ", &options)? {
            "1" => return Ok(Mode::Once),
            "2" => return Ok(Mode::Live),
            _ => say!("❌ Choix invalide."),
        }
    }
}

fn ask_direction(labels: &Labels) -> io::Result<Direction> {
    let Labels { left, right } = labels;
    plain!("\nSens de synchronisation :");
    plain!("1. {left} <-> {right} (bidirectionnel, défaut)");
    plain!("2. {left} -> {right}");
    plain!("3. {right} -> {left}");
    let names = [
        format!("{left} ↔ {right}"),
        format!("{left} → {right}"),
        format!("{right} → {left}"),
    ];
    let options = [
        ("1", &*names[0], "Le fichier le plus récent est gardé."),
        ("2", &*names[1], "La source fait référence."),
        ("3", &*names[2], "La source fait référence."),
    ];
    loop {
        match &*Question::new("Sens").choose("👉 Votre choix (1-3) : ", &options)? {
            "" | "1" => return Ok(Direction::Both),
            "2" => return Ok(Direction::LeftToRight),
            "3" => return Ok(Direction::RightToLeft),
            _ => say!("❌ Choix invalide."),
        }
    }
}

fn valid_interval(seconds: i64) -> u64 {
    u64::try_from(seconds).unwrap_or(0).max(MINIMUM_INTERVAL)
}

fn ask_interval() -> io::Result<u64> {
    let answer = Question::new("Intervalle")
        .hint("En secondes entre deux passages, au moins 10.")
        .default("60")
        .check(&between(10, u32::MAX))
        .text("Intervalle en secondes (défaut 60, minimum 10) : ")?;
    if answer.is_empty() {
        return Ok(DEFAULT_INTERVAL);
    }
    Ok(answer.parse().map(valid_interval).unwrap_or_else(|_| {
        say!("⚠️  Valeur invalide, intervalle réglé à 60s.");
        DEFAULT_INTERVAL
    }))
}

fn print_summary(job: &Job, direction: Direction) {
    let arrow = match direction {
        Direction::Both => "<->",
        Direction::LeftToRight => "->",
        Direction::RightToLeft => "<-",
    };
    plain!(
        "\n🔄 Sens : {} {arrow} {}",
        job.labels.left,
        job.labels.right
    );
    if job.source.is_some() {
        say!("La source fait référence, même si la destination est plus récente.");
    }
    say!("\n⚙️ Comparaison basée sur date de création + date de modification + taille.");
    if job.propagate_deletes {
        say!("⚠️  Propagation des suppressions active, basée sur l'état précédent.");
    } else {
        say!("⚠️  Les suppressions ne sont propagées qu'avec --delete.");
    }
    if job.dry_run {
        say!("🧪 Mode test actif : scan complet, affichage des modifications, aucune copie.");
    }
}

fn synchronize(cli: Cli) -> io::Result<()> {
    let labels = load_labels(cli.config.as_deref())?;
    let explicit_roots = cli.left.is_some() && cli.right.is_some();
    let (left, right, direction, mode, interval, dry_run) = steps(|| {
        let left = root_or_ask(cli.left.as_ref(), &labels.left)?;
        let right = root_or_ask(cli.right.as_ref(), &labels.right)?;
        let direction = match cli.direction {
            Some(direction) => direction,
            None if explicit_roots => Direction::Both,
            None => ask_direction(&labels)?,
        };
        let explicit_mode = match cli.mode {
            _ if cli.once => Some(Mode::Once),
            _ if cli.live => Some(Mode::Live),
            mode => mode,
        };
        let mode = match explicit_mode {
            Some(mode) => mode,
            None => ask_mode()?,
        };
        let interval = match cli.interval {
            Some(seconds) => valid_interval(seconds),
            None if mode == Mode::Live && explicit_mode.is_none() => ask_interval()?,
            None => DEFAULT_INTERVAL,
        };
        let dry_run = cli.dry_run
            || (!explicit_roots && {
                let answer = Question::new("Essai sans copie")
                    .hint("Montre ce qui changerait, sans rien modifier.")
                    .default("n")
                    .yes_no("Mode test sans copie ? (o/N) : ")?;
                matches!(answer.to_lowercase().as_str(), "o" | "oui" | "y" | "yes")
            });
        Ok((left, right, direction, mode, interval, dry_run))
    })?;
    validate_roots(&left, &right, &labels)?;

    let job = Job {
        store: Store::new(data_folder("SudGit").join(STATE_FOLDER), &left, &right),
        left,
        right,
        excluded: EXCLUDED
            .map(String::from)
            .into_iter()
            .chain(cli.exclude_dir)
            .collect(),
        prefer: cli.prefer,
        source: match direction {
            Direction::Both => None,
            Direction::LeftToRight => Some(Side::Left),
            Direction::RightToLeft => Some(Side::Right),
        },
        dry_run,
        propagate_deletes: cli.delete,
        retention_days: cli.trash_retention_days,
        verbose: mode == Mode::Once || !cli.compact,
        labels,
    };
    print_summary(&job, direction);
    let _guard = interrupt::guard();
    let result = match mode {
        Mode::Once => job.run().map(|_| ()),
        Mode::Live => live::run_live(&job, interval, cli.compact),
    };
    if interrupt::requested() {
        say!("\n👋 Arrêt demandé. Fermeture de SudFolder Sync.");
        return Ok(());
    }
    result
}

/// Synchronisation réglée dans la fenêtre.
#[derive(Clone)]
pub struct Request {
    pub left: PathBuf,
    pub right: PathBuf,
    /// Dossier de référence, ou `None` dans les deux sens.
    pub source: Option<Side>,
    /// Secondes entre deux passages, en continu.
    pub interval: Option<u64>,
    pub dry_run: bool,
}

impl Request {
    /// Les messages citent les chemins : la fenêtre n'a ni gauche ni droite.
    fn labels(&self) -> Labels {
        Labels {
            left: self.left.display().to_string(),
            right: self.right.display().to_string(),
        }
    }

    /// Refuse deux dossiers identiques, imbriqués ou introuvables.
    pub fn check(&self) -> io::Result<()> {
        let (left, right) = (resolve(&self.left)?, resolve(&self.right)?);
        validate_roots(&left, &right, &self.labels())
    }

    pub fn run(&self) -> io::Result<()> {
        let labels = self.labels();
        let (left, right) = (resolve(&self.left)?, resolve(&self.right)?);
        validate_roots(&left, &right, &labels)?;
        let job = Job {
            store: Store::new(data_folder("SudGit").join(STATE_FOLDER), &left, &right),
            left,
            right,
            excluded: EXCLUDED.map(String::from).into(),
            prefer: Prefer::Newer,
            source: self.source,
            dry_run: self.dry_run,
            propagate_deletes: false,
            retention_days: 30,
            verbose: false,
            labels,
        };
        let _guard = interrupt::guard();
        let result = match self.interval {
            Some(interval) => live::run_live(&job, interval.max(MINIMUM_INTERVAL), true),
            None => job.run().map(drop),
        };
        if interrupt::requested() {
            return Ok(());
        }
        result
    }
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudFolderSync");
    match parse_args("folder", arguments) {
        Ok(cli) => synchronize(cli).map(|()| 0),
        Err(code) => Ok(code),
    }
}

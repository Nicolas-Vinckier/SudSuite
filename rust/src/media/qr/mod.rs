//! Sud QR Code : crée des QR codes personnalisables.

mod render;

use std::io;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use qrcodegen::QrCodeEcc;

use crate::core::console::{ask_yes_no, parse_args, print_banner};
use crate::core::files::{atomic_write, clean_input_path, expand_user, unique_path};
use crate::core::output;
use crate::core::question::{exists, is_cancel, required, steps, Question};
use crate::core::screen::interactive;
use crate::core::stage::{self, Place};
use crate::media::image::extension;
use crate::media::image::save::{encode, Format, Mode};

const JPEG_QUALITY: u8 = 95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Preset {
    Simple,
    Standard,
    Advanced,
}

/// Correction d'erreur du QR code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "UPPER")]
enum Correction {
    L,
    M,
    Q,
    H,
}

impl Correction {
    const ALL: [Self; 4] = [Self::L, Self::M, Self::Q, Self::H];

    fn level(self) -> QrCodeEcc {
        match self {
            Self::L => QrCodeEcc::Low,
            Self::M => QrCodeEcc::Medium,
            Self::Q => QrCodeEcc::Quartile,
            Self::H => QrCodeEcc::High,
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Self::L => "L - Environ 7 % de correction d'erreur, QR plus léger",
            Self::M => "M - Environ 15 % de correction d'erreur, équilibrée",
            Self::Q => "Q - Environ 25 % de correction d'erreur, recommandée avec un logo",
            Self::H => "H - Environ 30 % de correction d'erreur, personnalisation maximale",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Output {
    Png,
    Webp,
    #[value(alias = "jpg")]
    Jpeg,
}

impl Output {
    fn from_extension(extension: &str) -> Option<Self> {
        Self::from_str(extension, true).ok()
    }

    fn format(self) -> Format {
        match self {
            Self::Png => Format::Png,
            Self::Webp => Format::WebP,
            Self::Jpeg => Format::Jpeg,
        }
    }
}

#[derive(Parser)]
#[command(about = "Crée un QR code fonctionnel et personnalisable.")]
struct Cli {
    /// Texte, URL ou contenu à encoder
    data: Option<String>,
    /// Fichier de sortie [défaut : QR_Codes/qr_code.png]
    #[arg(short, long)]
    output: Option<String>,
    /// Réglages de départ
    #[arg(long, value_enum, default_value = "standard")]
    preset: Preset,
    /// Version fixe du QR code, de 1 à 40
    #[arg(long = "version", value_parser = clap::value_parser!(u8).range(1..=40))]
    qr_version: Option<u8>,
    /// Niveau de correction d'erreur
    #[arg(long, value_enum)]
    error_correction: Option<Correction>,
    /// Taille d'un module en pixels, de 2 à 40
    #[arg(long, value_parser = clap::value_parser!(u32).range(2..=40))]
    box_size: Option<u32>,
    /// Marge autour du QR code en modules, de 0 à 20
    #[arg(long, value_parser = clap::value_parser!(u32).range(0..=20))]
    border: Option<u32>,
    /// Couleur des modules : nom CSS ou hexadécimal
    #[arg(long)]
    fill_color: Option<String>,
    /// Couleur du fond : nom CSS ou hexadécimal
    #[arg(long)]
    back_color: Option<String>,
    /// Fond transparent (PNG et WebP)
    #[arg(long)]
    transparent: bool,
    /// Format de sortie
    #[arg(long, value_enum)]
    format: Option<Output>,
    /// Image à placer au centre
    #[arg(long)]
    logo: Option<String>,
    /// Largeur du logo par rapport au QR code, jusqu'à 0.35
    #[arg(long, value_parser = parse_ratio)]
    logo_ratio: Option<f64>,
    /// Modules arrondis
    #[arg(long)]
    rounded: bool,
    /// Remplace le fichier de sortie s'il existe
    #[arg(long)]
    overwrite: bool,
}

fn parse_ratio(value: &str) -> Result<f64, String> {
    value
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|ratio| *ratio > 0.0 && *ratio <= 0.35)
        .ok_or_else(|| "la taille du logo doit être entre 0 et 0.35".to_string())
}

struct Config {
    data: String,
    output: PathBuf,
    overwrite: bool,
    format: Output,
    correction: Correction,
    version: Option<u8>,
    style: render::Style,
}

impl Config {
    fn new(preset: Preset) -> Self {
        let (correction, box_size, fill) = match preset {
            Preset::Simple => (Correction::M, 10, "#000000"),
            Preset::Standard => (Correction::Q, 12, "#000000"),
            Preset::Advanced => (Correction::H, 14, "#111111"),
        };
        Config {
            data: String::new(),
            output: PathBuf::new(),
            overwrite: false,
            format: Output::Png,
            correction,
            version: None,
            style: render::Style {
                box_size,
                border: 4,
                fill: fill.to_string(),
                background: "#ffffff".to_string(),
                transparent: false,
                rounded: false,
                logo: None,
                logo_ratio: 0.22,
            },
        }
    }
}

fn path(value: &str) -> PathBuf {
    expand_user(&clean_input_path(value))
}

fn ask_data() -> io::Result<String> {
    let data = Question::new("Contenu")
        .hint("Une adresse web, un texte, un accès Wi-Fi, une vCard...")
        .check(&required)
        .text("Contenu du QR code (URL, texte, Wi-Fi, vCard...) : ")?;
    if data.is_empty() {
        return Err(io::Error::other("Aucun contenu à encoder."));
    }
    Ok(data)
}

fn config_from_args(args: Cli) -> io::Result<Config> {
    let mut config = Config::new(args.preset);
    config.data = match args.data.filter(|data| !data.is_empty()) {
        Some(data) => data,
        None => ask_data()?,
    };
    let output = args.output.as_deref().map(path);
    let suffix = output
        .as_deref()
        .and_then(|path| Output::from_extension(&extension(path)));
    config.format = args.format.or(suffix).unwrap_or(config.format);
    config.output = output.unwrap_or_else(|| PathBuf::from("QR_Codes").join("qr_code"));
    if config.output.extension().is_none() {
        config
            .output
            .set_extension(config.format.format().extension());
    }
    config.overwrite = args.overwrite;
    config.version = args.qr_version;
    config.correction = args.error_correction.unwrap_or(config.correction);
    let style = &mut config.style;
    style.box_size = args.box_size.unwrap_or(style.box_size);
    style.border = args.border.unwrap_or(style.border);
    style.fill = args.fill_color.unwrap_or_else(|| style.fill.clone());
    style.background = args.back_color.unwrap_or_else(|| style.background.clone());
    style.transparent = args.transparent;
    style.rounded = args.rounded;
    style.logo = args.logo.as_deref().map(path);
    style.logo_ratio = args.logo_ratio.unwrap_or(style.logo_ratio);
    Ok(config)
}

/// Pose une question jusqu'à une réponse acceptée ; vide, garde `default`.
fn ask_value<T: std::fmt::Display>(
    prompt: &str,
    default: T,
    parse: impl Fn(&str) -> Option<T>,
    expected: &str,
) -> io::Result<T> {
    let shown = default.to_string();
    let hint = format!("Valeur attendue : {expected}.");
    loop {
        let answer = Question::new(prompt)
            .hint(&hint)
            .default(&shown)
            .check(&|answer| {
                if answer.is_empty() || parse(answer).is_some() {
                    return Ok(());
                }
                Err(hint.clone())
            })
            .text(&format!("{prompt} [{shown}] : "))?;
        if answer.is_empty() {
            return Ok(default);
        }
        match parse(&answer) {
            Some(value) => return Ok(value),
            None => say!("Valeur attendue : {expected}."),
        }
    }
}

fn ask_number(prompt: &str, default: u32, minimum: u32, maximum: u32) -> io::Result<u32> {
    let parse = |answer: &str| {
        answer
            .parse()
            .ok()
            .filter(|value| (minimum..=maximum).contains(value))
    };
    ask_value(
        prompt,
        default,
        parse,
        &format!("un nombre entre {minimum} et {maximum}"),
    )
}

/// Choix par numéro parmi des options décrites.
fn ask_option<T: Copy + PartialEq>(
    prompt: &str,
    options: &[(T, &str)],
    default: T,
) -> io::Result<T> {
    if interactive() {
        let numbers: Vec<String> = (1..=options.len()).map(|n| n.to_string()).collect();
        let shown: Vec<_> = numbers
            .iter()
            .zip(options)
            .map(|(number, (_, label))| {
                let (name, detail) = label.split_once(" - ").unwrap_or((label, ""));
                (
                    &**number,
                    match name {
                        "simple" => "Simple",
                        "standard" => "Standard",
                        "advanced" => "Avancé",
                        "png" => "PNG",
                        "webp" => "WebP",
                        "jpeg" | "jpg" => "JPEG",
                        name => name,
                    },
                    detail,
                )
            })
            .collect();
        let position = options.iter().position(|(option, _)| *option == default);
        let default = position.map_or("1", |index| &numbers[index]);
        let answer = Question::new(prompt).default(default).choose("", &shown)?;
        let index = numbers.iter().position(|number| *number == answer);
        return Ok(options[index.unwrap_or(0)].0);
    }
    for (index, (_, label)) in options.iter().enumerate() {
        plain!("{}. {label}", index + 1);
    }
    let position = options
        .iter()
        .position(|(option, _)| *option == default)
        .unwrap_or(0);
    let number = ask_number(prompt, position as u32 + 1, 1, options.len() as u32)?;
    Ok(options[number as usize - 1].0)
}

fn ask_rendering(config: &mut Config) -> io::Result<()> {
    plain!("\n--- Rendu ---");
    let formats = [
        (Output::Png, "png"),
        (Output::Webp, "webp"),
        (Output::Jpeg, "jpeg"),
    ];
    config.format = ask_option("Format", &formats, config.format)?;
    let style = &mut config.style;
    let color = |answer: &str| render::parse_color(answer).ok().map(|_| answer.to_string());
    let expected = "un nom CSS ou une couleur hexadécimale";
    style.fill = ask_value("Couleur du QR", style.fill.clone(), color, expected)?;
    style.background = ask_value("Couleur du fond", style.background.clone(), color, expected)?;
    if config.format != Output::Jpeg {
        style.transparent = ask_yes_no("Fond transparent", "Fond transparent", false)?;
    }
    style.box_size = ask_number("Taille des modules en pixels", style.box_size, 2, 40)?;
    style.border = ask_number("Marge autour du QR", style.border, 0, 20)?;
    plain!("\n--- Fiabilité ---");
    let levels = Correction::ALL.map(|level| (level, level.describe()));
    config.correction = ask_option("Correction d'erreur", &levels, config.correction)?;
    Ok(())
}

fn ask_advanced(config: &mut Config) -> io::Result<()> {
    plain!("\n--- Options avancées ---");
    if ask_yes_no("Version imposée", "Forcer une version QR précise", false)? {
        let minimum = render::matrix(&config.data, config.correction.level(), None)?.version();
        say!("Version minimale pour ce contenu : {}", minimum.value());
        let minimum = u32::from(minimum.value());
        config.version = Some(ask_number("Version QR", minimum, minimum, 40)? as u8);
    }
    config.style.rounded = ask_yes_no("Modules arrondis", "Modules arrondis", false)?;
    config.style.logo = match Question::new("Logo central")
        .hint("Glissez une image, ou laissez vide.")
        .place(Place::File)
        .check(&|answer| {
            if answer.is_empty() {
                return Ok(());
            }
            exists(answer)
        })
        .text("Logo central, vide pour aucun (0 = retour) : ")?
        .trim_matches(['"', '\''])
        .trim()
    {
        "" | "0" => None,
        logo => Some(logo.to_string()),
    }
    .as_deref()
    .map(path);
    if config.style.logo.is_some() {
        config.style.logo_ratio = ask_value(
            "Taille du logo, ratio du QR",
            config.style.logo_ratio,
            |answer| parse_ratio(answer).ok(),
            "un nombre entre 0 et 0.35",
        )?;
        if matches!(config.correction, Correction::L | Correction::M) {
            say!("Conseil : avec un logo, Q ou H est plus fiable.");
            if ask_yes_no(
                "Correction maximale",
                "Passer automatiquement en correction H",
                true,
            )? {
                config.correction = Correction::H;
                // La version choisie peut devenir trop petite.
                config.version = None;
            }
        }
    }
    Ok(())
}

fn ask_config() -> io::Result<Config> {
    let data = ask_data()?;
    plain!("\n--- Niveau de personnalisation ---");
    let presets = [
        (
            Preset::Simple,
            "simple - QR classique, juste le contenu et la sortie",
        ),
        (
            Preset::Standard,
            "standard - couleurs, taille, format et correction d'erreur",
        ),
        (
            Preset::Advanced,
            "advanced - version QR, logo, modules arrondis",
        ),
    ];
    let preset = ask_option("Niveau", &presets, Preset::Standard)?;
    let mut config = Config::new(preset);
    config.data = data;
    if preset != Preset::Simple {
        ask_rendering(&mut config)?;
    }
    if preset == Preset::Advanced {
        ask_advanced(&mut config)?;
    }
    plain!("\n--- Sortie ---");
    let default = output::folder("QR codes").unwrap_or_else(|| "QR_Codes".into());
    let shown = std::path::absolute(&default)?.display().to_string();
    let folder = clean_input_path(
        &Question::new("Dossier de sortie")
            .default(&shown)
            .place(Place::Folder)
            .text("Dossier de sortie [QR_Codes] : ")?,
    );
    let folder = if folder.is_empty() {
        default
    } else {
        path(&folder)
    };
    let name = Question::new("Nom du fichier")
        .default("qr_code")
        .text("Nom du fichier sans extension [qr_code] : ")?;
    let name = if name.is_empty() { "qr_code" } else { &name };
    config.output = folder.join(format!("{name}.{}", config.format.format().extension()));
    config.overwrite = ask_yes_no(
        "Remplacer si présent",
        "Remplacer le fichier s'il existe",
        false,
    )?;
    Ok(config)
}

/// Dessine le QR code que donneraient ces arguments, sans rien enregistrer.
pub fn preview(arguments: &[String]) -> Result<image::DynamicImage, String> {
    let args: Cli = parse_args("qr", arguments).map_err(|_| "Réglage refusé.".to_string())?;
    let config = config_from_args(args).map_err(|error| error.to_string())?;
    render::matrix(&config.data, config.correction.level(), config.version)
        .and_then(|matrix| render::draw(&matrix, &config.style))
        .map_err(|error| error.to_string())
}

fn generate(config: &Config) -> io::Result<PathBuf> {
    if config.style.transparent && config.format == Output::Jpeg {
        return Err(io::Error::other("Le JPEG ne supporte pas la transparence."));
    }
    let matrix = render::matrix(&config.data, config.correction.level(), config.version)?;
    let image = render::draw(&matrix, &config.style)?;
    let data = encode(
        &image,
        None,
        config.format.format(),
        Mode::Best(JPEG_QUALITY),
    )?;
    let output = std::path::absolute(&config.output)?;
    let output = if config.overwrite {
        output
    } else {
        unique_path(&output)
    };
    atomic_write(&output, &data)?;
    Ok(output)
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudQR");
    let args = match parse_args::<Cli>("qr", arguments) {
        Ok(args) => args,
        Err(code) => return Ok(code),
    };
    let config = if arguments.is_empty() {
        steps(ask_config)
    } else {
        config_from_args(args)
    };
    match config.and_then(|config| Ok((generate(&config)?, config.correction))) {
        Ok((output, correction)) => {
            say!("QR code créé : {}", output.display());
            let name = output.file_name().unwrap_or_default().to_string_lossy();
            stage::verdict("QR code créé", &format!("Enregistré sous « {name} »."));
            say!("Correction d'erreur : {}", correction.describe());
            Ok(0)
        }
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof || is_cancel(&error) => {
            Err(error)
        }
        Err(error) => {
            say!("Erreur : {error}");
            Ok(2)
        }
    }
}

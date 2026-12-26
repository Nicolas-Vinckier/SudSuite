//! Outils de SudSuite et points d'entrée des programmes.
//!
//! `sudsuite` réunit toutes les catégories ; `sudmedia`, `sudgit` et
//! `sudsecurity` n'embarquent que les outils de la leur.

#[macro_use]
mod core;
mod git;
mod media;
mod security;
mod window;

use std::process::ExitCode;

use crate::core::console::{print_banner, run_cli};
use crate::core::desktop;
use crate::core::install;
use crate::core::launcher::{launch, Entry, Tool};
use crate::core::screen::interactive;

type Labels = (&'static str, &'static str, &'static str, &'static str);

const IMAGES: &str = "Images";
const DOCUMENTS: &str = "Documents";
const FILES: &str = "Fichiers et dossiers";
const FILMS: &str = "Vidéo et audio";
const SYNC: &str = "Synchronisation";
const SAFETY: &str = "Sécurité";

const MEDIA: &[Entry] = &[
    tool(
        "compressor",
        "Sud Compressor",
        "compresse les images",
        (
            "Alléger des images",
            "alléger",
            "PNG, JPEG, WebP et GIF, avec aperçu du gain",
            IMAGES,
        ),
        media::transform::compress::run,
    ),
    tool(
        "sorting",
        "Sud Sorting",
        "trie les médias par date",
        (
            "Trier ses photos",
            "trier",
            "Par année et par mois de prise de vue",
            IMAGES,
        ),
        media::sorting::run,
    ),
    tool(
        "rename",
        "Sud Rename",
        "renomme les fichiers en masse",
        (
            "Renommer ses photos",
            "renommer",
            "Selon la prise de vue, dans une copie",
            IMAGES,
        ),
        media::rename::run,
    ),
    tool(
        "convert",
        "Sud Convert",
        "convertit les formats d'images",
        (
            "Convertir des images",
            "convertir",
            "PNG, JPEG, WebP, BMP, TIFF ou GIF",
            IMAGES,
        ),
        media::transform::convert::run,
    ),
    tool(
        "resize",
        "Sud Resize",
        "redimensionne les images",
        (
            "Redimensionner des images",
            "redimensionner",
            "Une image ou un dossier entier",
            IMAGES,
        ),
        media::transform::resize::run,
    ),
    tool(
        "master",
        "Sud Master",
        "resize + convert + compress",
        (
            "Tout faire en une fois",
            "tout en un",
            "Redimensionner, convertir et alléger",
            IMAGES,
        ),
        media::transform::master::run,
    ),
    tool(
        "cutout",
        "Sud Cutout",
        "supprime l'arrière-plan des images",
        (
            "Supprimer l'arrière-plan",
            "détourer",
            "Détourage en local, avec un modèle à télécharger",
            IMAGES,
        ),
        media::transform::cutout::run,
    ),
    tool(
        "pdf2img",
        "Sud PDF to Image",
        "PDF vers images",
        (
            "PDF vers images",
            "PDF vers images",
            "Une image par page",
            DOCUMENTS,
        ),
        media::transform::pdf::run,
    ),
    tool(
        "excel2pdf",
        "Sud Excel to PDF",
        "tableurs vers PDF",
        (
            "Tableur vers PDF",
            "tableur vers PDF",
            "Excel ou LibreOffice nécessaire",
            DOCUMENTS,
        ),
        media::excel::run,
    ),
    tool(
        "archive",
        "Sud Archive",
        "compresse/décompresse des dossiers",
        (
            "Compresser ou décompresser",
            "archives",
            "ZIP ou TAR.XZ",
            FILES,
        ),
        media::archive::run,
    ),
    tool(
        "weight",
        "Sud Weight",
        "analyse le poids d'un dossier",
        (
            "Voir ce qui prend de la place",
            "poids",
            "Poids de chaque dossier et plus gros fichiers",
            FILES,
        ),
        media::weight::run,
    ),
    tool(
        "duplicate",
        "Sud Duplicate",
        "détecte les doublons",
        (
            "Trouver les doublons",
            "doublons",
            "Fichiers identiques, mis de côté sans suppression",
            FILES,
        ),
        media::duplicate::run,
    ),
    tool(
        "ocr",
        "Sud OCR",
        "extrait le texte des documents",
        (
            "Extraire le texte",
            "extraire le texte",
            "Images et PDF ; Tesseract pour les scans",
            DOCUMENTS,
        ),
        media::ocr::run,
    ),
    tool(
        "docx",
        "Sud DOCX Optimizer",
        "allège les documents Word",
        (
            "Alléger un document Word",
            "alléger un Word",
            "Réduit le poids des images qu'il contient",
            DOCUMENTS,
        ),
        media::docx::run,
    ),
    tool(
        "qr",
        "Sud QR Code",
        "génère des QR codes",
        (
            "Créer un QR code",
            "QR code",
            "Adresse web, texte ou Wi-Fi",
            IMAGES,
        ),
        media::qr::run,
    ),
    tool(
        "video",
        "Sud Video",
        "allège les vidéos et les sons",
        (
            "Alléger des vidéos",
            "alléger des vidéos",
            "Vidéos et sons ; FFmpeg nécessaire",
            FILMS,
        ),
        media::transform::video::compress,
    ),
    tool(
        "transcode",
        "Sud Transcode",
        "convertit les vidéos et les sons",
        (
            "Convertir vidéos et sons",
            "convertir vidéos et sons",
            "MP4, MKV, WebM, MP3, M4A, WAV ou FLAC",
            FILMS,
        ),
        media::transform::video::convert,
    ),
    tool(
        "sound",
        "Sud Sound",
        "extrait le son des vidéos",
        (
            "Extraire le son",
            "extraire le son",
            "La bande sonore d'une vidéo, en MP3 ou autre",
            FILMS,
        ),
        media::transform::video::extract,
    ),
];

const GIT: &[Entry] = &[
    tool(
        "git",
        "SudGit Sync",
        "synchronise vos dépôts Git",
        (
            "Mettre à jour ses dépôts Git",
            "dépôts Git",
            "Sans perdre le travail en cours",
            SYNC,
        ),
        git::repos::run,
    ),
    tool(
        "folder",
        "SudFolder Sync",
        "synchronise deux dossiers",
        (
            "Synchroniser deux dossiers",
            "deux dossiers",
            "Une fois ou en continu",
            SYNC,
        ),
        git::folder::run,
    ),
];

const SECURITY: &[Entry] = &[
    tool(
        "vault",
        "Sud Vault Sync",
        "chiffre et synchronise vers le cloud",
        (
            "Chiffrer un dossier",
            "chiffrer",
            "Avant de l'envoyer dans le cloud",
            SAFETY,
        ),
        security::vault::run,
    ),
    tool(
        "integrity",
        "Sud Integrity",
        "manifeste et vérification d'empreintes",
        (
            "Contrôler un dossier",
            "contrôler",
            "Vérifie qu'aucun fichier n'a changé",
            SAFETY,
        ),
        security::integrity::run,
    ),
];

const PACKAGES: &[Entry] = &[
    menu(
        "media",
        "SudMedia",
        "Images, vidéos, documents et archives",
        MEDIA,
    ),
    menu(
        "git",
        "SudGit",
        "Synchronisation de dépôts Git et de dossiers",
        GIT,
    ),
    menu(
        "security",
        "SudSecurity",
        "Chiffrement et contrôle d'intégrité",
        SECURITY,
    ),
];

const fn tool(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    (label, short, detail, group): Labels,
    run: core::launcher::Run,
) -> Entry {
    Entry {
        key,
        title,
        description,
        label,
        short,
        detail,
        group,
        tool: Tool::Run(run),
    }
}

const fn menu(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    entries: &'static [Entry],
) -> Entry {
    Entry {
        key,
        title,
        description,
        label: title,
        short: title,
        detail: description,
        group: "",
        tool: Tool::Menu(entries),
    }
}

/// Programme complet : menu des catégories, puis des outils.
pub fn sudsuite() -> ExitCode {
    start("SudSuite", "sudsuite", PACKAGES)
}

pub fn sudmedia() -> ExitCode {
    start("SudMedia", "sudmedia", MEDIA)
}

pub fn sudgit() -> ExitCode {
    start("SudGit", "sudgit", GIT)
}

pub fn sudsecurity() -> ExitCode {
    start("SudSecurity", "sudsecurity", SECURITY)
}

/// Fenêtre Windows, avec tous les outils.
pub fn fenetre() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = arguments.iter().filter_map(|word| word.to_str()).collect();
    match words[..] {
        // La mise à jour vérifie ainsi que le nouveau programme démarre.
        ["--version"] => {
            println!("{} {}", desktop::PROGRAM, install::VERSION);
            ExitCode::SUCCESS
        }
        ["--install"] => ExitCode::from(run_cli(|| {
            let program = desktop::install(true)?;
            say!("✅ SudSuite est installé : {}", program.display());
            Ok(0)
        })),
        // Commandes lancées par « Applications installées » dans Windows.
        ["--uninstall", "--quiet"] => {
            ExitCode::from(run_cli(|| Ok(u8::from(!desktop::uninstall(false)?))))
        }
        ["--uninstall", "--quiet", "--all"] => {
            ExitCode::from(run_cli(|| Ok(u8::from(!desktop::uninstall(true)?))))
        }
        ["--uninstall"] => window::uninstall(),
        _ => window::run(PACKAGES),
    }
}

fn start(title: &str, program: &'static str, entries: &'static [Entry]) -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    install::clean();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let code = run_cli(|| match words[..] {
        ["-V" | "--version"] => {
            println!("{program} {}", install::VERSION);
            Ok(0)
        }
        ["install"] => install::install(program),
        ["uninstall"] => install::uninstall(program),
        ["update"] => install::update(program).map(install::Update::code),
        _ => {
            if arguments.is_empty() && !interactive() {
                print_banner(title);
            }
            launch(title, entries, program, &arguments)
        }
    });
    ExitCode::from(code)
}

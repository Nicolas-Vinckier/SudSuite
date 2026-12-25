//! Outils de SudSuite et points d'entrée des programmes.
//!
//! `sudsuite` réunit toutes les catégories ; `sudmedia`, `sudgit` et
//! `sudsecurity` n'embarquent que les outils de la leur.

mod core;
mod git;
mod media;
mod security;
mod window;

use std::process::ExitCode;

use crate::core::console::{print_banner, run_cli};
use crate::core::launcher::{launch, Entry, Tool};

const MEDIA: &[Entry] = &[
    tool(
        "compressor",
        "Sud Compressor",
        "compresse les images",
        media::transform::compress::run,
    ),
    tool(
        "sorting",
        "Sud Sorting",
        "trie les médias par date",
        media::sorting::run,
    ),
    tool(
        "rename",
        "Sud Rename",
        "renomme les fichiers en masse",
        media::rename::run,
    ),
    tool(
        "convert",
        "Sud Convert",
        "convertit les formats d'images",
        media::transform::convert::run,
    ),
    tool(
        "resize",
        "Sud Resize",
        "redimensionne les images",
        media::transform::resize::run,
    ),
    tool(
        "master",
        "Sud Master",
        "resize + convert + compress",
        media::transform::master::run,
    ),
    tool(
        "pdf2img",
        "Sud PDF to Image",
        "PDF vers images",
        media::transform::pdf::run,
    ),
    tool(
        "excel2pdf",
        "Sud Excel to PDF",
        "tableurs vers PDF",
        media::excel::run,
    ),
    tool(
        "archive",
        "Sud Archive",
        "compresse/décompresse des dossiers",
        media::archive::run,
    ),
    tool(
        "weight",
        "Sud Weight",
        "analyse le poids d'un dossier",
        media::weight::run,
    ),
    tool(
        "duplicate",
        "Sud Duplicate",
        "détecte les doublons",
        media::duplicate::run,
    ),
    tool(
        "ocr",
        "Sud OCR",
        "extrait le texte des documents",
        media::ocr::run,
    ),
    tool(
        "docx",
        "Sud DOCX Optimizer",
        "allège les documents Word",
        media::docx::run,
    ),
    tool("qr", "Sud QR Code", "génère des QR codes", media::qr::run),
];

const GIT: &[Entry] = &[
    tool(
        "git",
        "SudGit Sync",
        "synchronise vos dépôts Git",
        git::repos::run,
    ),
    tool(
        "folder",
        "SudFolder Sync",
        "synchronise deux dossiers",
        git::folder::run,
    ),
];

const SECURITY: &[Entry] = &[
    tool(
        "vault",
        "Sud Vault Sync",
        "chiffre et synchronise vers le cloud",
        security::vault::run,
    ),
    tool(
        "integrity",
        "Sud Integrity",
        "manifeste et vérification d'empreintes",
        security::integrity::run,
    ),
];

const PACKAGES: &[Entry] = &[
    menu(
        "media",
        "SudMedia",
        "Images, documents, archives et OCR",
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
    run: core::launcher::Run,
) -> Entry {
    Entry {
        key,
        title,
        description,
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
        tool: Tool::Menu(entries),
    }
}

/// Programme complet : menu des catégories, puis des outils.
pub fn sudsuite() -> ExitCode {
    start("SudSuite", PACKAGES)
}

pub fn sudmedia() -> ExitCode {
    start("SudMedia", MEDIA)
}

pub fn sudgit() -> ExitCode {
    start("SudGit", GIT)
}

pub fn sudsecurity() -> ExitCode {
    start("SudSecurity", SECURITY)
}

/// Fenêtre Windows ; à ce stade, seul « Alléger des images » y est disponible.
pub fn fenetre() -> ExitCode {
    window::run()
}

fn start(title: &str, entries: &[Entry]) -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let code = run_cli(|| {
        if arguments.is_empty() {
            print_banner(title);
        }
        launch(title, entries, &arguments)
    });
    ExitCode::from(code)
}

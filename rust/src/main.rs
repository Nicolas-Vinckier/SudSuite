//! Point d'entrée unique de SudSuite.
//!
//! ```text
//! sudsuite                      menu principal
//! sudsuite media                menu de SudMedia
//! sudsuite media weight ...     lance directement un outil
//! sudsuite --list               liste les packages
//! ```

mod core;
mod media;
mod security;

use std::process::ExitCode;

use crate::core::console;
use crate::core::launcher::{launch, Entry, Tool};

const MEDIA: &[Entry] = &[
    python(
        "compressor",
        "Sud Compressor",
        "compresse les images",
        "SudMedia.image_compressor",
    ),
    python(
        "sorting",
        "Sud Sorting",
        "trie les médias par date",
        "SudMedia.image_sorting",
    ),
    python(
        "rename",
        "Sud Rename",
        "renomme les fichiers en masse",
        "SudMedia.image_renamer",
    ),
    python(
        "convert",
        "Sud Convert",
        "convertit les formats d'images",
        "SudMedia.image_converter",
    ),
    python(
        "resize",
        "Sud Resize",
        "redimensionne les images",
        "SudMedia.image_resizer",
    ),
    python(
        "master",
        "Sud Master",
        "resize + convert + compress",
        "SudMedia.image_master",
    ),
    python(
        "pdf2img",
        "Sud PDF to Image",
        "PDF vers images",
        "SudMedia.pdf_to_image",
    ),
    python(
        "excel2pdf",
        "Sud Excel to PDF",
        "tableurs vers PDF",
        "SudMedia.excel_to_pdf",
    ),
    python(
        "archive",
        "Sud Archive",
        "compresse/décompresse des dossiers",
        "SudMedia.folder_compressor",
    ),
    rust(
        "weight",
        "Sud Weight",
        "analyse le poids d'un dossier",
        media::weight::run,
    ),
    python(
        "duplicate",
        "Sud Duplicate",
        "détecte les doublons",
        "SudMedia.sud_duplicate",
    ),
    python(
        "ocr",
        "Sud OCR",
        "extrait le texte des documents",
        "SudMedia.sud_ocr",
    ),
    python(
        "docx",
        "Sud DOCX Optimizer",
        "allège les documents Word",
        "SudMedia.docx_optimizer",
    ),
    python(
        "qr",
        "Sud QR Code",
        "génère des QR codes",
        "SudMedia.qr_code_generator",
    ),
];

const GIT: &[Entry] = &[
    python(
        "git",
        "SudGit Sync",
        "synchronise vos dépôts Git",
        "SudGit.sud_git_sync",
    ),
    python(
        "folder",
        "SudFolder Sync",
        "synchronise deux dossiers",
        "SudGit.sud_folder_sync",
    ),
];

const SECURITY: &[Entry] = &[
    python(
        "vault",
        "Sud Vault Sync",
        "chiffre et synchronise vers le cloud",
        "SudSecurity.sud_vault_sync",
    ),
    rust(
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

const fn rust(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    run: core::launcher::Run,
) -> Entry {
    Entry {
        key,
        title,
        description,
        tool: Tool::Rust(run),
    }
}

/// Outil pas encore porté : le menu lance sa version Python.
const fn python(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    module: &'static str,
) -> Entry {
    Entry {
        key,
        title,
        description,
        tool: Tool::Python(module),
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

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let code = console::run_cli(|| {
        if arguments.is_empty() {
            console::print_banner("SudSuite");
        }
        launch("SudSuite", PACKAGES, &arguments)
    });
    ExitCode::from(code)
}

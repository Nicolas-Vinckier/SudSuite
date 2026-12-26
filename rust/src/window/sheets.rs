//! Réglages de chaque outil, avec leurs explications.

use std::path::{Path, PathBuf};

use super::form::{Choice, Field, Input, Run, Sheet, Values, Want};
use super::parts::{files, quoted, shape};
use super::tool::Words;
use crate::core::files::unique_path;
use crate::core::output;
use crate::core::stage::Answers;
use crate::media::sorting::{Order, Setup};
use crate::media::transform::video;
use crate::media::{
    archive, docx, duplicate, excel, ocr, qr, rename, transform, weight, MEDIA_EXTENSIONS,
};
use crate::security::integrity;

const RESULTS: &str = "*";
const ORIGINALS: &str = "Vos originaux ne changent pas.";

pub fn find(key: &str) -> Option<&'static Sheet> {
    SHEETS.iter().find(|sheet| sheet.key == key)
}

fn always(_: &mut Values, _: &mut Vec<PathBuf>) {}

fn silent() -> Option<&'static str> {
    None
}

/// Lance un outil avec ces arguments, comme dans un terminal.
fn command(run: fn(&[String]) -> std::io::Result<u8>, arguments: Vec<String>) -> Run {
    Box::new(move || run(&arguments))
}

fn paths(choice: &Choice) -> Vec<String> {
    let sources = choice.sources.iter();
    sources.map(|path| path.display().to_string()).collect()
}

fn answers(answers: &[(&str, &str)]) -> Answers {
    let pair = |(label, answer): &(&str, &str)| (label.to_string(), answer.to_string());
    answers.iter().map(pair).collect()
}

/// `--option valeur`, si une valeur est donnée.
fn option(arguments: &mut Vec<String>, name: &str, value: &str) {
    if !value.is_empty() {
        arguments.push(format!("{name}={value}"));
    }
}

/// Nombre entier attendu dans un réglage, ou rien s'il est vide.
fn number(choice: &Choice, key: &str, name: &str, max: u32) -> Result<Option<u32>, String> {
    let text = choice.values.get(key);
    if text.is_empty() {
        return Ok(None);
    }
    match text.parse() {
        Ok(number) if (1..=max).contains(&number) => Ok(Some(number)),
        _ => Err(format!("{name} : un nombre entre 1 et {max} est attendu.")),
    }
}

/// Où vont les résultats, pour le résumé.
fn destination(choice: &Choice, task: &str) -> String {
    match choice.values.get("sortie") {
        "" => usual(task),
        folder => format!("dans {}", quoted(Path::new(folder))),
    }
}

/// Où vont les résultats sans autre choix.
fn usual(task: &str) -> String {
    match output::chosen() {
        Some(_) => format!("dans «\u{a0}{task}\u{a0}» de votre dossier de résultats"),
        None => "à côté des originaux".into(),
    }
}

/// Dossier choisi ; vide si l'outil connaît celui des résultats, sinon celui
/// des originaux.
fn beside(choice: &Choice) -> String {
    let first = choice.first();
    match (choice.values.get("sortie"), output::chosen()) {
        ("", None) if first.is_dir() => first.display().to_string(),
        ("", None) => first.parent().unwrap_or(first).display().to_string(),
        (folder, _) => folder.into(),
    }
}

const OUTPUT: Field = Field::new(
    "sortie",
    "Enregistrer dans",
    "Le dossier qui recevra les résultats. Sans choix, SudSuite utilise celui de vos réglages.",
    Input::Folder(RESULTS),
    "",
);

const FORMATS: &str =
    "JPEG : photos à envoyer, léger. PNG : captures et logos, sans perte. WebP : \
                       le plus léger, pour le web. BMP et TIFF : logiciels anciens ou imprimeurs.";

const WIDTH: Field = Field::new(
    "largeur",
    "Largeur",
    "En pixels. Un écran courant fait 1920 pixels de large. Laissez la hauteur vide pour garder \
     les proportions.",
    Input::Number("pixels"),
    "",
);
const HEIGHT: Field = Field::new(
    "hauteur",
    "Hauteur",
    "En pixels. Vide, elle est calculée à partir de la largeur.",
    Input::Number("pixels, ou vide"),
    "",
);
const METHOD: Field = Field::new(
    "méthode",
    "Si les proportions diffèrent",
    "Recadrer coupe les bords. Bandes garde l'image entière et complète avec du transparent. \
     Étirer déforme l'image.",
    Input::Choice(&[
        ("1", "Recadrer", None),
        ("2", "Bandes", None),
        ("3", "Étirer", None),
    ]),
    "1",
);

fn both_sides(choice: &Choice) -> bool {
    !choice.values.get("largeur").is_empty() && !choice.values.get("hauteur").is_empty()
}

/// Dimensions choisies, pour le résumé.
fn dimensions(choice: &Choice) -> Result<String, String> {
    let width = number(choice, "largeur", "Largeur", 65535)?;
    let height = number(choice, "hauteur", "Hauteur", 65535)?;
    match (width, height) {
        (None, None) => Err("Indiquez une largeur ou une hauteur.".into()),
        (Some(width), None) => Ok(format!("{width} pixels de large")),
        (None, Some(height)) => Ok(format!("{height} pixels de haut")),
        (Some(width), Some(height)) => Ok(format!("{width} × {height} pixels")),
    }
}

const fn images(kinds: &'static [&'static str]) -> Want {
    Want {
        title: "Déposez des images ou un dossier",
        detail: "PNG, JPEG, WebP, BMP, TIFF ou SVG",
        kinds,
        file: true,
        folder: true,
        many: true,
        count: Some(true),
    }
}

const fn documents(
    title: &'static str,
    detail: &'static str,
    kinds: &'static [&'static str],
) -> Want {
    Want {
        title,
        detail,
        kinds,
        file: true,
        folder: true,
        many: true,
        count: Some(true),
    }
}

const fn folder(title: &'static str, detail: &'static str) -> Want {
    Want {
        title,
        detail,
        kinds: &[],
        file: false,
        folder: true,
        many: false,
        count: None,
    }
}

const CONVERTED: Words = Words::new("Convertie", "converties");

const fn films(title: &'static str, kinds: &'static [&'static str]) -> Want {
    documents(title, "MP4, MOV, MKV, AVI, WebM, MP3, WAV...", kinds)
}

fn without_ffmpeg() -> Option<&'static str> {
    (!video::is_available()).then_some(
        "FFmpeg n'est pas installé. Il est gratuit : dans un terminal, tapez « winget install \
         Gyan.FFmpeg.Essentials », puis rouvrez SudSuite.",
    )
}

/// Format choisi pour une vidéo ou un son.
const fn media_format(help: &'static str, input: Input, default: &'static str) -> Field {
    Field::new("format", "Nouveau format", help, input, default)
}

static SHEETS: &[Sheet] = &[
    Sheet {
        key: "video",
        detail: "Une copie plus légère, en MP4 pour les vidéos et en M4A pour les sons.",
        words: Words {
            skipped: ("Déjà léger", "déjà légers"),
            ..Words::new("Allégé", "allégés")
        },
        fields: &[
            Field::new(
                "qualité",
                "Qualité",
                "Équilibrée convient à la plupart des vidéos. Fidèle garde plus de détails. \
                 Légère donne le plus petit fichier, avec une perte visible.",
                Input::Choice(&[
                    ("1", "Fidèle", None),
                    ("2", "Équilibrée", None),
                    ("3", "Légère", None),
                ]),
                "2",
            ),
            Field::new(
                "définition",
                "Taille maximale de l'image",
                "Réduire l'image allège beaucoup. 1080p convient à une télévision, 720p à un \
                 téléphone. Une vidéo plus petite n'est jamais agrandie.",
                Input::Choice(&[
                    ("1", "Inchangée", None),
                    ("2", "1080p", None),
                    ("3", "720p", None),
                    ("4", "480p", None),
                ]),
                "1",
            ),
        ],
        want: |_| {
            Some(films(
                "Déposez des vidéos, des sons ou un dossier",
                &video::EXTENSIONS,
            ))
        },
        action: |_| "Alléger",
        plan: |choice| {
            Ok(format!(
                "Une copie allégée de {}, {}. {ORIGINALS}",
                files(choice.count),
                destination(choice, "Vidéos et sons allégés")
            ))
        },
        launch: |choice| {
            let known = [
                ("Qualité", choice.values.get("qualité")),
                ("Définition", choice.values.get("définition")),
                ("Continuer", "o"),
            ];
            (answers(&known), command(video::compress, paths(choice)))
        },
        warning: without_ffmpeg,
        prepare: always,
    },
    Sheet {
        key: "transcode",
        detail: "Pour lire vos vidéos et vos sons partout.",
        words: Words {
            skipped: ("Déjà converti", "déjà convertis"),
            ..Words::new("Converti", "convertis")
        },
        fields: &[media_format(
            "MP4 s'ouvre partout. MKV garde l'image d'origine le plus souvent. WebM est fait pour \
             le web, mais long à créer. MP3, M4A, WAV et FLAC ne gardent que le son.",
            Input::Choice(&[
                ("1", "MP4", None),
                ("2", "MKV", None),
                ("3", "WebM", None),
                ("4", "MP3", None),
                ("5", "M4A", None),
                ("6", "WAV", None),
                ("7", "FLAC", None),
            ]),
            "1",
        )],
        want: |_| {
            Some(films(
                "Déposez des vidéos, des sons ou un dossier",
                &video::EXTENSIONS,
            ))
        },
        action: |_| "Convertir",
        plan: |choice| {
            let format = ["MP4", "MKV", "WebM", "MP3", "M4A", "WAV", "FLAC"];
            let index: usize = choice.values.get("format").parse().unwrap_or(1);
            Ok(format!(
                "{} en {}, {}. {ORIGINALS}",
                files(choice.count),
                format[index - 1],
                destination(choice, "Vidéos et sons convertis")
            ))
        },
        launch: |choice| {
            let known = [("Format", choice.values.get("format")), ("Continuer", "o")];
            (answers(&known), command(video::convert, paths(choice)))
        },
        warning: without_ffmpeg,
        prepare: always,
    },
    Sheet {
        key: "sound",
        detail: "La bande sonore de vos vidéos, dans un fichier à part.",
        words: Words::new("Extrait", "extraits"),
        fields: &[media_format(
            "MP3 se lit partout. M4A garde le plus souvent le son d'origine, sans perte. WAV et \
             FLAC sont bien plus lourds, pour un logiciel de montage.",
            Input::Choice(&[
                ("1", "MP3", None),
                ("2", "M4A", None),
                ("3", "WAV", None),
                ("4", "FLAC", None),
            ]),
            "1",
        )],
        want: |_| {
            Some(documents(
                "Déposez des vidéos ou un dossier",
                "MP4, MOV, MKV, AVI, WebM...",
                &video::VIDEOS,
            ))
        },
        action: |_| "Extraire",
        plan: |choice| {
            Ok(format!(
                "Le son de {}, {}. {ORIGINALS}",
                files(choice.count),
                destination(choice, "Sons extraits")
            ))
        },
        launch: |choice| {
            let known = [("Format", choice.values.get("format")), ("Continuer", "o")];
            (answers(&known), command(video::extract, paths(choice)))
        },
        warning: without_ffmpeg,
        prepare: always,
    },
    Sheet {
        key: "convert",
        detail: "Pour ouvrir ou envoyer vos images partout.",
        words: Words {
            skipped: ("Déjà convertie", "déjà converties"),
            ..CONVERTED
        },
        fields: &[Field::new(
            "format",
            "Nouveau format",
            FORMATS,
            Input::Choice(&[
                ("2", "JPEG", None),
                ("1", "PNG", None),
                ("3", "WebP", None),
                ("4", "BMP", None),
                ("5", "TIFF", None),
                ("6", "GIF", None),
            ]),
            "2",
        )],
        want: |_| Some(images(&transform::convert::EXTENSIONS)),
        action: |_| "Convertir",
        plan: |choice| {
            let format = ["PNG", "JPEG", "WebP", "BMP", "TIFF", "GIF"];
            let index: usize = choice.values.get("format").parse().unwrap_or(1);
            let place = destination(choice, "Images converties");
            Ok(format!(
                "{} en {}, {place}. {ORIGINALS}",
                files(choice.count),
                format[index - 1]
            ))
        },
        launch: |choice| {
            let known = [("Format", choice.values.get("format")), ("Convertir", "o")];
            (
                answers(&known),
                command(transform::convert::run, paths(choice)),
            )
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "cutout",
        detail: "Le sujet reste, le décor disparaît. Tout se fait sur ce PC.",
        words: Words {
            skipped: ("Ignorée", "ignorées"),
            ..Words::new("Détourée", "détourées")
        },
        fields: &[Field::new(
            "fond",
            "Nouveau fond",
            "Transparent : pour poser le sujet sur une autre image, en PNG. Blanc : pour une \
             annonce ou un document, en JPEG, plus léger.",
            Input::Choice(&[("1", "Transparent", None), ("2", "Blanc", None)]),
            "1",
        )],
        want: |_| Some(images(&transform::cutout::EXTENSIONS)),
        action: |_| "Détourer",
        plan: |choice| {
            let kind = ["un fond transparent", "un fond blanc"];
            let white = choice.values.is("fond", "2");
            Ok(format!(
                "{} sur {}, {}. {ORIGINALS}",
                files(choice.count),
                kind[usize::from(white)],
                destination(choice, "Images détourées")
            ))
        },
        launch: |choice| {
            let known = [
                ("Fond", choice.values.get("fond")),
                // Annoncé sur la page : lancer vaut accord.
                ("Télécharger", "o"),
                ("Détourer", "o"),
            ];
            (
                answers(&known),
                command(transform::cutout::run, paths(choice)),
            )
        },
        warning: || {
            (!transform::cutout::is_ready()).then_some(
                "La première fois, SudSuite télécharge le modèle de détourage : 170 Mo, depuis \
                 GitHub. Vos images, elles, restent sur ce PC.",
            )
        },
        prepare: always,
    },
    Sheet {
        key: "resize",
        detail: "Une copie à la bonne taille, enregistrée en PNG.",
        words: Words::new("Redimensionnée", "redimensionnées"),
        fields: &[WIDTH, HEIGHT, METHOD.when(both_sides)],
        want: |_| Some(images(&transform::resize::EXTENSIONS)),
        action: |_| "Redimensionner",
        plan: |choice| {
            Ok(format!(
                "{} en {}, {}. {ORIGINALS}",
                files(choice.count),
                dimensions(choice)?,
                destination(choice, "Images redimensionnées")
            ))
        },
        launch: |choice| {
            let known = [
                ("Largeur", choice.values.get("largeur")),
                ("Hauteur", choice.values.get("hauteur")),
                ("Méthode", choice.values.get("méthode")),
                ("Redimensionner", "o"),
            ];
            (
                answers(&known),
                command(transform::resize::run, paths(choice)),
            )
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "master",
        detail: "Redimensionner, convertir et alléger en un seul passage.",
        words: Words::new("Transformée", "transformées"),
        fields: &[
            Field::new(
                "redimensionner",
                "Redimensionner",
                "Donne la même taille à toutes les images.",
                Input::Switch,
                "n",
            ),
            WIDTH.when(|choice| choice.values.on("redimensionner")),
            HEIGHT.when(|choice| choice.values.on("redimensionner")),
            METHOD.when(|choice| choice.values.on("redimensionner") && both_sides(choice)),
            Field::new(
                "convertir",
                "Changer de format",
                "Sinon, chaque image garde le sien.",
                Input::Switch,
                "n",
            ),
            Field::new(
                "format",
                "Nouveau format",
                FORMATS,
                Input::Choice(&[
                    ("2", "JPEG", None),
                    ("1", "PNG", None),
                    ("3", "WebP", None),
                    ("4", "BMP", None),
                    ("5", "TIFF", None),
                ]),
                "3",
            )
            .when(|choice| choice.values.on("convertir")),
            Field::new(
                "alléger",
                "Alléger",
                "Réduit le poids des fichiers.",
                Input::Switch,
                "o",
            ),
            Field::new(
                "perte",
                "Mode",
                "Sans perte, l'image reste identique. Avec perte, elle est bien plus légère, avec \
                 une différence souvent invisible.",
                Input::Choice(&[("2", "Avec perte", None), ("1", "Sans perte", None)]),
                "2",
            )
            .when(|choice| choice.values.on("alléger")),
            Field::new(
                "qualité",
                "Qualité",
                "Plus haut : plus fidèle, mais plus lourd. 75 convient à la plupart des photos.",
                Input::Quality,
                "75",
            )
            .when(|choice| choice.values.on("alléger") && choice.values.is("perte", "2")),
            // Une image seule va toujours au même endroit.
            OUTPUT.when(|choice| choice.count > 1),
        ],
        want: |_| Some(images(&transform::convert::EXTENSIONS)),
        action: |_| "Transformer",
        plan: |choice| {
            let mut steps = Vec::new();
            if choice.values.on("redimensionner") {
                steps.push(format!("mises à {}", dimensions(choice)?));
            }
            if choice.values.on("convertir") {
                steps.push("converties".into());
            }
            if choice.values.on("alléger") {
                steps.push("allégées".into());
            }
            if steps.is_empty() {
                return Err("Activez au moins une transformation.".into());
            }
            let place = if choice.count > 1 {
                destination(choice, "Images transformées")
            } else {
                usual("Images transformées")
            };
            Ok(format!("Images {}, {place}. {ORIGINALS}", steps.join(", ")))
        },
        launch: |choice| {
            let get = |key| choice.values.get(key);
            let known = [
                ("Redimensionner", get("redimensionner")),
                ("Convertir", get("convertir")),
                ("Compresser", get("alléger")),
                ("Largeur", get("largeur")),
                ("Hauteur", get("hauteur")),
                ("Méthode", get("méthode")),
                ("Format", get("format")),
                ("Mode", get("perte")),
                ("Qualité", get("qualité")),
                ("Dossier de sortie", get("sortie")),
            ];
            (
                answers(&known),
                command(transform::master::run, paths(choice)),
            )
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "pdf2img",
        detail: "Chaque page devient une image.",
        words: Words::new("Converti", "convertis"),
        fields: &[
            Field::new(
                "résolution",
                "Finesse",
                "Écran suffit pour lire ou envoyer. Impression est plus net, et plus lourd. Très \
                 fine sert aux petits détails.",
                Input::Choice(&[
                    ("150", "Écran", None),
                    ("300", "Impression", None),
                    ("600", "Très fine", None),
                ]),
                "150",
            ),
            Field::new(
                "format",
                "Format des images",
                "PNG garde un texte net. JPEG est plus léger pour des pages de photos.",
                Input::Choice(&[("1", "PNG", None), ("2", "JPEG", None)]),
                "1",
            ),
            Field::new(
                "recadrer",
                "Enlever les marges blanches",
                "Recadre chaque page autour de son contenu.",
                Input::Switch,
                "n",
            ),
            OUTPUT,
        ],
        want: |_| {
            Some(documents(
                "Déposez des PDF ou un dossier",
                "Les sous-dossiers sont compris",
                &["pdf"],
            ))
        },
        action: |_| "Convertir",
        plan: |choice| {
            Ok(format!(
                "Une image par page pour {}, {}.",
                files(choice.count),
                destination(choice, "Images de PDF")
            ))
        },
        launch: |choice| {
            let get = |key| choice.values.get(key);
            let known = [
                ("Résolution", get("résolution")),
                ("Recadrer le blanc", get("recadrer")),
                ("Format", get("format")),
                ("Dossier de sortie", get("sortie")),
                ("Convertir", "o"),
            ];
            (answers(&known), command(transform::pdf::run, paths(choice)))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "excel2pdf",
        detail: "Une page par feuille, prête à imprimer ou à envoyer.",
        words: Words::new("Converti", "convertis"),
        fields: &[
            Field::new(
                "moteur",
                "Logiciel utilisé",
                "SudSuite confie la conversion à Excel ou à LibreOffice. En automatique, il essaie \
                 Excel puis LibreOffice.",
                Input::Choice(&[
                    ("auto", "Automatique", None),
                    ("excel", "Excel", None),
                    ("libreoffice", "LibreOffice", None),
                ]),
                "auto",
            ),
            OUTPUT,
        ],
        want: |_| {
            Some(documents(
                "Déposez des tableurs ou un dossier",
                "XLSX, XLS, XLSM ou ODS",
                &excel::EXTENSIONS,
            ))
        },
        action: |_| "Convertir",
        plan: |choice| {
            Ok(format!(
                "{} en PDF, {}. {ORIGINALS}",
                files(choice.count),
                destination(choice, "Tableurs en PDF")
            ))
        },
        launch: |choice| {
            let mut arguments = paths(choice);
            option(&mut arguments, "--backend", choice.values.get("moteur"));
            option(&mut arguments, "--output", &beside(choice));
            (Vec::new(), command(excel::run, arguments))
        },
        warning: || {
            (!excel::is_available()).then_some(
                "Ni Excel ni LibreOffice n'a été trouvé sur ce PC. LibreOffice est gratuit, sur \
                 libreoffice.org.",
            )
        },
        prepare: always,
    },
    Sheet {
        key: "ocr",
        detail: "Le texte d'un PDF, d'un scan ou d'une photo, dans un fichier texte.",
        words: Words::new("Extrait", "extraits"),
        fields: &[
            Field::new(
                "langue",
                "Langue du texte",
                "Aide à reconnaître les accents et les mots des documents scannés.",
                Input::Choice(&[
                    ("fra+eng", "Français et anglais", None),
                    ("fra", "Français", None),
                    ("eng", "Anglais", None),
                ]),
                "fra+eng",
            ),
            OUTPUT,
        ],
        want: |_| {
            Some(documents(
                "Déposez des documents ou un dossier",
                "PDF, scans et photos",
                &ocr::EXTENSIONS,
            ))
        },
        action: |_| "Extraire",
        plan: |choice| {
            Ok(format!(
                "Un fichier texte pour chaque document ({}), {}.",
                files(choice.count),
                destination(choice, "Textes extraits")
            ))
        },
        launch: |choice| {
            let mut arguments = paths(choice);
            option(&mut arguments, "--language", choice.values.get("langue"));
            option(&mut arguments, "--output", &beside(choice));
            (Vec::new(), command(ocr::run, arguments))
        },
        warning: || {
            (!ocr::is_available()).then_some(
                "Tesseract n'est pas installé : seuls les PDF qui contiennent déjà du texte \
                 seront lus, pas les scans ni les photos.",
            )
        },
        prepare: always,
    },
    Sheet {
        key: "docx",
        detail: "Un document Word plus facile à envoyer, avec le même texte.",
        words: Words::new("Allégé", "allégés"),
        fields: &[
            Field::new(
                "mode",
                "Images du document",
                "Prudent convertit seulement les photos. Maximal convertit aussi les captures \
                 d'écran. Sans perte garde les images identiques.",
                Input::Choice(&[
                    ("smart", "Prudent", None),
                    ("aggressive", "Maximal", None),
                    ("lossless", "Sans perte", None),
                ]),
                "smart",
            ),
            Field::new(
                "qualité",
                "Qualité des photos",
                "Plus haut : plus fidèle, mais plus lourd.",
                Input::Quality,
                "85",
            )
            .when(|choice| !choice.values.is("mode", "lossless")),
            OUTPUT,
        ],
        want: |_| {
            Some(documents(
                "Déposez des documents Word ou un dossier",
                "Fichiers DOCX",
                &["docx"],
            ))
        },
        action: |_| "Alléger",
        plan: |choice| {
            Ok(format!(
                "Une copie allégée de {}, {}. {ORIGINALS}",
                files(choice.count),
                destination(choice, "Documents Word allégés")
            ))
        },
        launch: |choice| {
            let mut arguments = paths(choice);
            option(&mut arguments, "--mode", choice.values.get("mode"));
            option(&mut arguments, "--quality", choice.values.get("qualité"));
            option(&mut arguments, "--output", choice.values.get("sortie"));
            (Vec::new(), command(docx::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "rename",
        detail: "Des noms qui commencent par la date, donc faciles à classer.",
        words: Words::new("Renommée", "renommées"),
        fields: &[
            Field::new(
                "modèle",
                "Nom des photos",
                "La date est celle de la prise de vue, notée par l'appareil. Si le fichier ne \
                 l'indique pas, c'est la date écrite dans son nom, puis celle de sa modification.",
                Input::Choice(&[
                    (rename::DEFAULT_PATTERN, "Date et heure", None),
                    ("YYYY-MM-DD_#", "Date", None),
                    ("", "Personnalisé", None),
                ]),
                rename::DEFAULT_PATTERN,
            ),
            Field::new(
                "motif",
                "Votre modèle",
                "YYYY année, MM mois, DD jour, HH heure, mm minute, SS seconde, # numéro. \
                 Exemple : Vacances_DD-MM_#",
                Input::Text("Vacances_DD-MM_#"),
                "",
            )
            .when(|choice| choice.values.is("modèle", "")),
        ],
        want: |_| {
            Some(Want {
                kinds: &MEDIA_EXTENSIONS,
                count: Some(false),
                ..folder(
                    "Déposez un dossier de photos",
                    "Photos et vidéos placées directement dans ce dossier",
                )
            })
        },
        action: |_| "Copier et renommer",
        plan: |choice| {
            let example = rename::example(Some(choice.first()), &pattern(choice))?;
            Ok(format!("{example}. {ORIGINALS}"))
        },
        launch: |choice| {
            let folder = choice.first().display().to_string();
            let pattern = pattern(choice);
            let known = [
                ("Dossier", &*folder),
                ("Format des noms", &pattern),
                ("Copier et renommer", "o"),
            ];
            (answers(&known), command(rename::run, Vec::new()))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "sorting",
        detail: "Un dossier par année, puis un par mois.",
        words: Words {
            skipped: ("Laissée en place", "sans date"),
            ..Words::new("Déplacée", "déplacées")
        },
        fields: &[
            Field::new(
                "action",
                "",
                "Trier déplace les photos dans des dossiers par date. Remettre en place fait \
                 l'inverse. Tout supprimer efface les deux dossiers, après confirmation.",
                Input::Choice(&[
                    ("trier", "Trier", Some(shape::CALENDAR)),
                    ("remettre", "Remettre en place", Some(shape::LEFT)),
                    ("supprimer", "Tout supprimer", Some(shape::BIN)),
                ]),
                "trier",
            ),
            Field::new(
                "sortie",
                "Photos triées",
                "Le dossier où sont créés les dossiers par année et par mois. Il doit être \
                 différent du dossier de départ.",
                Input::Folder("«\u{a0}Photos triées\u{a0}»"),
                "",
            ),
            Field::new(
                "date",
                "Date utilisée",
                "Prise de vue est la date notée par l'appareil ; à défaut, celle du nom, \
                 puis de la modification. \
                 Modification et Création changent souvent après une copie ou un téléchargement. \
                 Dans le nom ne lit que des noms comme IMG_20260714.",
                Input::Choice(&[
                    ("0", "Prise de vue", None),
                    ("1", "Modification", None),
                    ("2", "Création", None),
                    ("3", "Dans le nom", None),
                ]),
                "0",
            )
            .when(|choice| choice.values.is("action", "trier")),
            Field::new(
                "noms",
                "Date dans les noms",
                "L'ordre du jour, du mois et de l'année dans vos noms de fichiers. En \
                 automatique, SudSuite le reconnaît seul.",
                Input::Choice(&[
                    ("", "Automatique", None),
                    ("0", "20260714", None),
                    ("1", "14072026", None),
                    ("2", "07142026", None),
                ]),
                "",
            )
            .when(|choice| choice.values.is("action", "trier") && choice.values.is("date", "3")),
        ],
        want: |values| {
            let sorting = values.is("action", "trier");
            Some(Want {
                kinds: &MEDIA_EXTENSIONS,
                count: sorting.then_some(true),
                ..folder(
                    "Déposez le dossier de photos à trier",
                    "Photos et vidéos, sous-dossiers compris",
                )
            })
        },
        action: |values| match values.get("action") {
            "remettre" => "Remettre en place",
            "supprimer" => "Vérifier puis supprimer",
            _ => "Trier",
        },
        plan: |choice| {
            let sorted = sorted_folder(choice);
            let (from, to) = (quoted(choice.first()), quoted(&sorted));
            match choice.values.get("action") {
                "trier" => Ok(format!(
                    "{} de {from} déplacés vers {to}, rangés par année et par mois.",
                    files(choice.count)
                )),
                _ if !sorted.is_dir() => Err("Choisissez le dossier des photos triées.".into()),
                "remettre" => Ok(format!(
                    "Toutes les photos de {to} reviennent dans {from}, sans leurs sous-dossiers."
                )),
                _ => Ok(format!(
                    "Le contenu de {from} et de {to} sera compté, puis supprimé si vous écrivez OUI."
                )),
            }
        },
        launch: |choice| {
            let setup = Setup {
                source: choice.first().into(),
                destination: sorted_folder(choice),
                mode: choice.values.get("date").parse().unwrap_or(0),
                format: choice.values.get("noms").parse().ok(),
            };
            let order = match choice.values.get("action") {
                "remettre" => Order::Restore,
                "supprimer" => Order::Clean,
                _ => Order::Sort,
            };
            (Vec::new(), Box::new(move || setup.run(order)))
        },
        warning: silent,
        // Les dossiers du dernier tri sont repris.
        prepare: |values, sources| {
            if let Some(setup) = Setup::saved() {
                if setup.source.is_dir() {
                    sources.push(setup.source);
                }
                values.set("sortie", setup.destination.display().to_string());
                values.set("date", setup.mode.to_string());
                values.set(
                    "noms",
                    setup.format.map_or(String::new(), |one| one.to_string()),
                );
            }
        },
    },
    Sheet {
        key: "archive",
        detail: "Un seul fichier à envoyer ou à ranger.",
        words: Words {
            skipped: ("Déjà décompressée", "déjà décompressées"),
            ..Words::new("Archive", "archives traitées")
        },
        fields: &[
            Field::new(
                "action",
                "",
                "Compresser réunit un dossier dans un seul fichier plus léger. Décompresser en \
                 ressort les fichiers.",
                Input::Choice(&[
                    ("compress", "Compresser", Some(shape::ARCHIVE)),
                    ("decompress", "Décompresser", Some(shape::FOLDER)),
                ]),
                "compress",
            ),
            Field::new(
                "niveau",
                "Compression",
                "Rapide s'ouvre partout d'un double-clic. Compacte et Maximale sont plus légères, \
                 mais plus lentes et parfois à ouvrir avec 7-Zip.",
                Input::Choice(&[
                    ("1", "Rapide (ZIP)", None),
                    ("2", "Compacte (ZIP)", None),
                    ("3", "Maximale (XZ)", None),
                ]),
                "1",
            )
            .when(compressing),
            Field::new(
                "ensemble",
                "Plusieurs dossiers",
                "Tout réunir dans une seule archive, ou en créer une pour chaque dossier.",
                Input::Choice(&[
                    ("single", "Une seule archive", None),
                    ("separate", "Une par dossier", None),
                ]),
                "single",
            )
            .when(|choice| compressing(choice) && choice.sources.len() > 1),
            Field::new(
                "contrôle",
                "Vérifier l'archive",
                "Rapide compte les fichiers. Complet relit toute l'archive : plus long, utile \
                 avant de supprimer l'original.",
                Input::Choice(&[
                    ("quick", "Rapide", None),
                    ("full", "Complet", None),
                    ("none", "Non", None),
                ]),
                "quick",
            )
            .when(compressing),
            Field::new(
                "exclus",
                "Dossiers à ignorer",
                "Noms de dossiers à ne pas mettre dans l'archive, séparés par des virgules.",
                Input::Text("node_modules, .git"),
                "",
            )
            .when(compressing),
            Field::new(
                "sous-dossiers",
                "Chercher plus loin",
                "Décompresse aussi les archives rangées dans les sous-dossiers.",
                Input::Switch,
                "n",
            )
            .when(|choice| !compressing(choice) && choice.first().is_dir()),
            Field::new(
                "séparer",
                "Un dossier par archive",
                "Évite de mélanger les fichiers de plusieurs archives.",
                Input::Switch,
                "o",
            )
            .when(|choice| !compressing(choice)),
            OUTPUT,
        ],
        want: |values| {
            Some(if values.is("action", "compress") {
                Want {
                    many: true,
                    ..folder(
                        "Déposez un ou plusieurs dossiers",
                        "Pour un fichier seul, déposez le dossier qui le contient",
                    )
                }
            } else {
                Want {
                    kinds: &["zip", "xz", "txz"],
                    file: true,
                    ..folder(
                        "Déposez une archive ou un dossier d'archives",
                        "ZIP, TAR.XZ ou TXZ",
                    )
                }
            })
        },
        action: |values| match values.get("action") {
            "compress" => "Compresser",
            _ => "Décompresser",
        },
        plan: |choice| {
            if compressing(choice) {
                let place = destination(choice, "Archives");
                return Ok(match choice.sources {
                    [path] => format!("Une archive de {}, {place}. {ORIGINALS}", quoted(path)),
                    all if choice.values.is("ensemble", "single") => {
                        format!("Une archive de {} dossiers, {place}. {ORIGINALS}", all.len())
                    }
                    all => format!("{} archives, {place}. {ORIGINALS}", all.len()),
                });
            }
            let place = destination(choice, "Archives extraites");
            let what = if choice.first().is_dir() {
                "Les archives de"
            } else {
                "Le contenu de"
            };
            Ok(format!(
                "{what} {}, {place}. L'archive est gardée.",
                quoted(choice.first())
            ))
        },
        launch: |choice| {
            let get = |key| choice.values.get(key);
            let mut arguments = vec![format!("--action={}", get("action"))];
            for path in paths(choice) {
                option(&mut arguments, "--input", &path);
            }
            option(&mut arguments, "--output", get("sortie"));
            if compressing(choice) {
                option(&mut arguments, "--mode", get("niveau"));
                option(&mut arguments, "--verify", get("contrôle"));
                option(&mut arguments, "--batch-archive", get("ensemble"));
                for folder in get("exclus").split(',').map(str::trim) {
                    option(&mut arguments, "--exclude-folder", folder);
                }
            } else {
                if choice.values.on("sous-dossiers") {
                    arguments.push("--recursive".into());
                }
                if !choice.values.on("séparer") {
                    arguments.push("--no-subfolder".into());
                }
            }
            (Vec::new(), command(archive::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "weight",
        detail: "Pour comprendre ce qui remplit un disque ou un dossier.",
        words: Words::new("Analysé", "analysés"),
        fields: &[
            Field::new(
                "niveaux",
                "Sous-dossiers montrés",
                "Un niveau montre seulement les dossiers directs. Le poids de chacun compte \
                 toujours tout ce qu'il contient.",
                Input::Choice(&[
                    ("1", "1 niveau", None),
                    ("2", "2 niveaux", None),
                    ("3", "3 niveaux", None),
                    ("", "Tous", None),
                ]),
                "2",
            ),
            Field::new(
                "top",
                "Plus gros fichiers",
                "Une seconde liste montre les fichiers les plus lourds, où qu'ils soient.",
                Input::Choice(&[
                    ("20", "Les 20 premiers", None),
                    ("100", "Les 100 premiers", None),
                    ("0", "Non", None),
                ]),
                "20",
            ),
            Field::new(
                "ignorer",
                "Ignorer les dossiers techniques",
                "Écarte ceux des développeurs, comme .git, node_modules ou venv.",
                Input::Switch,
                "n",
            ),
        ],
        want: |_| {
            Some(folder(
                "Déposez un dossier à analyser",
                "Un disque entier convient aussi",
            ))
        },
        action: |_| "Analyser",
        plan: |choice| {
            Ok(format!(
                "Le poids de chaque dossier de {}. Rien n'est modifié.",
                quoted(choice.first())
            ))
        },
        launch: |choice| {
            let mut arguments = paths(choice);
            arguments.push("--no-interactive".into());
            match choice.values.get("niveaux") {
                "" => arguments.push("--no-depth-limit".into()),
                depth => option(&mut arguments, "--depth", depth),
            }
            option(&mut arguments, "--top", choice.values.get("top"));
            let exclude = choice.values.on("ignorer");
            arguments.push(if exclude { "--exclude" } else { "--no-exclude" }.into());
            (Vec::new(), command(weight::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "duplicate",
        detail: "Les fichiers au contenu identique, même sous un autre nom.",
        words: Words {
            done: ("Copie", "copies en trop"),
            kept: ("Original", "originaux gardés"),
            skipped: ("Ressemblante", "ressemblantes, à vérifier"),
            failed: ("Non lu", "non lus"),
        },
        fields: &[
            Field::new(
                "ressemblantes",
                "Images ressemblantes aussi",
                "Repère aussi les photos presque identiques : recadrées, allégées ou converties. \
                 Elles sont seulement montrées, jamais déplacées.",
                Input::Switch,
                "n",
            ),
            Field::new(
                "écart",
                "Ressemblance",
                "Forte ne montre que les images quasi identiques. Large en montre plus, avec des \
                 erreurs possibles.",
                Input::Choice(&[
                    ("3", "Forte", None),
                    ("6", "Moyenne", None),
                    ("10", "Large", None),
                ]),
                "6",
            )
            .when(|choice| choice.values.on("ressemblantes")),
        ],
        want: |_| {
            Some(Want {
                file: true,
                many: true,
                ..folder(
                    "Déposez un ou plusieurs dossiers",
                    "Tous les types de fichiers",
                )
            })
        },
        action: |_| "Chercher",
        plan: |_| {
            Ok("Les doublons sont listés. SudSuite vous demande ensuite s'il faut les mettre de \
                côté\u{a0}: rien n'est supprimé."
                .into())
        },
        launch: |choice| {
            let mut arguments = paths(choice);
            if choice.values.on("ressemblantes") {
                arguments.push("--similar".into());
                option(&mut arguments, "--threshold", choice.values.get("écart"));
            }
            (Vec::new(), command(duplicate::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "integrity",
        detail: "Pour savoir si un fichier a changé, disparu ou été ajouté.",
        words: Words {
            failed: ("Différent", "différences"),
            ..Words::new("Intact", "intacts")
        },
        fields: &[
            Field::new(
                "action",
                "",
                "Enregistrez d'abord l'état d'un dossier : SudSuite note l'empreinte de chaque \
                 fichier. Plus tard, Contrôler montre ce qui a changé depuis.",
                Input::Choice(&[
                    ("create", "Enregistrer l'état", Some(shape::SHIELD)),
                    ("verify", "Contrôler", Some(shape::CHECK)),
                ]),
                "create",
            ),
            Field::new(
                "dossier",
                "Dossier à contrôler",
                "Le dossier dont l'état avait été enregistré, ou une copie de ce dossier.",
                Input::Folder("À choisir"),
                "",
            )
            .when(checking),
            Field::new(
                "nouveaux",
                "Signaler les ajouts",
                "Montre aussi les fichiers ajoutés depuis l'enregistrement.",
                Input::Switch,
                "o",
            )
            .when(checking),
        ],
        want: |values| {
            Some(if values.is("action", "create") {
                folder(
                    "Déposez le dossier à surveiller",
                    "Ses fichiers sont lus, pas modifiés",
                )
            } else {
                Want {
                    kinds: &["json"],
                    file: true,
                    folder: false,
                    ..folder(
                        "Choisissez l'état enregistré",
                        "Le fichier «\u{a0}…_Integrity_….json\u{a0}» créé par SudSuite",
                    )
                }
            })
        },
        action: |values| match values.get("action") {
            "create" => "Enregistrer",
            _ => "Contrôler",
        },
        plan: |choice| {
            if checking(choice) {
                let folder = choice.values.get("dossier");
                if folder.is_empty() {
                    return Err("Choisissez le dossier à contrôler.".into());
                }
                return Ok(format!(
                    "{} est comparé à l'état enregistré. Rien n'est modifié.",
                    quoted(Path::new(folder))
                ));
            }
            Ok(format!(
                "L'état de {} est noté dans un fichier, {}.",
                quoted(choice.first()),
                match output::chosen() {
                    Some(_) => "dans votre dossier de résultats",
                    None => "à côté du dossier",
                }
            ))
        },
        launch: |choice| {
            let mut arguments = vec![choice.values.get("action").to_string()];
            arguments.extend(paths(choice));
            if checking(choice) {
                option(&mut arguments, "--root", choice.values.get("dossier"));
                if !choice.values.on("nouveaux") {
                    arguments.push("--ignore-new".into());
                }
            }
            (Vec::new(), command(integrity::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
    Sheet {
        key: "qr",
        detail: "À scanner avec l'appareil photo d'un téléphone.",
        words: Words::new("Créé", "créés"),
        fields: &[
            Field::new(
                "type",
                "",
                "Adresse ou texte ouvre un site ou affiche un message. Wi-Fi connecte le \
                 téléphone sans taper le mot de passe.",
                Input::Choice(&[
                    ("texte", "Adresse ou texte", None),
                    ("wifi", "Wi-Fi", None),
                ]),
                "texte",
            ),
            Field::new(
                "contenu",
                "Contenu",
                "Une adresse web complète, avec https://, ou un texte. Plus il est court, plus le \
                 code est facile à scanner.",
                Input::Long("https://exemple.fr"),
                "",
            )
            .when(|choice| choice.values.is("type", "texte"))
            .personal(),
            Field::new(
                "réseau",
                "Nom du réseau",
                "Exactement comme il apparaît sur votre téléphone.",
                Input::Text("Livebox-1234"),
                "",
            )
            .when(|choice| choice.values.is("type", "wifi"))
            .personal(),
            Field::new(
                "clé",
                "Mot de passe",
                "Vide pour un réseau ouvert. Toute personne qui scanne ce code peut le lire.",
                Input::Text(""),
                "",
            )
            .when(|choice| choice.values.is("type", "wifi"))
            .personal(),
            Field::new(
                "couleur",
                "Couleur",
                "Gardez une couleur foncée : un code trop clair ne se scanne pas.",
                Input::Color,
                "#000000",
            ),
            Field::new(
                "transparent",
                "Fond transparent",
                "Pour poser le code sur une affiche claire. Sinon, le fond est blanc.",
                Input::Switch,
                "n",
            ),
            Field::new(
                "arrondi",
                "Points arrondis",
                "Un style plus doux, qui se scanne aussi bien.",
                Input::Switch,
                "n",
            ),
            Field::new(
                "logo",
                "Logo au centre",
                "Le code reste lisible, car il contient de quoi corriger la partie cachée.",
                Input::Picture("Aucun"),
                "",
            ),
            Field::new(
                "taille",
                "Taille",
                "Petite pour un écran, grande pour une affiche.",
                Input::Choice(&[
                    ("6", "Petite", None),
                    ("12", "Moyenne", None),
                    ("30", "Grande", None),
                ]),
                "12",
            ),
            Field::new(
                "format",
                "Format",
                "PNG convient partout. WebP est plus léger, pour un site.",
                Input::Choice(&[("png", "PNG", None), ("webp", "WebP", None)]),
                "png",
            ),
        ],
        want: |_| None,
        action: |_| "Créer",
        plan: |choice| {
            qr_arguments(choice, false)?;
            Ok(match output::chosen() {
                Some(_) => "Une image, dans «\u{a0}QR codes\u{a0}» de votre dossier de résultats.",
                None => "Une image, dans le dossier «\u{a0}QR_Codes\u{a0}» de vos documents.",
            }
            .into())
        },
        launch: |choice| {
            let arguments = qr_arguments(choice, false).unwrap_or_default();
            (Vec::new(), command(qr::run, arguments))
        },
        warning: silent,
        prepare: always,
    },
];

fn compressing(choice: &Choice) -> bool {
    choice.values.is("action", "compress")
}

fn checking(choice: &Choice) -> bool {
    choice.values.is("action", "verify")
}

fn pattern(choice: &Choice) -> String {
    match choice.values.get("modèle") {
        "" => choice.values.get("motif").into(),
        model => model.into(),
    }
}

/// Dossier des photos triées ; à défaut, celui des résultats ou un voisin.
fn sorted_folder(choice: &Choice) -> PathBuf {
    const NAME: &str = "Photos triées";
    match choice.values.get("sortie") {
        "" => output::folder(NAME).unwrap_or_else(|| choice.first().with_file_name(NAME)),
        folder => folder.into(),
    }
}

/// Protège les caractères réservés d'un accès Wi-Fi.
fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if r#"\;,":"#.contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Arguments du QR code ; `preview` le dessine en petit.
pub fn qr_arguments(choice: &Choice, preview: bool) -> Result<Vec<String>, String> {
    let get = |key| choice.values.get(key);
    let data = if choice.values.is("type", "wifi") {
        if get("réseau").is_empty() {
            return Err("Indiquez le nom du réseau.".into());
        }
        let kind = if get("clé").is_empty() {
            "nopass"
        } else {
            "WPA"
        };
        format!(
            "WIFI:T:{kind};S:{};P:{};;",
            escape(get("réseau")),
            escape(get("clé"))
        )
    } else {
        get("contenu").to_string()
    };
    if data.is_empty() {
        return Err("Indiquez une adresse ou un texte.".into());
    }
    let mut arguments = Vec::new();
    option(&mut arguments, "--fill-color", get("couleur"));
    option(&mut arguments, "--format", get("format"));
    let size = if preview { "6" } else { get("taille") };
    option(&mut arguments, "--box-size", size);
    option(&mut arguments, "--logo", get("logo"));
    if !get("logo").is_empty() {
        // Le logo cache une partie du code.
        arguments.push("--error-correction=H".into());
    }
    for (key, name) in [("transparent", "--transparent"), ("arrondi", "--rounded")] {
        if choice.values.on(key) {
            arguments.push(name.into());
        }
    }
    if let (false, Some(folder)) = (preview, output::folder("QR codes")) {
        let file = folder.join(format!("qr_code.{}", get("format")));
        let file = unique_path(&file).display().to_string();
        option(&mut arguments, "--output", &file);
    }
    // Un contenu peut commencer par un tiret.
    arguments.extend(["--".into(), data]);
    Ok(arguments)
}

#[cfg(test)]
mod tests {
    use super::super::presets::{Preset, Settings};
    use super::*;

    fn defaults(sheet: &Sheet) -> Values {
        let mut values = Values::default();
        for field in sheet.fields {
            values.set(field.key, field.default);
        }
        values
    }

    /// Un défaut hors des options ne serait ni affiché ni modifiable.
    #[test]
    fn reglages_coherents() {
        for sheet in SHEETS {
            for field in sheet.fields {
                assert!(!field.help.is_empty(), "{} : {}", sheet.key, field.key);
                if let Input::Choice(options) = field.input {
                    let known = options.iter().any(|(key, ..)| *key == field.default);
                    assert!(known, "{} : {}", sheet.key, field.key);
                }
            }
            let values = defaults(sheet);
            let sources = [std::env::temp_dir()];
            let choice = Choice {
                values: &values,
                sources: &sources,
                count: 2,
            };
            let (known, _) = (sheet.launch)(&choice);
            assert!(known.iter().all(|(label, _)| !label.is_empty()));
            assert!(!(sheet.action)(&values).is_empty());
        }
    }

    /// Les messages de la fenêtre sont communs au processus : à part, ce test ne
    /// gêne pas les autres.
    #[test]
    fn outils_lances_sans_question() {
        let folder = std::env::temp_dir().join(format!("sudsuite_pages_{}", std::process::id()));
        std::fs::create_dir_all(folder.join("donnees")).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "window::sheets::tests::scenario"])
            .env("SUDSUITE_DATA_DIR", folder.join("donnees"))
            .env("SUDSUITE_ESSAI", &folder)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}"
        );
    }

    #[test]
    #[ignore = "lancé par outils_lances_sans_question"]
    fn scenario() {
        use crate::core::stage;
        use std::{fs, thread, time::Duration};

        let root = PathBuf::from(std::env::var_os("SUDSUITE_ESSAI").unwrap());
        let results = root.join("resultats");
        output::choose(Some(&results)).unwrap();
        stage::open(|| {});
        let photos = root.join("photos");
        fs::create_dir_all(&photos).unwrap();
        for name in ["IMG_20260714_1.png", "IMG_20260815_2.png"] {
            let color = image::Rgb([name.len() as u8, 90, name.as_bytes()[7]]);
            let picture = image::RgbImage::from_pixel(80, 40, color);
            picture.save(photos.join(name)).unwrap();
        }
        // Renvoie le code de fin et les conclusions de l'outil.
        let run = |key: &str, source: &Path, changes: &[(&'static str, &str)]| {
            let sheet = find(key).unwrap();
            let mut values = defaults(sheet);
            for (key, value) in changes {
                assert!(sheet.fields.iter().any(|field| field.key == *key), "{key}");
                values.set(key, *value);
            }
            let sources = [source.to_path_buf()];
            let choice = Choice {
                values: &values,
                sources: &sources,
                count: 2,
            };
            (sheet.plan)(&choice).unwrap();
            let (known, run) = (sheet.launch)(&choice);
            let tool = stage::start(known, run);
            while stage::state().finished.is_none() {
                if let Some(ask) = &stage::state().ask {
                    panic!("{key} demande encore : {}", ask.label);
                }
                thread::sleep(Duration::from_millis(5));
            }
            tool.join().unwrap();
            let state = stage::state();
            let work = state.work.as_ref();
            let failed = work.map_or(0, |work| work.count(stage::Way::Failed));
            (state.finished.unwrap(), failed)
        };
        let size = |path: &Path| image::image_dimensions(path).unwrap();
        let first = |folder: &Path| {
            let mut files = crate::core::files::collect_files(&[folder.to_path_buf()]);
            files.sort();
            files.swap_remove(0)
        };

        assert_eq!(run("convert", &photos, &[("format", "3")]), (0, 0));
        assert!(results
            .join("Images converties/photos/IMG_20260714_1.webp")
            .is_file());

        let sides = [("largeur", "20"), ("hauteur", "30"), ("méthode", "2")];
        assert_eq!(run("resize", &photos, &sides), (0, 0));
        assert_eq!(
            size(&first(&results.join("Images redimensionnées"))),
            (20, 30)
        );

        let own = root.join("choisi");
        let shown = own.display().to_string();
        let all = [
            ("redimensionner", "o"),
            ("largeur", "20"),
            ("convertir", "o"),
            ("format", "2"),
            ("qualité", "60"),
            ("sortie", &*shown),
        ];
        assert_eq!(run("master", &photos, &all), (0, 0));
        assert_eq!(size(&own.join("IMG_20260714_1.jpg")), (20, 10));

        let named = [("modèle", ""), ("motif", "Été_#")];
        assert_eq!(run("rename", &photos, &named), (0, 0));
        assert!(results.join("Photos renommées/photos/Été_1.png").is_file());

        assert_eq!(run("weight", &photos, &[]), (0, 0));
        assert_eq!(stage::state().work.as_ref().unwrap().shares[1].len(), 2);

        assert_eq!(run("archive", &photos, &[("exclus", "a, b")]), (0, 0));
        let archive = first(&results.join("Archives"));
        assert_eq!(
            run("archive", &archive, &[("action", "decompress")]),
            (0, 0)
        );
        let copy = first(&results.join("Archives extraites"));
        assert!(copy.ends_with("IMG_20260714_1.png"));

        assert_eq!(run("integrity", &photos, &[]), (0, 0));
        let state = first(&results.join("Contrôles d'intégrité"));
        let shown = photos.display().to_string();
        let check = [("action", "verify"), ("dossier", &*shown)];
        assert_eq!(run("integrity", &state, &check), (0, 0));

        let code = [("contenu", "https://exemple.fr"), ("arrondi", "o")];
        assert_eq!(run("qr", &photos, &code), (0, 0));
        assert!(results.join("QR codes/qr_code.png").is_file());

        if video::is_available() {
            let films = root.join("films");
            fs::create_dir_all(&films).unwrap();
            let film = films.join("a.mkv");
            let made = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i"])
                .arg("testsrc2=size=1280x720:rate=30:duration=60")
                .args(["-c:v", "libx264", "-preset", "ultrafast"])
                .arg(&film)
                .status();
            assert!(made.unwrap().success());
            assert_eq!(run("transcode", &film, &[]), (0, 0));
            let folder = results.join("Vidéos et sons convertis");
            assert!(folder.join("a.mp4").is_file());

            // Arrêté en route, un allègement ne laisse rien derrière lui.
            let sheet = find("video").unwrap();
            let values = defaults(sheet);
            let sources = [film];
            let (known, launch) = (sheet.launch)(&Choice {
                values: &values,
                sources: &sources,
                count: 1,
            });
            let tool = stage::start(known, launch);
            while !stage::state().gauges.iter().any(|gauge| gauge.ratio > 0.0) {
                assert_eq!(stage::state().finished, None);
                thread::sleep(Duration::from_millis(5));
            }
            stage::stop();
            tool.join().unwrap();
            assert_eq!(stage::state().finished, Some(130));
            let folder = results.join("Vidéos et sons allégés");
            assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
        }

        // Un serveur qui s'arrête de répondre : le téléchargement du modèle peut
        // quand même être arrêté, sans rien laisser.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/modele", server.local_addr().unwrap());
        std::env::set_var("SUDSUITE_TEST_MODEL", address);
        let silent = thread::spawn(move || {
            use std::io::Write;
            let (mut client, _) = server.accept().unwrap();
            let head = "HTTP/1.1 200 OK\r\nContent-Length: 178648008\r\n\r\n";
            client.write_all(head.as_bytes()).unwrap();
            client.write_all(&[0; 1 << 20]).unwrap();
            client
        });
        let sheet = find("cutout").unwrap();
        assert!((sheet.warning)().is_some());
        let (known, launch) = (sheet.launch)(&Choice {
            values: &defaults(sheet),
            sources: std::slice::from_ref(&photos),
            count: 2,
        });
        let tool = stage::start(known, launch);
        while !stage::state().gauges.iter().any(|gauge| gauge.ratio > 0.0) {
            assert_eq!(stage::state().finished, None);
            thread::sleep(Duration::from_millis(5));
        }
        let _client = silent.join().unwrap();
        stage::stop();
        tool.join().unwrap();
        assert_eq!(stage::state().finished, Some(130));
        let models = root.join("donnees/models");
        assert_eq!(fs::read_dir(models).unwrap().count(), 0);

        // Le tri déplace les photos : il vient en dernier.
        let sorted = results.join("Photos triées");
        assert_eq!(run("sorting", &photos, &[("date", "3")]), (0, 0));
        assert!(!photos.join("IMG_20260714_1.png").exists());
        let files = crate::core::files::collect_files(&[sorted]);
        assert!(files
            .iter()
            .any(|file| file.ends_with("IMG_20260714_1.png")));
        assert_eq!(run("integrity", &state, &check), (1, 2));
        assert_eq!(run("sorting", &photos, &[("action", "remettre")]), (0, 0));
        assert!(photos.join("IMG_20260714_1.png").is_file());
    }

    #[test]
    fn prereglage_retrouve() {
        let sheet = find("master").unwrap();
        let mut values = defaults(sheet);
        for (key, value) in [
            ("redimensionner", "o"),
            ("largeur", "1920"),
            ("convertir", "o"),
        ] {
            values.set(key, value);
        }
        let web = Preset::new("Web 1920 px WebP", sheet.settings(&values));
        let matches = |values: &Values, count| {
            let sources = &[];
            sheet.matches(
                &Choice {
                    values,
                    sources,
                    count,
                },
                &web,
            )
        };
        let mut other = defaults(sheet);
        assert!(matches(&values, 2) && !matches(&other, 2));
        sheet.apply(&web, &mut other);
        assert!(matches(&other, 2));
        assert_eq!(sheet.settings(&other), sheet.settings(&values));
        // Le dossier de sortie est masqué pour une image seule : il ne compte pas.
        other.set("sortie", "D:\\Ailleurs");
        assert!(!matches(&other, 2) && matches(&other, 1));
    }

    #[test]
    fn prereglage_incomplet_ou_perime() {
        let sheet = find("master").unwrap();
        let mut values = defaults(sheet);
        values.set("largeur", "800");
        let old: Settings = [("format", "99"), ("qualité", "0"), ("alléger", "oui")]
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .into();
        sheet.apply(&Preset::new("Vieux", old), &mut values);
        assert_eq!(sheet.settings(&values), sheet.settings(&defaults(sheet)));
    }

    /// Le mot de passe du Wi-Fi ne doit pas finir en clair dans les réglages.
    #[test]
    fn prereglage_sans_contenu_personnel() {
        let sheet = find("qr").unwrap();
        let mut values = defaults(sheet);
        for key in ["contenu", "réseau", "clé"] {
            values.set(key, "secret");
        }
        values.set("couleur", "#102030");
        let saved = sheet.settings(&values);
        assert!(!saved.values().any(|value| value == "secret"));
        let mut other = defaults(sheet);
        other.set("clé", "autre");
        sheet.apply(&Preset::new("Affiche", saved), &mut other);
        assert!(other.is("couleur", "#102030") && other.is("clé", "autre"));
        // Un seul réglage : rien à enregistrer.
        assert!(sheet.has_presets() && !find("convert").unwrap().has_presets());
    }

    #[test]
    fn contenu_des_qr_codes() {
        let mut values = defaults(find("qr").unwrap());
        let arguments = |values: &Values| {
            qr_arguments(
                &Choice {
                    values,
                    sources: &[],
                    count: 0,
                },
                true,
            )
        };
        assert!(arguments(&values).is_err());
        values.set("contenu", "-texte");
        assert_eq!(arguments(&values).unwrap().last().unwrap(), "-texte");
        assert!(qr::preview(&arguments(&values).unwrap()).is_ok());
        values.set("type", "wifi");
        assert!(arguments(&values).is_err());
        values.set("réseau", "Chez;moi");
        values.set("clé", "a:b");
        let data = arguments(&values).unwrap().pop().unwrap();
        assert_eq!(data, r"WIFI:T:WPA;S:Chez\;moi;P:a\:b;;");
        values.set("logo", "absent.png");
        assert!(qr::preview(&arguments(&values).unwrap()).is_err());
    }
}

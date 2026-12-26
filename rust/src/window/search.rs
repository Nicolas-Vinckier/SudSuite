//! Recherche d'un outil : ce que l'utilisateur tape, et ce qui y répond.

use eframe::egui::{
    vec2, Align, Color32, CursorIcon, Event, Id, Key, Layout, Margin, Rect, RichText, Role, Sense,
    TextEdit, Ui, UiBuilder, WidgetInfo,
};

use super::catalog::about;
use super::parts::{paint, shape};
use super::theme::{self, colors, focus, Icon};
use crate::core::browser::sections;
use crate::core::launcher::Entry;

const NAME: &str = "Rechercher un outil";
/// Mots trop courants pour départager les outils.
const COMMON: &[&str] = &[
    "a", "au", "aux", "d", "de", "des", "du", "en", "et", "l", "la", "le", "les", "mes", "mon",
    "ma", "pour", "sa", "ses", "un", "une",
];

/// Autres mots pour demander un outil, absents de sa présentation.
fn synonyms(key: &str) -> &'static str {
    match key {
        "compressor" => "compresser compression réduire optimiser poids taille léger jpg photo",
        "sorting" => "ranger classer organiser date vidéo exif prise",
        "rename" => "nommer nom date fichier exif prise",
        "convert" => "conversion changer transformer format jpg",
        "resize" => "taille dimension réduire agrandir pixel largeur hauteur photo",
        "master" => "compresser réduire optimiser lot jpg photo",
        "cutout" => "détourage fond transparent blanc enlever effacer découper photo",
        "pdf2img" => "convertir conversion transformer extraire jpg png",
        "excel2pdf" => "convertir conversion transformer xlsx xls ods csv calc feuille",
        "archive" => "zip dézipper extraire décompression compression rar 7z tar",
        "weight" => "taille espace disque lourd stockage libérer analyser",
        "duplicate" => "double identique copie nettoyer libérer espace",
        "ocr" => "scanner numériser lire copier reconnaissance photo",
        "docx" => "compresser compression réduire optimiser poids taille léger",
        "qr" => "qrcode générer flasher wifi lien url",
        "git" => "github gitlab dépôt repo code synchroniser",
        "folder" => "copier sauvegarde backup miroir synchronisation",
        "vault" => "chiffrement crypter protéger secret confidentiel coffre onedrive",
        "integrity" => "intégrité vérification empreinte hash sha256 altéré corrompu",
        "video" => "compresser compression réduire optimiser poids taille léger film clip mp4 mov",
        "transcode" => "conversion changer transformer format film musique audio avi mov",
        "sound" => "audio musique bande sonore vidéo film mp3",
        _ => "",
    }
}

/// Mots en minuscules et sans accents.
fn words(text: &str) -> Vec<String> {
    let mut plain = String::new();
    for letter in text.chars().flat_map(char::to_lowercase) {
        match letter {
            'à' | 'â' | 'ä' => plain.push('a'),
            'é' | 'è' | 'ê' | 'ë' => plain.push('e'),
            'î' | 'ï' => plain.push('i'),
            'ô' | 'ö' => plain.push('o'),
            'ù' | 'û' | 'ü' => plain.push('u'),
            'ç' => plain.push('c'),
            'œ' => plain.push_str("oe"),
            // Accent tapé à part, après sa lettre.
            '\u{300}'..='\u{36f}' => {}
            _ => plain.push(letter),
        }
    }
    plain
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect()
}

/// Mots cherchés, au singulier et sans les mots courants.
fn wanted(query: &str) -> Vec<String> {
    let all = words(query);
    let useful = |word: &&String| !COMMON.contains(&word.as_str());
    let kept: Vec<String> = all.iter().filter(useful).cloned().collect();
    let mut kept = if kept.is_empty() { all } else { kept };
    for word in &mut kept {
        if word.len() > 3 && word.ends_with(['s', 'x']) {
            word.pop();
        }
    }
    kept
}

/// Éloignement d'un outil : 0 si son nom répond, `None` si un mot manque.
fn distance(entry: &Entry, wanted: &[String]) -> Option<usize> {
    let (_, example, help) = about(entry.key);
    let places = [
        words(&format!("{} {}", entry.label, entry.short)),
        words(&format!(
            "{} {} {} {}",
            entry.detail,
            entry.key,
            entry.title,
            synonyms(entry.key)
        )),
        words(&format!("{example} {help}")),
    ];
    wanted
        .iter()
        .map(|start| {
            places
                .iter()
                .position(|place| place.iter().any(|word| word.starts_with(start)))
        })
        .sum()
}

/// Outils qui répondent à tous les mots, les plus proches d'abord.
pub fn find(entries: &'static [Entry], query: &str) -> Vec<(&'static Entry, Color32)> {
    let mut wanted = wanted(query);
    let found = matching(entries, &wanted);
    if found.is_empty() && wanted.iter().any(|word| word == "son") {
        // « son dossier », et non « le son » : le mot ne compte pas.
        wanted.retain(|word| word != "son");
        return matching(entries, &wanted);
    }
    found
}

fn matching(entries: &'static [Entry], wanted: &[String]) -> Vec<(&'static Entry, Color32)> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (group, tools) in sections(entries) {
        let color = Icon::of(group).map_or(colors().sea, Icon::color);
        for entry in tools {
            if let Some(distance) = distance(entry, wanted) {
                found.push((distance, (entry, color)));
            }
        }
    }
    found.sort_by_key(|(distance, _)| *distance);
    found.into_iter().map(|(_, tool)| tool).collect()
}

/// Champ de recherche ; vrai si Entrée demande le premier résultat.
pub fn field(ui: &mut Ui, query: &mut String, rect: Rect) -> bool {
    let id = Id::unique("recherche d'un outil");
    let (typed, escaped, asked) = ui.input(|input| {
        let typed = input
            .events
            .iter()
            .any(|event| matches!(event, Event::Text(text) if !text.trim().is_empty()));
        let asked = input.modifiers.command && input.key_pressed(Key::F);
        (typed, input.key_pressed(Key::Escape), asked)
    });
    // Taper suffit : pas besoin de cliquer d'abord dans le champ.
    if typed || asked {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    if escaped {
        query.clear();
    }
    let ui = &mut ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    theme::typing(ui);
    let edit = TextEdit::singleline(query)
        .id(id)
        .hint_text(RichText::new(NAME).color(colors().grey))
        .background_color(colors().surface)
        .margin(Margin {
            left: 36,
            right: 34,
            top: 8,
            bottom: 8,
        })
        .desired_width(rect.width());
    let response = ui.add(edit);
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, NAME));
    let shown = response.rect;
    let glass = shown.left_center() + vec2(20.0, 0.0);
    paint(ui, shape::SEARCH, glass, 18.0, colors().grey);
    let entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    if !query.is_empty() {
        let center = shown.right_center() - vec2(18.0, 0.0);
        let place = Rect::from_center_size(center, vec2(24.0, 24.0));
        let cross = ui.interact(place, id.with("effacer"), Sense::click());
        cross.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Effacer la recherche"));
        let color = if cross.hovered() {
            colors().sea
        } else {
            colors().grey
        };
        paint(ui, shape::CROSS, center, 16.0, color);
        focus(ui, &cross, 4);
        if cross.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            query.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
    entered
}

#[cfg(test)]
mod tests {
    use eframe::egui::{pos2, Context, Modifiers, RawInput};

    use super::*;

    fn keys(query: &str) -> Vec<&'static str> {
        let found = find(crate::PACKAGES, query);
        found.iter().map(|(entry, _)| entry.key).collect()
    }

    #[test]
    fn les_noms_passent_avant_le_reste() {
        assert_eq!(keys("pdf"), ["pdf2img", "excel2pdf", "ocr"]);
        assert_eq!(keys("alléger"), ["compressor", "docx", "video", "master"]);
        assert_eq!(keys("mp3"), ["transcode", "sound"]);
        assert_eq!(keys("alléger word"), ["docx"]);
        assert_eq!(keys("extraire le son"), ["sound"]);
        assert_eq!(keys("alléger son word"), ["docx"]);
    }

    #[test]
    fn accents_majuscules_et_pluriels_sont_ignores() {
        for query in ["ALLEGER", "Alléger", "alle\u{301}ger", " alléger  "] {
            assert_eq!(keys(query), keys("alléger"), "{query}");
        }
        assert_eq!(keys("tableurs"), ["excel2pdf"]);
        assert_eq!(keys("un code QR"), keys("qr code"));
        assert_eq!(keys("dezip"), ["archive"]);
    }

    #[test]
    fn taper_suffit_entree_ouvre_echap_efface() {
        let ctx = Context::default();
        let place = Rect::from_min_size(pos2(300.0, 20.0), vec2(260.0, 38.0));
        let mut query = String::new();
        let mut send = |events: Vec<Event>| {
            let input = RawInput {
                events,
                ..RawInput::default()
            };
            let mut entered = false;
            let output = ctx.run_ui(input, |ui| {
                entered |= field(ui, &mut query, place);
            });
            output.drop_without_applying_deltas();
            (query.clone(), entered)
        };
        let text = |text: &str| vec![Event::Text(text.into())];
        let key = |key| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        };
        send(Vec::new());
        assert_eq!(send(text(" ")).0, "");
        // Le champ n'a pas été cliqué : aucune lettre ne se perd.
        for (letter, expected) in [("p", "p"), ("d", "pd"), ("f", "pdf")] {
            assert_eq!(send(text(letter)), (expected.into(), false));
        }
        assert_eq!(send(key(Key::Enter)), ("pdf".into(), true));
        assert_eq!(send(key(Key::Escape)), (String::new(), false));
        assert_eq!(send(text("é")).0, "é");
    }

    #[test]
    fn rien_ne_repond() {
        for query in ["", "  ", "?", "pdf zzz", "zzz"] {
            assert!(keys(query).is_empty(), "{query}");
        }
    }

    #[test]
    fn chaque_outil_se_trouve_par_son_nom_et_ses_synonymes() {
        for entry in crate::MEDIA.iter().chain(crate::GIT).chain(crate::SECURITY) {
            assert_eq!(keys(entry.label).first(), Some(&entry.key));
            assert!(!synonyms(entry.key).is_empty(), "{}", entry.key);
            for word in synonyms(entry.key).split(' ') {
                assert!(keys(word).contains(&entry.key), "{word}");
            }
            assert!(Icon::of(entry.group).is_some(), "{}", entry.group);
        }
    }
}

//! Messages des outils : bruts dans un script, mis en forme dans un terminal.
//!
//! Les outils écrivent les mêmes messages dans les deux cas. Ici, un symbole
//! (✅, ⚠️, ❌) devient une couleur, « Libellé : valeur » s'aligne et les
//! titres encadrés de `===` ou `---` deviennent des intertitres.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::screen::{header, interactive, usable_width, Line, BAD, GOOD, MUTED, RULE, SUN, TEXT};
use super::stage;

const LABEL_WIDTH: usize = 28;

/// Écrit un message, comme `println!`.
macro_rules! say {
    () => { $crate::core::style::say("") };
    ($($message:tt)*) => { $crate::core::style::say(&format!($($message)*)) };
}

/// Énoncé d'une question : inutile dans un terminal, où elle se suffit.
macro_rules! plain {
    ($($message:tt)*) => {
        if !$crate::core::screen::interactive() {
            println!($($message)*);
        }
    };
}

/// Titre et rubrique de l'outil lancé depuis le menu ou la ligne de commande.
static PLACE: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
/// Lignes du terminal occupées depuis le début de l'outil.
static ROWS: AtomicUsize = AtomicUsize::new(0);
/// La dernière ligne affichée est vide : inutile d'en ajouter une autre.
static SPACED: AtomicBool = AtomicBool::new(false);

pub fn begin(title: &str, place: &str) {
    *PLACE.lock().unwrap_or_else(PoisonError::into_inner) = (title.into(), place.into());
    ROWS.store(0, Ordering::Relaxed);
}

/// En-tête de l'outil ; `false` si aucun n'a été annoncé par `begin`.
pub fn print_header() -> bool {
    let (title, place) = PLACE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if title.is_empty() {
        return false;
    }
    print_lines(&[Line::new()]);
    print_lines(&header(&title, &place, usable_width()));
    true
}

pub fn rows() -> usize {
    if stage::windowed() {
        return stage::count();
    }
    ROWS.load(Ordering::Relaxed)
}

pub fn set_rows(rows: usize) {
    if stage::windowed() {
        return stage::truncate(rows);
    }
    ROWS.store(rows, Ordering::Relaxed);
}

/// Affiche des lignes déjà mises en forme.
pub fn print_lines(lines: &[Line]) {
    let columns = super::screen::columns();
    if let Some(last) = lines.last() {
        SPACED.store(last.is_blank(), Ordering::Relaxed);
    }
    let mut text = String::new();
    let mut rows = 0;
    for line in lines {
        for row in line.wrap(columns.saturating_sub(4)) {
            text += &row.ansi();
            text += "\r\n";
            rows += 1;
        }
    }
    ROWS.fetch_add(rows, Ordering::Relaxed);
    let mut out = io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Dans la fenêtre, un bouton remplace Ctrl+C.
fn for_window(message: &str) -> String {
    message
        .split('\n')
        .filter(|line| !line.contains("Appuyez sur Ctrl+C") || line.contains(" (Appuyez"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(" (Appuyez sur Ctrl+C pour arrêter)", "")
        .replace(" (Ctrl+C)", "")
        .replace("Ctrl+C", "l'arrêt")
}

pub fn say(message: &str) {
    if stage::windowed() {
        stage::push(format(&for_window(message)));
    } else if interactive() {
        let lines = format(message);
        let spaced = SPACED.load(Ordering::Relaxed);
        let skip = usize::from(spaced && lines.first().is_some_and(Line::is_blank));
        print_lines(&lines[skip..]);
    } else {
        println!("{message}");
    }
}

enum Tone {
    Good,
    Warn,
    Bad,
    Plain,
}

fn is_rule(line: &str) -> bool {
    line.len() >= 10 && (line.bytes().all(|b| b == b'=') || line.bytes().all(|b| b == b'!'))
}

fn section(title: &str) -> [Line; 2] {
    // Un titre en capitales crie ; un sigle entre parenthèses les garde.
    let (name, detail) = title.split_at(title.find('(').unwrap_or(title.len()));
    let letters: Vec<char> = name.chars().filter(|c| c.is_alphabetic()).collect();
    let shouting = letters.len() > 6 && letters.iter().all(|c| c.is_uppercase());
    let mut title = title.to_string();
    if shouting {
        let mut characters = name.chars();
        let first = characters.next().unwrap_or_default();
        title = format!("{first}{}{detail}", characters.as_str().to_lowercase());
    }
    [Line::new(), Line::new().bold(title, SUN)]
}

/// Retire les codes de couleur déjà présents dans un message.
fn without_colors(text: &str) -> String {
    let mut result = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\x1b' {
            characters.find(|c| c.is_ascii_alphabetic());
        } else {
            result.push(character);
        }
    }
    result
}

/// Sépare le symbole placé en tête d'un message.
fn tone(text: &str) -> (Tone, &str) {
    for (symbols, tone) in [
        (&["✅", "[OK]", "[SUCCESS]"][..], Tone::Good),
        (
            &["⚠", "🚨", "[Attention]", "[WARN]", "[Interruption]"],
            Tone::Warn,
        ),
        (&["❌", "[Erreur]", "[ERROR]"], Tone::Bad),
    ] {
        for symbol in symbols {
            if let Some(rest) = text.strip_prefix(symbol) {
                return (tone, rest.trim_start_matches('\u{fe0f}').trim_start());
            }
        }
    }
    // Les autres pictogrammes n'apportent rien une fois la mise en page faite.
    let is_picture = |c: char| {
        matches!(c, '\u{2139}' | '\u{21a9}' | '\u{23e9}'..='\u{23fa}' | '\u{2600}'..='\u{27bf}'
            | '\u{fe0f}' | '\u{1f300}'..='\u{1faff}')
    };
    let rest = text.trim_start_matches(is_picture);
    (
        Tone::Plain,
        if rest.len() < text.len() {
            rest.trim_start()
        } else {
            text
        },
    )
}

/// « Libellé : valeur » ou « [Libellé] valeur ».
fn pair(text: &str) -> Option<(&str, &str)> {
    let (label, value) = match text
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
    {
        Some(pair) => pair,
        None => text.split_once(" : ")?,
    };
    let label = label.trim();
    let fits = label.chars().count() < 40 && !label.contains(['•', '\\', '/', '«']);
    (fits && !label.is_empty()).then(|| (label, value.trim()))
}

fn body(text: &str, line: Line) -> Line {
    // Arborescence : le dessin et le détail s'effacent derrière le nom.
    if let Some(start) = text
        .find("── ")
        .filter(|_| text.starts_with(['├', '└', '│', ' ']))
    {
        let (branch, rest) = text.split_at(start + "── ".len());
        let (name, detail) = rest.split_once(" [").unwrap_or((rest, ""));
        let line = line.add(branch, RULE).add(name, TEXT);
        return if detail.is_empty() {
            line
        } else {
            line.add(format!("  {}", detail.trim_end_matches(']')), MUTED)
        };
    }
    match pair(text) {
        Some((label, value)) => {
            let room = LABEL_WIDTH.saturating_sub(line.width());
            let line = line.add(format!("{label:<room$} "), MUTED);
            let hang = line.width();
            line.add(value, TEXT).hang(hang)
        }
        None => line.add(text, TEXT),
    }
}

fn format(message: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let message = without_colors(message);
    // Un titre se trouve entre deux filets : celui qui le suit n'en ouvre pas un autre.
    let (mut framed, mut closing) = (false, false);
    for text in message
        .split('\n')
        .map(|line| line.trim_end_matches(['\r', ' ']))
    {
        if is_rule(text) {
            framed = !closing;
            closing = false;
            continue;
        }
        if let Some(title) = text
            .strip_prefix("--- ")
            .and_then(|rest| rest.strip_suffix(" ---"))
        {
            lines.extend(section(tone(title).1));
            continue;
        }
        let trimmed = text.trim_start();
        let indent = &text[..text.len() - trimmed.len()];
        let (tone, rest) = tone(trimmed);
        // Entre deux filets, une ligne sans valeur est un titre.
        let titled = framed && pair(rest).is_none() && !rest.is_empty();
        if titled && matches!(tone, Tone::Plain | Tone::Good) {
            lines.extend(section(rest));
            (framed, closing) = (false, true);
            continue;
        }
        let line = Line::new().add(indent, TEXT);
        lines.push(match tone {
            Tone::Good => body(rest, line.bold("✓  ", GOOD)),
            // « Erreurs : 0 » n'a rien d'une alerte.
            Tone::Warn | Tone::Bad if pair(rest).is_some_and(|(_, value)| value == "0") => {
                body(rest, line)
            }
            Tone::Warn => body(rest, line.bold("!  ", SUN)),
            Tone::Bad => line.bold("×  ", BAD).add(rest, TEXT),
            Tone::Plain if trimmed.contains("── ") => body(text, Line::new()),
            Tone::Plain => body(rest, line),
        });
    }
    // Un filet seul ne laisse rien à afficher.
    lines.dedup_by(|next, previous| next.is_blank() && previous.is_blank());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(message: &str) -> String {
        format(message)
            .iter()
            .map(Line::text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn messages_mis_en_forme() {
        let rule = "=".repeat(45);
        assert_eq!(text(&rule), "");
        assert_eq!(
            text(&format!("\n{rule}\n📊 BILAN DE L'OPÉRATION\n{rule}")),
            "\nBilan de l'opération"
        );
        assert_eq!(
            text(&format!("{rule}\nCOMPRESSION ULTRA (TAR.XZ)\n{rule}")),
            "\nCompression ultra (TAR.XZ)"
        );
        assert_eq!(text("--- ⚙️ MÉTHODE ---"), "\nMéthode");
        assert_eq!(text("✅ Images : 2/3"), format!("✓  {:<25} 2/3", "Images"));
        assert_eq!(text("⚠️  Introuvable"), "!  Introuvable");
        assert_eq!(text("❌ C:\\a.png : illisible"), "×  C:\\a.png : illisible");
        assert_eq!(text("[Sortie] a.zip"), format!("{:<28} a.zip", "Sortie"));
        assert_eq!(text("  \x1b[91m[ERROR] non\x1b[0m"), "  ×  non");
        assert_eq!(text("│   └── a/ [3 Ko | 1]"), "│   └── a/  3 Ko | 1");
        assert_eq!(
            text(&format!("{rule}\nTOP\n{rule}\n  1. a")),
            "\nTOP\n  1. a"
        );
        assert_eq!(text("⚠️  Erreurs : 0"), format!("{:<28} 0", "Erreurs"));
        assert_eq!(text("    • C:\\x : y"), "    • C:\\x : y");
    }
}

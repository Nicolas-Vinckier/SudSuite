//! Menu plein écran : rubriques, outils, installation et mises à jour.

use std::io;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};

use super::console::run_cli;
use super::install;
use super::launcher::{Entry, Tool};
use super::question::{pause, Question};
use super::screen::{header, is_interrupt, keys, Line, Screen, MUTED, SUN, TEXT};
use super::store;
use super::style::{begin, print_header, rows};

const REFRESH: Duration = Duration::from_millis(250);
/// Lignes de l'en-tête : au-delà, l'outil a affiché quelque chose à lire.
const HEADER_ROWS: usize = 4;
const SETUP: &str = "Installation et mises à jour";

struct Row {
    label: String,
    detail: String,
}

enum Action {
    Stay,
    Open(usize),
    Leave,
    Quit,
}

struct Menu {
    title: String,
    place: String,
    rows: Vec<Row>,
    chosen: usize,
    escape: &'static str,
}

impl Menu {
    fn press(&mut self, key: &KeyEvent) -> Action {
        let count = self.rows.len();
        match key.code {
            _ if is_interrupt(key) => return Action::Quit,
            KeyCode::Up => self.chosen = (self.chosen + count - 1) % count,
            KeyCode::Down | KeyCode::Tab => self.chosen = (self.chosen + 1) % count,
            KeyCode::Home => self.chosen = 0,
            KeyCode::End => self.chosen = count - 1,
            KeyCode::Enter | KeyCode::Right => return Action::Open(self.chosen),
            KeyCode::Esc | KeyCode::Left | KeyCode::Backspace | KeyCode::Char('0' | 'q') => {
                return Action::Leave
            }
            KeyCode::Char(digit) => {
                let index = digit.to_digit(10).map(|digit| digit as usize - 1);
                if let Some(index) = index.filter(|index| *index < count) {
                    self.chosen = index;
                    return Action::Open(index);
                }
            }
            _ => {}
        }
        Action::Stay
    }

    fn lines(&self, width: usize) -> Vec<Line> {
        let mut lines = header(&self.title, &self.place, width).to_vec();
        let column = self
            .rows
            .iter()
            .map(|row| row.label.chars().count())
            .max()
            .unwrap_or(0)
            + 4;
        for (index, row) in self.rows.iter().enumerate() {
            let number = format!("{}   ", index + 1);
            let room = width.saturating_sub(column + 6);
            let mut detail = row.detail.clone();
            if detail.chars().count() > room {
                detail = detail.chars().take(room.saturating_sub(1)).collect();
                detail.push('…');
            }
            let label = format!("{:<column$}", row.label);
            lines.push(if index == self.chosen {
                Line::new()
                    .bold(format!("› {number}"), SUN)
                    .bold(label, TEXT)
                    .add(detail, TEXT)
                    .raised()
            } else {
                Line::new()
                    .add(format!("  {number}"), MUTED)
                    .add(label, TEXT)
                    .add(detail, MUTED)
            });
        }
        lines.push(Line::new());
        lines.push(keys(&[
            ("↑ ↓", "choisir"),
            ("Entrée", "ouvrir"),
            ("Échap", self.escape),
        ]));
        lines
    }

    /// Attend un choix ; `None` pour revenir. `refresh` complète le menu affiché.
    fn ask(&mut self, mut refresh: impl FnMut(&mut Menu)) -> io::Result<Option<usize>> {
        let mut screen = Screen::open()?;
        loop {
            refresh(self);
            screen.draw(&self.lines(screen.width()))?;
            let Some(key) = screen.key(REFRESH)? else {
                continue;
            };
            match self.press(&key) {
                Action::Stay => {}
                Action::Open(index) => return Ok(Some(index)),
                Action::Leave => return Ok(None),
                Action::Quit => return Err(io::ErrorKind::UnexpectedEof.into()),
            }
        }
    }
}

/// Outils regroupés par rubrique, dans l'ordre des catégories.
pub fn sections(entries: &'static [Entry]) -> Vec<(&'static str, Vec<&'static Entry>)> {
    let mut sections: Vec<(&str, Vec<&Entry>)> = Vec::new();
    for entry in entries {
        let found = match entry.tool {
            Tool::Menu(entries) => self::sections(entries),
            Tool::Run(_) => vec![(entry.group, vec![entry])],
        };
        for (group, tools) in found {
            match sections.iter_mut().find(|(name, _)| *name == group) {
                Some((_, known)) => known.extend(tools),
                None => sections.push((group, tools)),
            }
        }
    }
    sections
}

/// Annonce l'outil, pour son en-tête.
pub fn announce(entry: &Entry) {
    begin(entry.label, &format!("{} / {}", entry.group, entry.key));
}

/// Attend une touche si l'outil a laissé quelque chose à lire.
fn wait_reading() -> io::Result<()> {
    if rows() > HEADER_ROWS {
        pause("revenir au menu")?;
    }
    Ok(())
}

fn browse_tools(group: &str, tools: &[&Entry], escape: &'static str) -> io::Result<()> {
    let mut menu = Menu {
        title: group.into(),
        place: "SudSuite".into(),
        rows: tools
            .iter()
            .map(|entry| Row {
                label: entry.label.into(),
                detail: entry.detail.into(),
            })
            .collect(),
        chosen: 0,
        escape,
    };
    while let Some(index) = menu.ask(|_| ())? {
        let entry = tools[index];
        announce(entry);
        if let Tool::Run(run) = entry.tool {
            run_cli(|| run(&[]));
        }
        wait_reading()?;
    }
    Ok(())
}

/// Renvoie `true` si le programme vient d'être remplacé et doit se fermer.
fn setup(program: &'static str) -> io::Result<bool> {
    print_header();
    if store::is_store() {
        say!("Version : {}", install::VERSION);
        say!("{}", store::MANAGED);
        return Ok(false);
    }
    loop {
        let automatic = install::is_automatic();
        let installed = install::is_installed(program);
        say!("Version : {}", install::VERSION);
        let mut options = vec![(
            "1",
            "Chercher une mise à jour",
            "Et l'installer si elle existe.",
        )];
        if installed {
            options.push((
                "2",
                "Désinstaller la commande",
                "Vos réglages sont conservés.",
            ));
        } else {
            options.push((
                "2",
                "Installer la commande",
                "Pour la lancer depuis n'importe quel terminal.",
            ));
        }
        options.push(if automatic {
            (
                "3",
                "Ne plus chercher seul",
                "Aujourd'hui : une fois par jour, sur GitHub.",
            )
        } else {
            (
                "3",
                "Chercher chaque jour",
                "Prévient dans le menu, n'installe rien.",
            )
        });
        options.push(("0", "Retour", ""));
        match &*Question::new("Action").choose("", &options)? {
            "1" if install::update(program)? == install::Update::Done => return Ok(true),
            "1" => {}
            "2" if installed => drop(install::uninstall(program)?),
            "2" => drop(install::install(program)?),
            "3" => {
                install::set_automatic(!automatic)?;
                let state = if automatic {
                    "désactivée"
                } else {
                    "activée"
                };
                say!("✅ Recherche automatique {state}.");
            }
            _ => {
                begin("", "");
                return Ok(false);
            }
        }
        say!();
    }
}

/// Parcourt les outils jusqu'à ce que l'utilisateur quitte.
pub fn browse(title: &str, entries: &'static [Entry], program: &'static str) -> io::Result<u8> {
    let sections = sections(entries);
    if let [(group, tools)] = &sections[..] {
        browse_tools(group, tools, "quitter")?;
        return Ok(0);
    }
    let mut rows: Vec<Row> = sections
        .iter()
        .map(|(group, tools)| Row {
            label: group.to_string(),
            detail: tools
                .iter()
                .map(|entry| entry.short)
                .collect::<Vec<_>>()
                .join(", "),
        })
        .collect();
    rows.push(Row {
        label: SETUP.into(),
        detail: format!("version {}", install::VERSION),
    });
    let mut menu = Menu {
        title: title.into(),
        place: String::new(),
        rows,
        chosen: 0,
        escape: "quitter",
    };
    // La recherche ne retarde pas le menu, et n'installe jamais rien.
    let newer: Receiver<Option<String>> = {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(install::newer_version()));
        receiver
    };
    loop {
        let choice = menu.ask(|menu| {
            if let Ok(Some(version)) = newer.try_recv() {
                if let Some(row) = menu.rows.last_mut() {
                    row.detail = format!("version {version} disponible");
                }
                menu.place = "Mise à jour disponible".into();
            }
        })?;
        match choice {
            None => return Ok(0),
            Some(index) if index < sections.len() => {
                let (group, tools) = &sections[index];
                browse_tools(group, tools, "revenir")?;
            }
            Some(_) => {
                begin(SETUP, "");
                let mut replaced = false;
                run_cli(|| {
                    replaced = setup(program)?;
                    Ok(0)
                });
                if replaced {
                    pause("fermer")?;
                    return Ok(0);
                }
                wait_reading()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    #[test]
    fn navigation_au_clavier() {
        let mut menu = Menu {
            title: "SudSuite".into(),
            place: String::new(),
            rows: ["Images", "Documents"]
                .map(|label| Row {
                    label: label.into(),
                    detail: "détail".into(),
                })
                .into(),
            chosen: 0,
            escape: "quitter",
        };
        let mut press = |code| menu.press(&KeyEvent::new(code, KeyModifiers::NONE));
        assert!(matches!(press(KeyCode::Up), Action::Stay));
        assert!(matches!(press(KeyCode::Enter), Action::Open(1)));
        assert!(matches!(press(KeyCode::Char('1')), Action::Open(0)));
        assert!(matches!(press(KeyCode::Char('7')), Action::Stay));
        assert!(matches!(press(KeyCode::Char('0')), Action::Leave));
        assert!(matches!(press(KeyCode::Esc), Action::Leave));
        let lines = menu.lines(80);
        assert!(lines[3].text().starts_with("› 1   Images       détail"));
    }

    #[test]
    fn chaque_outil_a_sa_rubrique() {
        let sections = sections(crate::PACKAGES);
        let sizes: Vec<_> = sections
            .iter()
            .map(|(name, tools)| (*name, tools.len()))
            .collect();
        assert_eq!(
            sizes,
            [
                ("Images", 8),
                ("Documents", 4),
                ("Fichiers et dossiers", 3),
                ("Vidéo et audio", 3),
                ("Synchronisation", 2),
                ("Sécurité", 2)
            ]
        );
    }
}

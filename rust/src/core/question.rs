//! Questions posées au clavier.
//!
//! Dans un terminal, la question se redessine sur place puis laisse une ligne
//! « ✓ Libellé  réponse ». Ailleurs, le texte complet est affiché et la réponse
//! est lue sur une ligne.

use std::fmt;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{self, Clear, ClearType};
use crossterm::{cursor, queue};

use super::console::ask;
use super::files::{clean_input_path, expand_user};
use super::screen::{
    interactive, is_interrupt, keys, usable_width, Line, BAD, GOOD, MUTED, SUN, TEXT,
};
use super::stage::{self, Ask, Choice, Place, Reply as Sent};
use super::style::{print_lines, rows, set_rows};

const LABEL_WIDTH: usize = 25;
const YES_NO: [(&str, &str, &str); 2] = [("o", "Oui", ""), ("n", "Non", "")];

/// Sortie d'une question sans réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leave {
    /// Revenir à la question précédente.
    Back,
    /// Abandonner l'opération.
    Cancel,
}

impl fmt::Display for Leave {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("Annulé.")
    }
}

impl std::error::Error for Leave {}

fn leave(error: &io::Error) -> Option<Leave> {
    error.get_ref()?.downcast_ref().copied()
}

/// Vrai si l'utilisateur a quitté une question avec Échap.
pub fn is_cancel(error: &io::Error) -> bool {
    leave(error).is_some()
}

/// Réponses déjà données dans le formulaire en cours.
#[derive(Default)]
struct Form {
    active: bool,
    answers: Vec<String>,
    position: usize,
    /// Réponse que l'utilisateur est revenu changer.
    draft: String,
    start: usize,
}

static FORM: Mutex<Form> = Mutex::new(Form {
    active: false,
    answers: Vec::new(),
    position: 0,
    draft: String::new(),
    start: 0,
});

fn form() -> MutexGuard<'static, Form> {
    FORM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Oublie un formulaire interrompu.
pub fn forget() {
    *form() = Form::default();
}

/// Pose une suite de questions où Échap revient à la précédente.
///
/// `questions` est alors relancée avec les réponses déjà données : elle ne
/// doit rien modifier sur le disque.
pub fn steps<T>(mut questions: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    if !interactive() {
        return questions();
    }
    let start = rows();
    *form() = Form {
        active: true,
        start,
        ..Form::default()
    };
    let result = loop {
        form().position = 0;
        let result = questions();
        if !matches!(&result, Err(error) if leave(error) == Some(Leave::Back)) {
            break result;
        }
        {
            let mut form = form();
            form.draft = form.answers.pop().unwrap_or_default();
        }
        erase(rows() - start);
        set_rows(start);
    };
    forget();
    result
}

fn erase(rows: usize) {
    if stage::windowed() {
        return;
    }
    let height = terminal::size().map_or(25, |(_, height)| usize::from(height));
    let up = rows.min(height.saturating_sub(1)) as u16;
    let mut out = io::stdout();
    if up > 0 {
        let _ = queue!(out, cursor::MoveUp(up));
    }
    let _ = queue!(
        out,
        cursor::MoveToColumn(0),
        Clear(ClearType::FromCursorDown)
    );
    let _ = out.flush();
}

/// Clavier en lecture directe, le temps d'une question.
struct Keyboard;

impl Keyboard {
    fn open() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let _ = queue!(io::stdout(), cursor::Hide);
        Ok(Keyboard)
    }

    fn key(&self) -> io::Result<KeyEvent> {
        loop {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Release {
                    return Ok(key);
                }
            }
        }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = crossterm::execute!(io::stdout(), cursor::Show);
        let _ = terminal::disable_raw_mode();
    }
}

/// Attend une touche avant de poursuivre.
pub fn pause(action: &str) -> io::Result<()> {
    print_lines(&[Line::new(), keys(&[("Entrée", action)])]);
    let keyboard = Keyboard::open()?;
    loop {
        let key = keyboard.key()?;
        if is_interrupt(&key) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ')) {
            return Ok(());
        }
    }
}

type Check<'a> = &'a dyn Fn(&str) -> Result<(), String>;

/// Question : `label` nomme la réponse, `hint` aide à la donner.
pub struct Question<'a> {
    label: &'a str,
    hint: &'a str,
    default: &'a str,
    check: Option<Check<'a>>,
    place: Place,
}

enum Reply {
    Stay,
    Done(String),
    Leave,
}

/// État de la question affichée.
struct Input<'a> {
    text: String,
    chosen: usize,
    message: Option<String>,
    options: &'a [(&'a str, &'a str, &'a str)],
}

impl<'a> Question<'a> {
    pub fn new(label: &'a str) -> Self {
        Question {
            label,
            hint: "",
            default: "",
            check: None,
            place: Place::None,
        }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// Réponse affichée quand la saisie est vide.
    pub fn default(mut self, default: &'a str) -> Self {
        self.default = default;
        self
    }

    /// Contrôle appliqué avant de valider ; `Err` explique quoi corriger.
    pub fn check(mut self, check: Check<'a>) -> Self {
        self.check = Some(check);
        self
    }

    /// Fichier ou dossier attendu : la fenêtre propose de le choisir.
    pub fn place(mut self, place: Place) -> Self {
        self.place = place;
        self
    }

    /// Texte libre ; `plain` est la question complète pour le mode ligne.
    pub fn text(self, plain: &str) -> io::Result<String> {
        if !interactive() {
            return ask(plain);
        }
        self.run(&[])
    }

    /// Choix parmi `(réponse, nom, détail)` ; Échap choisit la réponse « 0 ».
    pub fn choose(self, plain: &str, options: &[(&str, &str, &str)]) -> io::Result<String> {
        if !interactive() {
            return ask(plain);
        }
        self.run(options)
    }

    /// Oui (`o`) ou non (`n`) ; en mode ligne, la saisie est rendue telle quelle.
    pub fn yes_no(self, plain: &str) -> io::Result<String> {
        self.choose(plain, &YES_NO)
    }

    /// Comme `choose`, jusqu'à une réponse connue ; l'option `n` se choisit par `n`.
    pub fn pick<T: Copy>(self, plain: &str, options: &[(T, &str, &str)]) -> io::Result<T> {
        let keys: Vec<String> = (1..=options.len()).map(|key| key.to_string()).collect();
        let shown: Vec<_> = keys
            .iter()
            .zip(options)
            .map(|(key, (_, name, detail))| (&**key, *name, *detail))
            .collect();
        loop {
            let answer = if interactive() {
                self.run(&shown)?
            } else {
                ask(plain)?
            };
            if let Some(index) = keys.iter().position(|key| *key == answer) {
                return Ok(options[index].0);
            }
            say!("❌ Choix invalide.");
        }
    }

    fn run(&self, options: &[(&str, &str, &str)]) -> io::Result<String> {
        let known = {
            let mut form = form();
            let known = form.answers.get(form.position).cloned();
            form.position += usize::from(form.active);
            known
        };
        let answer = match known {
            Some(answer) => answer,
            None => {
                let answer = if stage::windowed() {
                    self.ask_window(options)?
                } else {
                    self.interact(options)?
                };
                let mut form = form();
                if form.active {
                    form.answers.push(answer.clone());
                }
                answer
            }
        };
        if stage::windowed() {
            let form = form();
            let step = form.active.then(|| form.position - 1);
            drop(form);
            stage::answered(step, self.label, self.shown(&answer, options));
        } else {
            print_lines(&[self.summary(&answer, options)]);
        }
        Ok(answer)
    }

    fn ask_window(&self, options: &[(&str, &str, &str)]) -> io::Result<String> {
        let choices = options.iter().map(|(key, name, detail)| Choice {
            key: key.to_string(),
            name: name.to_string(),
            detail: detail.replace("Ctrl+C", "l'arrêt"),
        });
        let (draft, start) = {
            let mut form = form();
            let start = form.active.then_some(form.start);
            (std::mem::take(&mut form.draft), start)
        };
        let ask = Ask {
            label: self.label.into(),
            hint: self.hint.into(),
            default: self.default.into(),
            choices: choices.collect(),
            place: self.place,
            draft,
            error: None,
            form: start,
        };
        let check = |answer: &str| self.check.map_or(Ok(()), |check| check(answer));
        match stage::ask(ask, check) {
            Sent::Answer(answer) => Ok(answer.trim().into()),
            Sent::BackTo(step) => {
                form().answers.truncate(step + 1);
                Err(io::Error::other(Leave::Back))
            }
            Sent::Abort => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    fn interact(&self, options: &[(&str, &str, &str)]) -> io::Result<String> {
        let mut input = Input {
            text: String::new(),
            chosen: options
                .iter()
                .position(|(key, ..)| *key == self.default)
                .unwrap_or(0),
            message: None,
            options,
        };
        let keyboard = Keyboard::open()?;
        let start = rows();
        loop {
            let width = usable_width();
            let lines: Vec<Line> = self
                .lines(&input, width)
                .into_iter()
                .map(|line| line.cut(width))
                .collect();
            print_lines(&lines);
            let mut reply = self.press(&mut input, &keyboard.key()?)?;
            // Un chemin collé arrive touche par touche : une seule mise à jour suffit.
            while matches!(reply, Reply::Stay)
                && event::poll(std::time::Duration::ZERO).unwrap_or(false)
            {
                reply = match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        self.press(&mut input, &key)?
                    }
                    _ => Reply::Stay,
                };
            }
            erase(rows() - start);
            set_rows(start);
            match reply {
                Reply::Stay => {}
                Reply::Done(answer) => return Ok(answer),
                Reply::Leave => {
                    let back = !form().answers.is_empty();
                    let leave = if back { Leave::Back } else { Leave::Cancel };
                    return Err(io::Error::other(leave));
                }
            }
        }
    }

    fn press(&self, input: &mut Input, key: &KeyEvent) -> io::Result<Reply> {
        if is_interrupt(key) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if input.options.is_empty() {
            return Ok(self.press_text(input, key));
        }
        let count = input.options.len();
        Ok(match key.code {
            KeyCode::Up => {
                input.chosen = (input.chosen + count - 1) % count;
                Reply::Stay
            }
            KeyCode::Down | KeyCode::Tab => {
                input.chosen = (input.chosen + 1) % count;
                Reply::Stay
            }
            KeyCode::Left | KeyCode::Right if self.is_yes_no(input.options) => {
                input.chosen = 1 - input.chosen;
                Reply::Stay
            }
            KeyCode::Enter => Reply::Done(input.options[input.chosen].0.to_string()),
            KeyCode::Char(letter) => {
                let letter = letter.to_lowercase().to_string();
                let known = input.options.iter().any(|(key, ..)| *key == letter);
                if known {
                    Reply::Done(letter)
                } else {
                    Reply::Stay
                }
            }
            KeyCode::Esc if form().answers.is_empty() => {
                match input.options.iter().any(|(key, ..)| *key == "0") {
                    true => Reply::Done("0".into()),
                    false => Reply::Leave,
                }
            }
            KeyCode::Esc => Reply::Leave,
            _ => Reply::Stay,
        })
    }

    fn press_text(&self, input: &mut Input, key: &KeyEvent) -> Reply {
        match key.code {
            KeyCode::Esc => return Reply::Leave,
            KeyCode::Backspace => {
                input.text.pop();
            }
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => input.text.clear(),
            KeyCode::Char(letter) => input.text.push(letter),
            KeyCode::Enter => {
                let answer = input.text.trim().to_string();
                match self.check.map_or(Ok(()), |check| check(&answer)) {
                    Ok(()) => return Reply::Done(answer),
                    Err(message) => {
                        input.message = Some(message);
                        return Reply::Stay;
                    }
                }
            }
            _ => return Reply::Stay,
        }
        input.message = None;
        Reply::Stay
    }

    fn is_yes_no(&self, options: &[(&str, &str, &str)]) -> bool {
        options == YES_NO
    }

    fn lines(&self, input: &Input, width: usize) -> Vec<Line> {
        let mut lines = vec![
            Line::new().raised(),
            Line::new().bold("›  ", SUN).bold(self.label, TEXT).raised(),
        ];
        let margin = || Line::new().add("   ", TEXT);
        if !self.hint.is_empty() {
            lines.push(margin().add(self.hint, MUTED).raised());
        }
        let back = input.options.iter().any(|(_, name, _)| *name == "Retour");
        let escape = if back || !form().answers.is_empty() {
            "revenir"
        } else {
            "quitter"
        };
        if input.options.is_empty() {
            // La fin d'un long chemin est la partie utile à relire.
            let hidden = input
                .text
                .chars()
                .count()
                .saturating_sub(width.saturating_sub(5));
            let text: String = input.text.chars().skip(hidden).collect();
            let mut line = margin().add(text, TEXT).add("█", SUN);
            if input.text.is_empty() {
                line = line.add(self.default, MUTED);
            }
            lines.push(line.raised());
            if let Some(message) = &input.message {
                lines.push(margin().add(message, BAD).raised());
            }
        } else {
            let column = input
                .options
                .iter()
                .map(|(_, name, _)| name.chars().count())
                .max()
                .unwrap_or(0)
                + 3;
            for (index, (_, name, detail)) in input.options.iter().enumerate() {
                let line = if index == input.chosen {
                    margin()
                        .bold(format!("● {name:<column$}"), SUN)
                        .add(*detail, TEXT)
                } else {
                    margin()
                        .add(format!("○ {name:<column$}"), MUTED)
                        .add(*detail, MUTED)
                };
                lines.push(line.raised());
            }
        }
        lines.push(Line::new().raised());
        lines.push(if input.options.is_empty() {
            keys(&[("Entrée", "valider"), ("Échap", escape)])
        } else {
            keys(&[("↑ ↓", "choisir"), ("Entrée", "valider"), ("Échap", escape)])
        });
        lines
    }

    fn shown<'s>(&'s self, answer: &'s str, options: &'s [(&str, &str, &str)]) -> &'s str {
        match options.iter().find(|(key, ..)| *key == answer) {
            Some((_, name, _)) => name,
            None if answer.is_empty() && self.default.is_empty() => "aucun",
            None if answer.is_empty() => self.default,
            None => answer,
        }
    }

    fn summary(&self, answer: &str, options: &[(&str, &str, &str)]) -> Line {
        let shown = self.shown(answer, options);
        Line::new()
            .bold("✓  ", GOOD)
            .add(format!("{:<LABEL_WIDTH$} ", self.label), MUTED)
            .add(shown, TEXT)
            .hang(LABEL_WIDTH + 4)
    }
}

/// Le chemin, sans ses guillemets, existe.
pub fn exists(answer: &str) -> Result<(), String> {
    let path = clean_input_path(answer);
    match path.as_str() {
        "" => Err("Indiquez un chemin, ou glissez l'élément dans la fenêtre.".into()),
        path if expand_user(path).exists() => Ok(()),
        path => Err(format!("Introuvable : {path}")),
    }
}

/// Le chemin désigne un dossier existant.
pub fn is_folder(answer: &str) -> Result<(), String> {
    exists(answer)?;
    if Path::new(&expand_user(&clean_input_path(answer))).is_dir() {
        Ok(())
    } else {
        Err("Un dossier est attendu, pas un fichier.".into())
    }
}

/// Une réponse est obligatoire.
pub fn required(answer: &str) -> Result<(), String> {
    if answer.is_empty() {
        return Err("Une réponse est nécessaire.".into());
    }
    Ok(())
}

/// Nombre entier dans l'intervalle ; vide, garde la valeur par défaut.
pub fn between(minimum: u32, maximum: u32) -> impl Fn(&str) -> Result<(), String> {
    move |answer| match answer.parse::<u32>() {
        _ if answer.is_empty() => Ok(()),
        Ok(number) if (minimum..=maximum).contains(&number) => Ok(()),
        _ if maximum == u32::MAX => Err(format!("Indiquez un nombre entier, au moins {minimum}.")),
        _ => Err(format!(
            "Indiquez un nombre entier de {minimum} à {maximum}."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn choix_et_saisie_au_clavier() {
        let options = [
            ("1", "Un", "premier"),
            ("2", "Deux", ""),
            ("0", "Quitter", ""),
        ];
        let question = Question::new("Action");
        let mut input = Input {
            text: String::new(),
            chosen: 0,
            message: None,
            options: &options,
        };
        let press = |input: &mut Input, code| match question.press(input, &key(code)).unwrap() {
            Reply::Done(answer) => answer,
            Reply::Stay => "…".into(),
            Reply::Leave => "quitter".into(),
        };
        assert_eq!(press(&mut input, KeyCode::Up), "…");
        assert_eq!(press(&mut input, KeyCode::Enter), "0");
        assert_eq!(press(&mut input, KeyCode::Char('2')), "2");
        assert_eq!(press(&mut input, KeyCode::Char('9')), "…");
        assert_eq!(press(&mut input, KeyCode::Esc), "0");
        let summary = question.summary("1", &options).text();
        assert!(summary.starts_with("✓  Action") && summary.ends_with("Un"));

        let check = between(1, 100);
        let question = Question::new("Qualité").default("80").check(&check);
        input.options = &[];
        for code in [KeyCode::Char('5'), KeyCode::Char('0'), KeyCode::Char('0')] {
            question.press(&mut input, &key(code)).unwrap();
        }
        assert!(matches!(
            question.press(&mut input, &key(KeyCode::Enter)),
            Ok(Reply::Stay)
        ));
        assert!(input.message.is_some());
        question
            .press(&mut input, &key(KeyCode::Backspace))
            .unwrap();
        assert!(input.message.is_none());
        assert!(matches!(
            question.press(&mut input, &key(KeyCode::Enter)),
            Ok(Reply::Done(answer)) if answer == "50"
        ));
        assert!(question.summary("", &[]).text().ends_with("80"));
        assert!(is_folder(".").is_ok() && is_folder("Cargo.toml").is_err());
        assert!(exists("absent").is_err() && required("").is_err());
        assert!(is_cancel(&io::Error::other(Leave::Back)));
    }
}

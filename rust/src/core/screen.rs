//! Écran du terminal redessiné sur place : lignes colorées et touches.

use std::io::{self, IsTerminal, Stdout, Write};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetBackgroundColor};
use crossterm::terminal::{
    self, BeginSynchronizedUpdate, Clear, ClearType, DisableLineWrap, EnableLineWrap,
    EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{cursor, execute, queue};

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

const GROUND: Color = rgb(16, 22, 31);
const RAISED: Color = rgb(26, 35, 48);
pub const TEXT: Color = rgb(220, 228, 238);
pub const MUTED: Color = rgb(151, 165, 184);
pub const RULE: Color = rgb(58, 73, 92);
pub const SUN: Color = rgb(244, 193, 82);
pub const GOOD: Color = rgb(111, 214, 184);
pub const BAD: Color = rgb(255, 158, 128);

const MARGIN: usize = 3;
const MAX_WIDTH: usize = 104;

/// Vrai si l'utilisateur est devant un terminal ; sinon, les outils posent
/// leurs questions ligne par ligne, ce qui convient aussi aux scripts.
pub fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

#[derive(Clone, Default)]
pub struct Line {
    parts: Vec<(String, Color, bool)>,
    raised: bool,
}

impl Line {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(mut self, text: impl Into<String>, color: Color) -> Self {
        self.parts.push((text.into(), color, false));
        self
    }

    pub fn bold(mut self, text: impl Into<String>, color: Color) -> Self {
        self.parts.push((text.into(), color, true));
        self
    }

    /// Fond plus clair, pour la question en cours.
    pub fn raised(mut self) -> Self {
        self.raised = true;
        self
    }

    pub fn append(&mut self, other: Line) {
        self.parts.extend(other.parts);
    }

    pub fn width(&self) -> usize {
        self.parts
            .iter()
            .map(|(text, ..)| text.chars().count())
            .sum()
    }

    fn is_blank(&self) -> bool {
        !self.raised && self.width() == 0
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        self.parts.iter().map(|(text, ..)| &**text).collect()
    }
}

/// Titre à gauche, repère à droite, puis un filet.
pub fn header(title: &str, place: &str, width: usize) -> [Line; 3] {
    let line = Line::new().bold(title, SUN);
    let gap = width.saturating_sub(line.width() + place.chars().count());
    [
        line.add(" ".repeat(gap), TEXT).add(place, MUTED),
        Line::new().add("─".repeat(width), RULE),
        Line::new(),
    ]
}

pub fn bar(ratio: f64, width: usize, color: Color) -> Line {
    let filled = (ratio.clamp(0.0, 1.0) * width as f64).round() as usize;
    Line::new()
        .add("━".repeat(filled), color)
        .add("━".repeat(width - filled), RULE)
}

pub fn keys(keys: &[(&str, &str)]) -> Line {
    keys.iter().fold(Line::new(), |line, (key, action)| {
        line.bold(*key, TEXT).add(format!(" {action}   "), MUTED)
    })
}

/// Terminal en mode écran ; tout est remis en place à la fin, même en cas d'erreur.
pub struct Screen(Stdout);

impl Screen {
    pub fn open() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut screen = Screen(io::stdout());
        execute!(
            screen.0,
            EnterAlternateScreen,
            DisableLineWrap,
            cursor::Hide
        )?;
        Ok(screen)
    }

    /// Largeur utile, marges déduites.
    pub fn width(&self) -> usize {
        let width = terminal::size().map_or(80, |(width, _)| usize::from(width));
        width.saturating_sub(2 * MARGIN).clamp(20, MAX_WIDTH)
    }

    pub fn draw(&mut self, lines: &[Line]) -> io::Result<()> {
        let (columns, height) = terminal::size().unwrap_or((80, 25));
        let (columns, height) = (usize::from(columns), usize::from(height));
        let lines = fit(lines, height.saturating_sub(1));
        let color = std::env::var_os("NO_COLOR").is_none();
        queue!(self.0, BeginSynchronizedUpdate)?;
        for row in 0..height {
            let line = row.checked_sub(1).and_then(|index| lines.get(index));
            queue!(self.0, cursor::MoveTo(0, row as u16))?;
            if color {
                queue!(self.0, SetBackgroundColor(GROUND))?;
            }
            if let Some(line) = line {
                self.draw_line(line, columns, color)?;
            }
            queue!(self.0, Clear(ClearType::UntilNewLine))?;
        }
        queue!(self.0, ResetColor, EndSynchronizedUpdate)?;
        self.0.flush()
    }

    fn draw_line(&mut self, line: &Line, columns: usize, color: bool) -> io::Result<()> {
        let raised = line.raised && color;
        // Le fond clair dépasse d'un caractère de chaque côté du texte.
        queue!(self.0, Print(" ".repeat(MARGIN - 1)))?;
        if raised {
            queue!(self.0, SetBackgroundColor(RAISED))?;
        }
        queue!(self.0, Print(" "))?;
        let limit = columns.saturating_sub(2 * MARGIN).clamp(20, MAX_WIDTH);
        let mut left = limit;
        for (text, foreground, bold) in &line.parts {
            let text: String = text.chars().take(left).collect();
            left -= text.chars().count();
            if color {
                queue!(self.0, crossterm::style::SetForegroundColor(*foreground))?;
            }
            if *bold {
                queue!(self.0, SetAttribute(Attribute::Bold))?;
            }
            queue!(
                self.0,
                Print(text),
                SetAttribute(Attribute::NormalIntensity)
            )?;
        }
        if raised {
            queue!(
                self.0,
                Print(" ".repeat(left + 1)),
                SetBackgroundColor(GROUND)
            )?;
        }
        Ok(())
    }

    /// Touche suivante, ou `None` après `timeout` ou un changement de taille.
    pub fn key(&mut self, timeout: Duration) -> io::Result<Option<KeyEvent>> {
        if !event::poll(timeout)? {
            return Ok(None);
        }
        Ok(match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => Some(key),
            _ => None,
        })
    }

    /// Vrai si des touches attendent déjà, comme pendant un collage.
    pub fn pending(&self) -> bool {
        event::poll(Duration::ZERO).unwrap_or(false)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            self.0,
            ResetColor,
            EnableLineWrap,
            cursor::Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub fn is_interrupt(key: &KeyEvent) -> bool {
    key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Dans un terminal trop bas, retire d'abord les lignes vides, puis le milieu :
/// le titre et les touches restent visibles.
fn fit(lines: &[Line], height: usize) -> Vec<Line> {
    if lines.len() <= height {
        return lines.to_vec();
    }
    let mut lines: Vec<Line> = lines
        .iter()
        .filter(|line| !line.is_blank())
        .cloned()
        .collect();
    if lines.len() > height {
        if let Some(last) = lines.pop() {
            lines.truncate(height.saturating_sub(1));
            lines.push(last);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lignes_adaptees_a_la_hauteur() {
        let line = |text: &str| Line::new().add(text, TEXT);
        let lines = [line("titre"), Line::new(), line("a"), line("b"), line("0")];
        let texts = |height| {
            fit(&lines, height)
                .iter()
                .map(Line::text)
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(5).len(), 5);
        assert_eq!(texts(4), ["titre", "a", "b", "0"]);
        assert_eq!(texts(3), ["titre", "a", "0"]);
        assert_eq!(bar(0.5, 10, SUN).width(), 10);
        assert_eq!(header("Titre", "Images", 40)[0].width(), 40);
    }
}

//! Affichage de l'avancement sur une seule ligne du terminal.

use std::io::{self, IsTerminal, Write};
use std::time::{Duration, Instant};

use super::format::format_elapsed;

const BAR_LENGTH: usize = 24;
const REFRESH: Duration = Duration::from_millis(100);

/// Ligne réécrite sur place, coupée à la largeur du terminal.
#[derive(Default)]
pub struct StatusLine {
    length: usize,
}

impl StatusLine {
    pub fn render(&mut self, line: &str) {
        let width = terminal_size::terminal_size().map_or(100, |(width, _)| usize::from(width.0));
        let visible = fit(line, width.max(20) - 1);
        let length = visible.chars().count();
        let padding = " ".repeat(self.length.saturating_sub(length));
        print!("\r{visible}{padding}");
        let _ = io::stdout().flush();
        self.length = length;
    }

    /// Passe à la ligne si quelque chose a été affiché.
    pub fn close(&mut self) {
        if self.length > 0 {
            println!();
            self.length = 0;
        }
    }
}

fn fit(line: &str, width: usize) -> String {
    line.replace('\n', " ").chars().take(width).collect()
}

/// Barre d'avancement d'un lot de fichiers ; muette hors d'un terminal.
pub struct Progress {
    label: &'static str,
    total: usize,
    done: usize,
    started: Instant,
    rendered: Option<Instant>,
    enabled: bool,
    line: StatusLine,
}

impl Progress {
    pub fn new(label: &'static str, total: usize) -> Self {
        Progress {
            label,
            total,
            done: 0,
            started: Instant::now(),
            rendered: None,
            enabled: io::stdout().is_terminal(),
            line: StatusLine::default(),
        }
    }

    pub fn advance(&mut self, item: &str) {
        self.done += 1;
        let due = self.rendered.is_none_or(|last| last.elapsed() >= REFRESH);
        if self.enabled && (due || self.done >= self.total) {
            let elapsed = self.started.elapsed().as_secs_f64();
            self.line.render(&self.text(item, elapsed));
            self.rendered = Some(Instant::now());
        }
    }

    fn text(&self, item: &str, elapsed: f64) -> String {
        let total = self.total.max(1);
        let done = self.done.min(total);
        let filled = BAR_LENGTH * done / total;
        let remaining = elapsed / done.max(1) as f64 * (total - done) as f64;
        format!(
            "{} [{}{}] {:3}% {done}/{total} | reste {} | {item}",
            self.label,
            "█".repeat(filled),
            "░".repeat(BAR_LENGTH - filled),
            100 * done / total,
            format_elapsed(remaining),
        )
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.line.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ligne_coupee_et_barre() {
        assert_eq!(fit("éà\nb🔄c", 4), "éà b");
        let mut progress = Progress::new("Tri", 4);
        progress.enabled = false;
        progress.advance("a.png");
        let text = progress.text("a.png", 2.0);
        assert!(text.starts_with("Tri [██████░"), "{text}");
        assert!(text.contains(" 25% 1/4 | reste 6.0s | a.png"), "{text}");
        // Un lot vide ou dépassé ne provoque pas d'erreur.
        assert!(Progress::new("Tri", 0).text("", 0.0).contains("0%"));
        (0..5).for_each(|_| progress.advance("b"));
        assert!(progress.text("b", 1.0).contains("100% 4/4"));
    }
}

//! Affichage de l'avancement sur une seule ligne du terminal.

use std::io::{self, IsTerminal, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::format::{format_elapsed, format_size};
use super::interrupt;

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

/// Avancement en octets, partagé entre plusieurs threads.
pub struct ByteProgress {
    label: &'static str,
    total: u64,
    done: AtomicU64,
    started: Instant,
    enabled: bool,
    line: Mutex<(StatusLine, Option<Instant>)>,
}

impl ByteProgress {
    pub fn new(label: &'static str, total: u64, enabled: bool) -> Self {
        ByteProgress {
            label,
            total,
            done: AtomicU64::new(0),
            started: Instant::now(),
            enabled: enabled && io::stdout().is_terminal(),
            line: Mutex::default(),
        }
    }

    fn advance(&self, bytes: u64) {
        let done = self.done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if !self.enabled {
            return;
        }
        // Un autre thread affiche déjà : inutile de l'attendre.
        let Ok(mut line) = self.line.try_lock() else {
            return;
        };
        if line.1.is_none_or(|last| last.elapsed() >= REFRESH) {
            line.1 = Some(Instant::now());
            line.0
                .render(&self.text(done, self.started.elapsed().as_secs_f64()));
        }
    }

    fn text(&self, done: u64, elapsed: f64) -> String {
        let total = self.total.max(1);
        let done = done.min(total);
        let ratio = done as f64 / total as f64;
        let filled = (BAR_LENGTH as f64 * ratio) as usize;
        format!(
            "{} [{}{}] {:3.0}% {} / {} | {}/s | reste {}",
            self.label,
            "█".repeat(filled),
            "░".repeat(BAR_LENGTH - filled),
            (100.0 * ratio).floor(),
            format_size(done),
            format_size(self.total),
            format_size((done as f64 / elapsed.max(0.001)) as u64),
            format_elapsed(elapsed * (1.0 - ratio) / ratio.max(1e-9)),
        )
    }

    /// Compte les octets lus et s'interrompt sur Ctrl+C.
    pub fn track<'a, R: Read>(&'a self, reader: R) -> impl Read + use<'a, R> {
        Tracked {
            reader,
            progress: self,
        }
    }
}

impl Drop for ByteProgress {
    fn drop(&mut self) {
        if let Ok(line) = self.line.get_mut() {
            line.0.close();
        }
    }
}

struct Tracked<'a, R> {
    reader: R,
    progress: &'a ByteProgress,
}

impl<R: Read> Read for Tracked<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if interrupt::requested() {
            return Err(io::Error::other("Opération interrompue."));
        }
        let count = self.reader.read(buffer)?;
        self.progress.advance(count as u64);
        Ok(count)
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
        let text = ByteProgress::new("ZIP", 4096, false).text(1024, 2.0);
        assert!(
            text.contains(" 25% 1.00 Ko / 4.00 Ko | 512.00 O/s | reste 6.0s"),
            "{text}"
        );
    }
}

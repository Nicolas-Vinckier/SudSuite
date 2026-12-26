//! Affichage de l'avancement sur une seule ligne du terminal.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::format::{format_duration, format_elapsed, format_size, format_size_short};
use super::interrupt;
use super::screen::{bar, interactive, live, usable_width, Line, MUTED, SUN, TEXT};
use super::stage::{self, Gauge};

const BAR_LENGTH: usize = 24;
const REFRESH: Duration = Duration::from_millis(100);

/// Ligne réécrite sur place, coupée à la largeur du terminal.
#[derive(Default)]
pub struct StatusLine {
    length: usize,
}

impl StatusLine {
    pub fn render(&mut self, line: &str) {
        if stage::windowed() {
            return stage::status(line);
        }
        let width = terminal_size::terminal_size().map_or(100, |(width, _)| usize::from(width.0));
        let visible = fit(line, width.max(20) - 1);
        let length = visible.chars().count();
        let padding = " ".repeat(self.length.saturating_sub(length));
        print!("\r{visible}{padding}");
        let _ = io::stdout().flush();
        self.length = length;
    }

    /// Avancement mis en forme, pour un terminal ou la fenêtre.
    fn draw(&mut self, label: &str, ratio: f64, count: &str, remaining: f64, item: &str) {
        if stage::windowed() {
            return stage::gauge(Gauge {
                label: label.into(),
                ratio,
                count: count.into(),
                left: if ratio > 0.0 && ratio < 1.0 {
                    format!("encore {}", format_duration(remaining))
                } else {
                    String::new()
                },
                item: item.into(),
            });
        }
        let line = status(label, ratio, count, remaining, item);
        print!("\r{}", line.cut(usable_width()).ansi());
        let _ = io::stdout().flush();
        self.length = 1;
    }

    /// Efface la ligne.
    pub fn clear(&mut self) {
        if stage::windowed() {
            return stage::status("");
        }
        if self.length > 0 {
            print!("\r{}\r", " ".repeat(self.length));
            let _ = io::stdout().flush();
            self.length = 0;
        }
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

/// Barre commune : libellé, avancement, puis détails.
fn status(label: &str, ratio: f64, count: &str, remaining: f64, item: &str) -> Line {
    if ratio <= 0.0 {
        // Rien n'est encore fini : le temps restant est inconnu.
        let mut line = Line::new().bold(format!("{label}  "), TEXT);
        line.append(bar(0.0, BAR_LENGTH, SUN));
        return line.add(format!("  {count}"), TEXT);
    }
    let mut line = Line::new().bold(format!("{label}  "), TEXT);
    line.append(bar(ratio, BAR_LENGTH, SUN));
    line.add(format!("  {count}"), TEXT).add(
        format!("   encore {}   {item}", format_duration(remaining)),
        MUTED,
    )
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
        let mut progress = Progress {
            label,
            total,
            done: 0,
            started: Instant::now(),
            rendered: None,
            enabled: live(),
            line: StatusLine::default(),
        };
        if interactive() && total > 0 {
            let count = format!("0 / {total}");
            progress.line.draw(label, 0.0, &count, 0.0, "");
        }
        progress
    }

    pub fn advance(&mut self, item: &str) {
        self.done += 1;
        self.show(0.0, item);
    }

    /// Part déjà faite du fichier en cours, de 0 à 1.
    pub fn partial(&mut self, part: f64, item: &str) {
        self.show(part.clamp(0.0, 1.0), item);
    }

    fn show(&mut self, part: f64, item: &str) {
        let due = self.rendered.is_none_or(|last| last.elapsed() >= REFRESH);
        if self.enabled && (due || self.done >= self.total) {
            let elapsed = self.started.elapsed().as_secs_f64();
            if interactive() {
                let ratio = self.ratio(part);
                let remaining = elapsed * (1.0 - ratio) / ratio;
                let count = if self.total == 1 {
                    format!("{:.0} %", 100.0 * ratio)
                } else {
                    format!("{} / {}", self.done, self.total)
                };
                self.line.draw(self.label, ratio, &count, remaining, item);
            } else {
                self.line.render(&self.text(item, elapsed, part));
            }
            self.rendered = Some(Instant::now());
        }
    }

    fn ratio(&self, part: f64) -> f64 {
        ((self.done as f64 + part) / self.total.max(1) as f64).min(1.0)
    }

    fn text(&self, item: &str, elapsed: f64, part: f64) -> String {
        let total = self.total.max(1);
        let done = self.done.min(total);
        let ratio = self.ratio(part);
        let filled = (BAR_LENGTH as f64 * ratio) as usize;
        let remaining = elapsed * (1.0 - ratio) / ratio.max(1e-9);
        format!(
            "{} [{}{}] {:3.0}% {done}/{total} | reste {} | {item}",
            self.label,
            "█".repeat(filled),
            "░".repeat(BAR_LENGTH - filled),
            (100.0 * ratio).floor(),
            format_elapsed(remaining),
        )
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if stage::windowed() {
            stage::clear_gauge(self.label);
        }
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
            enabled: enabled && live(),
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
        // La fin s'affiche toujours : un petit lot ne reste pas figé à 5 %.
        if done >= self.total || line.1.is_none_or(|last| last.elapsed() >= REFRESH) {
            line.1 = Some(Instant::now());
            let elapsed = self.started.elapsed().as_secs_f64();
            if interactive() {
                let ratio = (done as f64 / self.total.max(1) as f64).min(1.0);
                let remaining = elapsed * (1.0 - ratio) / ratio.max(1e-9);
                let count = format!(
                    "{} / {}",
                    format_size_short(done),
                    format_size_short(self.total)
                );
                let speed = format_size_short((done as f64 / elapsed.max(0.001)) as u64);
                line.0
                    .draw(self.label, ratio, &count, remaining, &format!("{speed}/s"));
            } else {
                line.0.render(&self.text(done, elapsed));
            }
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
        if stage::windowed() {
            stage::clear_gauge(self.label);
        }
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
        let text = progress.text("a.png", 2.0, 0.0);
        assert!(text.starts_with("Tri [██████░"), "{text}");
        assert!(text.contains(" 25% 1/4 | reste 6.0s | a.png"), "{text}");
        // Un lot vide ou dépassé ne provoque pas d'erreur.
        assert!(Progress::new("Tri", 0).text("", 0.0, 0.0).contains("0%"));
        // La moitié du deuxième fichier sur quatre.
        assert!(progress
            .text("a.png", 3.0, 0.5)
            .contains(" 37% 1/4 | reste 5.0s"));
        (0..5).for_each(|_| progress.advance("b"));
        assert!(progress.text("b", 1.0, 0.0).contains("100% 4/4"));
        let text = ByteProgress::new("ZIP", 4096, false).text(1024, 2.0);
        assert!(
            text.contains(" 25% 1.00 Ko / 4.00 Ko | 512.00 O/s | reste 6.0s"),
            "{text}"
        );
    }
}

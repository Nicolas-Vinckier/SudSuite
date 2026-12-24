//! Mode live : répète la synchronisation tant que les dossiers changent.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use super::engine::{interrupted, Job, Stats};
use super::scan::Files;
use super::Labels;
use crate::core::format::format_elapsed;
use crate::core::interrupt;

#[derive(Default)]
struct Renderer {
    line_length: usize,
}

impl Renderer {
    fn render(&mut self, line: &str) {
        let width = terminal_size::terminal_size().map_or(100, |(width, _)| usize::from(width.0));
        let visible = fit(line, width.max(20) - 1);
        let length = visible.chars().count();
        let padding = " ".repeat(self.line_length.saturating_sub(length));
        print!("\r{visible}{padding}");
        let _ = io::stdout().flush();
        self.line_length = length;
    }
}

fn fit(line: &str, width: usize) -> String {
    line.replace('\n', " ").chars().take(width).collect()
}

fn status_for(stats: &Stats) -> &'static str {
    if stats.errors > 0 {
        "Terminé avec erreur(s)"
    } else if stats.conflicts > 0 {
        "Terminé avec conflit(s)"
    } else if stats.changes() > 0 {
        "Changements synchronisés"
    } else {
        "Scan complet, aucun changement"
    }
}

pub struct Live {
    /// Inventaire du dernier passage qui n'avait plus rien à faire.
    settled: Option<(Files, Files)>,
    iteration: usize,
    total: Stats,
    last: Stats,
    status: &'static str,
    duration: f64,
}

impl Default for Live {
    fn default() -> Self {
        Live {
            settled: None,
            iteration: 1,
            total: Stats::default(),
            last: Stats::default(),
            status: "Initialisation",
            duration: 0.0,
        }
    }
}

impl Live {
    /// Synchronise si les dossiers ont changé ; renvoie `false` sinon.
    pub fn pass(&mut self, job: &Job) -> io::Result<bool> {
        let started = Instant::now();
        let current = job.scan()?;
        let changed = self.settled.as_ref() != Some(&current);
        if changed {
            self.last = job.run()?;
            self.total.add(&self.last);
            self.status = status_for(&self.last);
            // Après une copie, un passage complet de plus confirme que rien
            // n'a bougé entre-temps. On garde l'inventaire d'avant la synchro :
            // toute modification plus récente sera donc vue.
            let settled = self.last.errors == 0 && (job.dry_run || self.last.changes() == 0);
            self.settled = settled.then_some(current);
        } else {
            self.last = Stats::default();
            self.status = "Aucun changement metadata détecté";
        }
        self.duration = started.elapsed().as_secs_f64();
        self.iteration += 1;
        Ok(changed)
    }

    fn status_line(&self, interval: u64, remaining: u64, labels: &Labels) -> String {
        let (total, last) = (&self.total, &self.last);
        let (left, right) = (&labels.left, &labels.right);
        format!(
            "🔄 Pass {} | next {remaining}/{interval}s | total chg:{} err:{} conf:{} | \
             last chg:{} err:{} conf:{} | {left}>{right}:{} {right}>{left}:{} del:{}/{} | \
             scan:{} | {}",
            self.iteration - 1,
            total.changes(),
            total.errors,
            total.conflicts,
            last.changes(),
            last.errors,
            last.conflicts,
            total.copied_left_to_right,
            total.copied_right_to_left,
            total.deleted_left,
            total.deleted_right,
            format_elapsed(self.duration),
            self.status
        )
    }
}

fn run_loop(job: &Job, interval: u64, compact: bool, renderer: &mut Renderer) -> io::Result<()> {
    let mut live = Live::default();
    loop {
        if !compact {
            println!("\n--- 🔄 Passage n°{} ---", live.iteration);
        }
        let changed = live.pass(job)?;
        if compact {
            for remaining in (1..=interval).rev() {
                renderer.render(&live.status_line(interval, remaining, &job.labels));
                interrupt::sleep(Duration::from_secs(1));
                if interrupt::requested() {
                    break;
                }
            }
        } else {
            if !changed {
                println!("✅ Aucun changement metadata détecté, synchro ignorée.");
            }
            println!("⏳ Attente de {interval}s...");
            interrupt::sleep(Duration::from_secs(interval));
        }
        if interrupt::requested() {
            return Err(interrupted());
        }
    }
}

pub fn run_live(job: &Job, interval: u64, compact: bool) -> io::Result<()> {
    if !compact {
        println!("\n🔄 Mode live actif : vérification toutes les {interval}s.");
        println!("Appuyez sur Ctrl+C pour arrêter.\n");
    }
    let mut renderer = Renderer::default();
    let result = run_loop(job, interval, compact, &mut renderer);
    if renderer.line_length > 0 {
        println!();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statut_par_priorite_et_ligne_compacte() {
        let stats = |errors, conflicts, deleted_left| Stats {
            errors,
            conflicts,
            deleted_left,
            ..Stats::default()
        };
        assert_eq!(status_for(&stats(1, 1, 1)), "Terminé avec erreur(s)");
        assert_eq!(status_for(&stats(0, 1, 1)), "Terminé avec conflit(s)");
        assert_eq!(status_for(&stats(0, 0, 1)), "Changements synchronisés");
        assert_eq!(
            status_for(&stats(0, 0, 0)),
            "Scan complet, aucun changement"
        );
        let live = Live {
            total: Stats {
                copied_right_to_left: 1,
                errors: 1,
                ..Stats::default()
            },
            ..Live::default()
        };
        let labels = Labels {
            left: "Serveur".into(),
            right: "Local".into(),
        };
        let line = live.status_line(10, 5, &labels);
        assert!(line.contains("next 5/10s") && line.contains("total chg:1 err:1"));
        assert!(line.contains("Local>Serveur:1"));
        assert_eq!(fit("éà\nb🔄c", 4), "éà b");
    }
}

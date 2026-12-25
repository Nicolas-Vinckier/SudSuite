//! Troisième rendu des outils, après le terminal et le mode ligne : la fenêtre.
//!
//! L'outil tourne dans son thread. Ses messages, ses questions et son avancement
//! sont déposés ici ; la fenêtre les affiche et renvoie les réponses.

use std::any::Any;
use std::io;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use super::console::run_cli;
use super::interrupt;
use super::screen::Line;

/// Au-delà, les plus anciens messages d'une opération continue sont oubliés.
const MAX_ITEMS: usize = 5000;

/// Nature de la réponse attendue, pour proposer le bon sélecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    None,
    File,
    Folder,
    Folders,
    Any,
}

pub enum Item {
    Answer {
        /// Rang dans le formulaire en cours : la réponse peut être changée.
        step: Option<usize>,
        label: String,
        shown: String,
    },
    Line(Line),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub key: String,
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ask {
    pub label: String,
    pub hint: String,
    pub default: String,
    pub choices: Vec<Choice>,
    pub place: Place,
    /// Réponse précédente, quand l'utilisateur revient la changer.
    pub draft: String,
    pub error: Option<String>,
    /// Premier élément du formulaire en cours, dont les réponses peuvent changer.
    pub form: Option<usize>,
}

/// Avancement d'un lot.
pub struct Gauge {
    pub label: String,
    pub ratio: f64,
    pub count: String,
    pub left: String,
    pub item: String,
}

pub enum Reply {
    Answer(String),
    /// Reprendre le formulaire à cette réponse.
    BackTo(usize),
    Abort,
}

#[derive(Default)]
pub struct State {
    pub items: Vec<Item>,
    pub ask: Option<Ask>,
    /// Change à chaque question ou contrôle refusé.
    pub turn: usize,
    pub gauges: Vec<Gauge>,
    pub status: String,
    /// Code de fin de l'outil.
    pub finished: Option<u8>,
    reply: Option<Reply>,
    prefill: Option<String>,
}

type Wake = Box<dyn Fn() + Send>;

static WINDOWED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static REPLIED: Condvar = Condvar::new();
static WAKE: Mutex<Option<Wake>> = Mutex::new(None);
static STATE: Mutex<State> = Mutex::new(State {
    items: Vec::new(),
    ask: None,
    turn: 0,
    gauges: Vec::new(),
    status: String::new(),
    finished: None,
    reply: None,
    prefill: None,
});

/// Arrêt demandé dans un outil qui n'a rien à terminer proprement.
struct Stopped;

/// Affiche désormais les outils dans la fenêtre ; `wake` la fait redessiner.
pub fn open(wake: impl Fn() + Send + 'static) {
    *WAKE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
    WINDOWED.store(true, Ordering::SeqCst);
}

pub fn windowed() -> bool {
    WINDOWED.load(Ordering::Relaxed)
}

pub fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn change<T>(edit: impl FnOnce(&mut State) -> T) -> T {
    let result = edit(&mut state());
    if let Some(wake) = &*WAKE.lock().unwrap_or_else(PoisonError::into_inner) {
        wake();
    }
    result
}

/// Lance un outil. `prefill` répond à sa première question de chemin.
pub fn start(
    prefill: Option<String>,
    run: impl FnOnce() -> io::Result<u8> + Send + 'static,
) -> JoinHandle<()> {
    STOPPING.store(false, Ordering::SeqCst);
    interrupt::reset();
    super::question::forget();
    let turn = state().turn + 1;
    *state() = State {
        turn,
        prefill,
        ..State::default()
    };
    thread::spawn(move || {
        let code = catch_unwind(AssertUnwindSafe(|| run_cli(run))).unwrap_or_else(|cause| {
            if cause.is::<Stopped>() {
                return 130;
            }
            push(vec![explain(&*cause)]);
            1
        });
        STOPPING.store(false, Ordering::SeqCst);
        change(|state| {
            state.gauges.clear();
            state.status.clear();
            state.ask = None;
            state.finished = Some(code);
        });
    })
}

fn explain(cause: &(dyn Any + Send)) -> Line {
    use super::screen::{BAD, TEXT};
    let detail = cause
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| cause.downcast_ref::<&str>().copied())
        .unwrap_or("cause inconnue");
    Line::new()
        .bold("×  ", BAD)
        .add(format!("Erreur inattendue : {detail}"), TEXT)
}

/// Demande l'arrêt : après l'élément en cours si l'outil le prévoit.
pub fn stop() {
    STOPPING.store(true, Ordering::SeqCst);
    interrupt::request();
}

pub fn is_stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

/// Quitte l'outil sur-le-champ. Réservé aux points où rien n'est à moitié fait.
pub fn leave() -> ! {
    resume_unwind(Box::new(Stopped))
}

pub fn push(lines: Vec<Line>) {
    change(|state| {
        state.items.extend(lines.into_iter().map(Item::Line));
        if state.items.len() > MAX_ITEMS && state.ask.is_none() {
            state.items.drain(..MAX_ITEMS / 2);
        }
    });
}

pub fn answered(step: Option<usize>, label: &str, shown: &str) {
    change(|state| {
        state.items.push(Item::Answer {
            step,
            label: label.into(),
            shown: shown.into(),
        });
    });
}

pub fn count() -> usize {
    state().items.len()
}

pub fn truncate(count: usize) {
    change(|state| state.items.truncate(count));
}

pub fn gauge(gauge: Gauge) {
    change(|state| {
        match state
            .gauges
            .iter_mut()
            .find(|known| known.label == gauge.label)
        {
            Some(known) => *known = gauge,
            None => state.gauges.push(gauge),
        }
    });
}

pub fn clear_gauge(label: &str) {
    change(|state| state.gauges.retain(|gauge| gauge.label != label));
}

pub fn status(text: &str) {
    change(|state| state.status = text.trim().into());
}

/// Pose la question et attend une réponse acceptée par `check`.
pub fn ask(mut ask: Ask, check: impl Fn(&str) -> Result<(), String>) -> Reply {
    if ask.place != Place::None {
        if let Some(path) = state().prefill.take() {
            if check(&path).is_ok() {
                return Reply::Answer(path);
            }
        }
    }
    loop {
        change(|state| {
            state.ask = Some(ask.clone());
            state.reply = None;
            state.turn += 1;
        });
        let reply = {
            let mut state = state();
            loop {
                match state.reply.take() {
                    Some(reply) => break reply,
                    None => state = REPLIED.wait(state).unwrap_or_else(PoisonError::into_inner),
                }
            }
        };
        if let Reply::Answer(answer) = &reply {
            if let Err(message) = check(answer) {
                ask.draft = answer.clone();
                ask.error = Some(message);
                continue;
            }
        }
        change(|state| state.ask = None);
        return reply;
    }
}

/// Répond à la question affichée ; sans effet s'il n'y en a pas.
pub fn reply(reply: Reply) {
    let mut state = state();
    if state.ask.is_some() {
        state.reply = Some(reply);
        REPLIED.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(ready: impl Fn(&State) -> bool) {
        for _ in 0..500 {
            if ready(&state()) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("la fenêtre attend toujours");
    }

    /// L'arrêt vaut pour tout le processus : à part, il ne coupe pas les autres tests.
    #[test]
    fn questions_arret_et_panne() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "core::stage::tests::scenario"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}"
        );
    }

    #[test]
    #[ignore = "lancé par questions_arret_et_panne"]
    fn scenario() {
        let question = || Ask {
            label: "Dossier".into(),
            place: Place::Folder,
            ..Ask::default()
        };
        let check = |answer: &str| match answer {
            "bon" => Ok(()),
            _ => Err("Introuvable".into()),
        };
        // Un chemin déposé à l'avance ne sert que s'il convient.
        let tool = start(Some("mauvais".into()), move || {
            let accepted = |reply| matches!(reply, Reply::Answer(answer) if answer == "bon");
            assert!(accepted(ask(question(), check)));
            assert!(matches!(ask(question(), check), Reply::BackTo(2)));
            Ok(7)
        });
        wait(|state| state.ask.is_some());
        assert!(state().ask.as_ref().unwrap().error.is_none());
        reply(Reply::Answer("non".into()));
        wait(|state| state.ask.as_ref().is_some_and(|ask| ask.error.is_some()));
        assert_eq!(state().ask.as_ref().unwrap().draft, "non");
        let turn = state().turn;
        reply(Reply::Answer("bon".into()));
        wait(|state| state.turn > turn && state.ask.is_some());
        reply(Reply::BackTo(2));
        tool.join().unwrap();
        assert_eq!(state().finished, Some(7));

        let tool = start(Some("bon".into()), move || {
            assert!(matches!(ask(question(), check), Reply::Answer(_)));
            gauge(Gauge {
                label: "Copie".into(),
                ratio: 0.5,
                count: String::new(),
                left: String::new(),
                item: String::new(),
            });
            loop {
                interrupt::checkpoint();
                thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        wait(|state| !state.gauges.is_empty());
        stop();
        tool.join().unwrap();
        assert_eq!(state().finished, Some(130));
        assert!(state().gauges.is_empty() && !is_stopping());
    }
}

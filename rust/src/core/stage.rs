//! Troisième rendu des outils, après le terminal et le mode ligne : la fenêtre.
//!
//! L'outil tourne dans son thread. Ses messages, ses questions et son avancement
//! sont déposés ici ; la fenêtre les affiche et renvoie les réponses.

use std::any::Any;
use std::io;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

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
    Answer { label: String, shown: String },
    Line(Line),
}

impl Item {
    /// Texte d'un message, s'il n'est pas vide.
    pub fn text(&self) -> Option<String> {
        match self {
            Item::Line(line) if !line.is_blank() => Some(line.text()),
            _ => None,
        }
    }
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
    /// Réponse refusée, à corriger.
    pub draft: String,
    pub error: Option<String>,
}

/// Avancement d'un lot.
pub struct Gauge {
    pub label: String,
    pub ratio: f64,
    pub count: String,
    pub left: String,
    pub item: String,
}

/// Ce qui est arrivé à un fichier ; gauche et droite pour deux dossiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Right,
    Left,
    RemovedLeft,
    RemovedRight,
    /// Modifié des deux côtés : les deux versions sont gardées.
    Kept,
    Done,
    /// Rien à faire pour ce fichier.
    Skipped,
    Failed,
}

pub struct Deed {
    pub way: Way,
    pub path: String,
    pub note: String,
}

/// Place prise par un dossier ou un fichier.
pub struct Share {
    /// Niveau dans l'arborescence.
    pub depth: usize,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// Fichiers contenus, pour un dossier.
    pub files: Option<u64>,
}

/// Avancement et bilan détaillés d'un lot de fichiers.
#[derive(Default)]
pub struct Work {
    /// Fichiers et octets à traiter pendant ce passage.
    pub total: usize,
    pub bytes: u64,
    pub done: usize,
    pub copied: u64,
    pub started: Option<Instant>,
    pub current: String,
    /// Fichiers déjà identiques.
    pub same: usize,
    pub deeds: Vec<Deed>,
    counts: [usize; 8],
    /// Prochain passage, en continu.
    pub next: Option<Instant>,
    /// Erreur qui a tout arrêté.
    pub failure: Option<String>,
    /// Conclusion propre à l'outil : un titre et son explication.
    pub verdict: Option<(String, String)>,
    /// Dossiers, puis plus gros fichiers.
    pub shares: [Vec<Share>; 2],
}

impl Work {
    pub fn count(&self, way: Way) -> usize {
        self.counts[way as usize]
    }

    /// Fichiers copiés, créés ou supprimés.
    pub fn changes(&self) -> usize {
        let others = [Way::Kept, Way::Skipped, Way::Failed].map(|way| self.count(way));
        self.counts.iter().sum::<usize>() - others.iter().sum::<usize>()
    }

    fn plan(&mut self, total: usize, bytes: u64, same: usize) {
        // Un fichier en échec est retenté à chaque passage : il compte une fois.
        self.deeds.retain(|deed| deed.way != Way::Failed);
        self.counts[Way::Failed as usize] = 0;
        (self.total, self.bytes, self.same) = (total, bytes, same);
        (self.done, self.copied) = (0, 0);
        self.started = Some(Instant::now());
        self.next = None;
    }

    fn add(&mut self, deed: Deed, bytes: u64) {
        // Une action annoncée qui échoue ensuite n'a pas eu lieu.
        let announced = |last: &mut Deed| last.path == deed.path && last.way != Way::Failed;
        if deed.way == Way::Failed {
            if let Some(last) = self.deeds.pop_if(announced) {
                self.counts[last.way as usize] -= 1;
            }
        }
        self.done += 1;
        self.copied += bytes;
        self.counts[deed.way as usize] += 1;
        if self.deeds.len() >= MAX_ITEMS && deed.way != Way::Failed {
            self.deeds.drain(..MAX_ITEMS / 2);
        }
        self.deeds.push(deed);
    }
}

pub enum Reply {
    Answer(String),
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
    pub work: Option<Work>,
    /// Code de fin de l'outil.
    pub finished: Option<u8>,
    reply: Option<Reply>,
    /// Réponses déjà données dans la page de l'outil, par question.
    known: Vec<(String, String)>,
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
    work: None,
    finished: None,
    reply: None,
    known: Vec::new(),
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

/// Réponses prévues à l'avance : le nom de chaque question et sa réponse.
pub type Answers = Vec<(String, String)>;

/// Lance un outil. `known` répond à ses questions ; les autres seront posées.
pub fn start(
    known: Answers,
    run: impl FnOnce() -> io::Result<u8> + Send + 'static,
) -> JoinHandle<()> {
    STOPPING.store(false, Ordering::SeqCst);
    interrupt::reset();
    super::question::forget();
    let turn = state().turn + 1;
    *state() = State {
        turn,
        known,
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

pub fn answered(label: &str, shown: &str) {
    change(|state| {
        state.items.push(Item::Answer {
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

/// Repart d'un bilan vide.
pub fn renew() {
    work(|work| *work = Work::default());
}

fn work(edit: impl FnOnce(&mut Work)) {
    if windowed() {
        change(|state| edit(state.work.get_or_insert_default()));
    }
}

/// Annonce un passage : ce qui est à traiter, et ce qui est déjà identique.
pub fn plan(total: usize, bytes: u64, same: usize) {
    work(|work| work.plan(total, bytes, same));
}

/// Fichier en cours.
pub fn doing(path: &str) {
    work(|work| work.current = path.into());
}

pub fn deed(way: Way, path: &str, note: &str, bytes: u64) {
    work(|work| {
        let (path, note) = (path.into(), note.into());
        work.add(Deed { way, path, note }, bytes);
    });
}

/// Passage terminé ; le suivant commence après `delay`.
pub fn rest(delay: Duration) {
    work(|work| work.next = Some(Instant::now() + delay));
}

pub fn verdict(title: &str, detail: &str) {
    work(|work| work.verdict = Some((title.into(), detail.into())));
}

pub fn shares(shares: [Vec<Share>; 2]) {
    work(|work| work.shares = shares);
}

pub fn failure(error: &io::Error) {
    work(|work| work.failure = Some(error.to_string()));
}

/// Première réponse prévue à cette question ; elle ne sert qu'une fois.
fn known(label: &str) -> Option<String> {
    let mut state = state();
    let index = state.known.iter().position(|(name, _)| name == label)?;
    Some(state.known.remove(index).1)
}

/// Pose la question et attend une réponse acceptée par `check`.
pub fn ask(mut ask: Ask, check: impl Fn(&str) -> Result<(), String>) -> Reply {
    if let Some(answer) = known(&ask.label) {
        let offered = ask.choices.is_empty() || ask.choices.iter().any(|one| one.key == answer);
        if offered && check(&answer).is_ok() {
            return Reply::Answer(answer);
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

    #[test]
    fn bilan_des_fichiers() {
        let mut work = Work::default();
        let mut add = |way, path: &str| {
            let (path, note) = (path.into(), String::new());
            work.add(Deed { way, path, note }, 10);
        };
        add(Way::Right, "a");
        add(Way::Left, "b");
        // « b » avait été annoncé, puis sa copie a échoué.
        add(Way::Failed, "b");
        add(Way::Failed, "c");
        assert_eq!((work.count(Way::Left), work.count(Way::Failed)), (0, 2));
        assert_eq!((work.changes(), work.deeds.len()), (1, 3));
        work.plan(4, 100, 7);
        assert_eq!((work.count(Way::Failed), work.deeds.len()), (0, 1));
        assert_eq!((work.done, work.copied, work.same), (0, 0, 7));
    }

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
        let given = |answer: &str| vec![("Dossier".to_string(), answer.to_string())];
        // Une réponse prévue ne sert que si elle convient.
        let tool = start(given("mauvais"), move || {
            let accepted = |reply| matches!(reply, Reply::Answer(answer) if answer == "bon");
            assert!(accepted(ask(question(), check)));
            assert!(matches!(ask(question(), check), Reply::Abort));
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
        reply(Reply::Abort);
        tool.join().unwrap();
        assert_eq!(state().finished, Some(7));

        let tool = start(given("bon"), move || {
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

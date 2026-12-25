//! Arrêt propre sur Ctrl+C pendant une opération qui modifie des fichiers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};

use super::stage;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Tant que cette garde existe, le premier Ctrl+C demande un arrêt après le
/// fichier en cours ; le second arrête immédiatement le programme.
pub struct Guard;

pub fn guard() -> Guard {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        // Sans gestionnaire, Ctrl+C garde simplement son effet habituel.
        let _ = ctrlc::set_handler(|| {
            if !ACTIVE.load(Ordering::SeqCst) || REQUESTED.swap(true, Ordering::SeqCst) {
                std::process::exit(130);
            }
        });
    });
    REQUESTED.store(false, Ordering::SeqCst);
    ACTIVE.store(true, Ordering::SeqCst);
    Guard
}

impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Demande l'arrêt depuis une interface, comme le fait Ctrl+C.
pub fn request() {
    REQUESTED.store(true, Ordering::SeqCst);
}

pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// Oublie une demande d'arrêt précédente.
pub fn reset() {
    REQUESTED.store(false, Ordering::SeqCst);
}

/// Dans la fenêtre, arrête ici un outil sans garde, comme Ctrl+C dans un terminal.
pub fn checkpoint() {
    if stage::is_stopping() && !ACTIVE.load(Ordering::SeqCst) {
        stage::leave();
    }
}

/// Attend `duration`, ou moins si un arrêt est demandé.
pub fn sleep(duration: Duration) {
    let end = Instant::now() + duration;
    while !requested() {
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

//! Symboles affichés, avec un mode texte pour les terminaux sans émojis.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

static USE_EMOJIS: AtomicBool = AtomicBool::new(true);

pub struct Symbol(&'static str, &'static str);

impl fmt::Display for Symbol {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let emojis = USE_EMOJIS.load(Ordering::Relaxed);
        formatter.write_str(if emojis { self.0 } else { self.1 })
    }
}

pub fn use_emojis(enabled: bool) {
    USE_EMOJIS.store(enabled, Ordering::Relaxed);
}

pub const BOX: Symbol = Symbol("📦", "[BOX]");
pub const BYE: Symbol = Symbol("👋", "[BYE]");
pub const CHART: Symbol = Symbol("📊", "[STATS]");
pub const COMPASS: Symbol = Symbol("🧭", "[MENU]");
pub const DOOR: Symbol = Symbol("🚪", "[EXIT]");
pub const ERROR: Symbol = Symbol("❌", "[ERROR]");
pub const FOLDER: Symbol = Symbol("📂", "[DIR]");
pub const GEAR: Symbol = Symbol("⚙️", "[CFG]");
pub const HOURGLASS: Symbol = Symbol("⏳", "[WAIT]");
pub const INBOX: Symbol = Symbol("📥", "[IN]");
pub const LIGHTNING: Symbol = Symbol("⚡", "[SPEED]");
pub const MINUS: Symbol = Symbol("➖", "[-]");
pub const OUTBOX: Symbol = Symbol("📤", "[OUT]");
pub const PENCIL: Symbol = Symbol("✏️", "[EDIT]");
pub const PLUS: Symbol = Symbol("➕", "[+]");
pub const POINTER: Symbol = Symbol("👉", ">");
pub const RETURN: Symbol = Symbol("↩️", "[RETURN]");
pub const ROCKET: Symbol = Symbol("🚀", "[START]");
pub const SEARCH: Symbol = Symbol("🔍", "[SCAN]");
pub const SHUFFLE: Symbol = Symbol("🔀", "[SWITCH]");
pub const STOPWATCH: Symbol = Symbol("⏱️", "[TIME]");
pub const SUCCESS: Symbol = Symbol("✅", "[OK]");
pub const SYNC: Symbol = Symbol("🔄", "[SYNC]");
pub const TARGET: Symbol = Symbol("🎯", "[TARGET]");
pub const WARN: Symbol = Symbol("⚠️", "[WARN]");

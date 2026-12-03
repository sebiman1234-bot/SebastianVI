//! Our own pause menu in place of the game's (`DARNER_ESC_MENU=1`).
//!
//! Esc in the world still pauses the game its own way: the emulated
//! GameInput hands the game one Menu press (`darner_hle::modules::gameinput`)
//! and opens this menu at the same time ([`open`]). The game's pause screen
//! is then fully covered (`ui/esc_menu.rs`) and gets no input while the menu
//! has it (the overlay's capture). What the menu asks of the game goes back
//! to GameInput as [`Ask`]s ([`take_asks`]): Resume is the game's own Menu
//! press (only while its pause menu is up), Map and Photo Studio are the
//! pause screen's own A (Map is focused when it opens) and X (its Photo
//! Studio shortcut). After Map or Photo Studio, Esc back at the game's pause
//! screen brings this menu back ([`handed_off`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

/// What the menu asks the game for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Leave the pause (the game's Menu, if its pause menu is up).
    Resume,
    /// Open the map (the pause screen's A: its focus is on Map).
    Map,
    /// Open Photo Studio (the pause screen's X).
    PhotoStudio,
}

static OPEN: AtomicBool = AtomicBool::new(false);
/// 0: none, 1: a game screen of the pause menu we opened (Esc there brings
/// us back), 2: the game's own pause menu, left to the player.
static HANDOFF: AtomicU8 = AtomicU8::new(0);
static ASKS: Mutex<Vec<Ask>> = Mutex::new(Vec::new());
/// How many times the menu opened (each opening starts at its root).
static OPENINGS: AtomicU32 = AtomicU32::new(0);
static OPENED_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Whether Esc opens this menu (`DARNER_ESC_MENU=1`; off by default until
/// checked in game).
pub fn enabled() -> bool {
    super::enabled()
}

/// Opens the menu on its root page (the game is pausing underneath).
pub fn open() {
    if !enabled() {
        return;
    }
    HANDOFF.store(0, Relaxed);
    OPENINGS.fetch_add(1, Relaxed);
    *OPENED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    OPEN.store(true, Relaxed);
    super::set_menu(true);
    tracing::info!("ESC menu: open");
}

/// Whether the menu is up.
pub(crate) fn is_open() -> bool {
    OPEN.load(Relaxed) && super::menu_only()
}

/// Whether the menu opened a moment ago: the key that opened it (Esc) is
/// still reaching the menu as a press then, and must not close it again.
/// shortcut: a fixed 300 ms, enough for one press at 30 fps; a held-key
/// record would be exact.
pub(crate) fn just_opened() -> bool {
    OPENED_AT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300))
}

/// Whether the menu is up (for the input side: a resume asked for before
/// it opened again is dropped).
pub fn is_open_now() -> bool {
    OPEN.load(Relaxed)
}

pub(crate) fn openings() -> u32 {
    OPENINGS.load(Relaxed)
}

/// Whether a game screen opened from the menu (Map, Photo Studio) is up:
/// Esc there goes back to the game's pause screen, and to this menu.
pub fn handed_off() -> bool {
    HANDOFF.load(Relaxed) == 1
}

/// The world is back: Esc there is the game's pause again, not a way back.
pub fn clear_handoff() {
    HANDOFF.store(0, Relaxed);
}

/// What the menu asked of the game since the last call.
pub fn take_asks() -> Vec<Ask> {
    std::mem::take(&mut *ASKS.lock().unwrap_or_else(|e| e.into_inner()))
}

fn ask(a: Ask) {
    tracing::info!(?a, "ESC menu: asks the game");
    ASKS.lock().unwrap_or_else(|e| e.into_inner()).push(a);
}

/// Closes the menu: `Some(Resume)` back to the world; `Some(Map)` or
/// `Some(PhotoStudio)` to that screen of the game (Esc there comes back);
/// `None` to the game's own pause menu.
pub(crate) fn close(then: Option<Ask>) {
    HANDOFF.store(
        match then {
            Some(Ask::Map | Ask::PhotoStudio) => 1,
            Some(Ask::Resume) => 0,
            None => 2,
        },
        Relaxed,
    );
    OPEN.store(false, Relaxed);
    super::set_menu(false);
    if let Some(a) = then {
        ask(a);
    }
}

/// The game turned out not to be paused under the menu (its pause screen
/// never came, or the Esc that brought the menu back also left the pause):
/// the menu goes away and nothing is asked of the game.
pub fn dismiss() {
    if OPEN.swap(false, Relaxed) {
        HANDOFF.store(0, Relaxed);
        super::set_menu(false);
        tracing::info!("ESC menu: closed, the game is not paused under it");
    }
}

/// The overlay's menu closed some other way (F1, the console's end): back
/// to the world, as the game's Back does on its pause screen.
pub(crate) fn menu_closed() {
    if OPEN.swap(false, Relaxed) {
        HANDOFF.store(0, Relaxed);
        ask(Ask::Resume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_says_where_esc_goes_next() {
        // Not enabled in tests (no DARNER_ESC_MENU): open does nothing.
        open();
        assert!(!is_open());
        close(Some(Ask::Map));
        assert!(handed_off());
        close(None);
        assert!(!handed_off());
        close(Some(Ask::Resume));
        assert!(!handed_off());
        assert_eq!(take_asks(), vec![Ask::Map, Ask::Resume]);
        menu_closed();
        assert!(take_asks().is_empty(), "nothing was open");
    }
}

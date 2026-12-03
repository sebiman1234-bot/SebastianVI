//! Our pause menu's side of the input (`DARNER_ESC_MENU=1`, `darner_gpu::overlay::esc`; from
//! ReVIctory's `gameinput.rs`). Menu newly pressed in the world (Esc) is handed to the
//! title as a tap it is sure to read (its pause screen comes) and opens our menu over it; B
//! (Esc) on a screen our menu opened (Photo Studio) goes back to the pause screen and our
//! menu. What the menu asks becomes taps: Resume the title's Menu (only while its pause
//! screen is up), Map A, Photo Studio X. While the menu has the input the keys' pad is at
//! rest but for these taps.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use darner_gpu::overlay::esc::{self, Ask};

use super::{A, B, MENU, PadState, X};

/// How long a tap is held, and the gap after it.
// shortcut: fixed times (five frames at 30 fps), not counted in readings the title fetched as ReVIctory's taps are; count them if a tap is ever lost on a slow frame.
const TAP: Duration = Duration::from_millis(170);
const GAP: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct Esc {
    /// The keys' pad buttons at the last poll.
    before: u32,
    was_captured: bool,
    /// Buttons held when the menu let the input go (Enter on Resume, Esc closing it): read
    /// as up until let go, or the title would take them too.
    held: u32,
    pulses: VecDeque<u32>,
    /// The tap going out (0: the gap after one), and since when.
    current: Option<(u32, Instant)>,
    /// Since when our menu is up with no pause screen of the title's under it.
    unpaused: Option<Instant>,
    /// A Resume waits for the title's pause screen until then.
    resume_by: Option<Instant>,
}

impl Esc {
    /// The keys' pad as the title gets it at `now`. `captured`: our menu has the input;
    /// `menu`: a menu or pause screen of the title's is up; `esc_key`: Esc (or P) is down.
    pub(super) fn step(&mut self, mut pad: PadState, captured: bool, menu: bool, esc_key: bool, now: Instant) -> PadState {
        if captured {
            pad = PadState::default();
        }
        if std::mem::replace(&mut self.was_captured, captured) && !captured {
            self.held = pad.buttons;
        }
        self.held &= pad.buttons;
        pad.buttons &= !self.held;
        let newly = pad.buttons & !std::mem::replace(&mut self.before, pad.buttons);
        if !menu && esc::handed_off() {
            esc::clear_handoff();
        }
        if esc::enabled() && !captured {
            // Only Esc or P (the game's Menu keys): Space is Menu too on the title's
            // "press start" screen, where no pause menu belongs.
            let bit = if !menu && newly & MENU != 0 && esc_key {
                MENU
            } else if menu && newly & B != 0 && esc::handed_off() {
                B
            } else {
                0
            };
            if bit != 0 {
                pad.buttons &= !bit;
                self.pulses.push_back(bit);
                esc::open();
            }
        }
        // The menu stands for the game's pause screen: with none under it for this long
        // (the game went on) it would only hide a running game.
        if menu || !esc::is_open_now() {
            self.unpaused = None;
        } else if now.duration_since(*self.unpaused.get_or_insert(now)) > Duration::from_millis(4000) {
            self.unpaused = None;
            esc::dismiss();
        }
        // Resume waits for the game's pause screen (it can come a second or two after the
        // Menu press, in a cutscene too), then is the game's Menu; with no pause screen by
        // then nothing is pressed (the game never paused).
        for ask in esc::take_asks() {
            match ask {
                Ask::Resume => self.resume_by = Some(now + Duration::from_millis(3000)),
                Ask::Map => self.pulses.push_back(A),
                Ask::PhotoStudio => self.pulses.push_back(X),
            }
        }
        if let Some(by) = self.resume_by {
            if esc::is_open_now() {
                self.resume_by = None;
            } else if menu {
                self.pulses.push_back(MENU);
                self.resume_by = None;
            } else if now > by {
                tracing::info!("ESC menu: resume with no pause screen up: nothing pressed");
                self.resume_by = None;
            }
        }
        self.pulses.truncate(8);
        pad.buttons |= self.tap(now);
        pad
    }

    /// The button tapped at `now`: each waiting one for [`TAP`], [`GAP`] apart.
    fn tap(&mut self, now: Instant) -> u32 {
        if let Some((bit, since)) = self.current {
            if now.duration_since(since) < if bit != 0 { TAP } else { GAP } {
                return bit;
            }
            self.current = (bit != 0).then_some((0, now));
            if bit != 0 {
                return 0;
            }
        }
        let Some(bit) = self.pulses.pop_front() else { return 0 };
        self.current = Some((bit, now));
        bit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(buttons: u32) -> PadState {
        PadState { buttons, ..PadState::default() }
    }

    // (`DARNER_ESC_MENU` is not set under the tests: nothing opens, the taps and the
    // held keys are what is checked.)
    #[test]
    fn taps_go_out_one_at_a_time_and_held_keys_wait_for_their_release() {
        let mut e = Esc::default();
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        // Not ours to touch: Menu in the world goes through while the menu is off.
        assert_eq!(e.step(pad(MENU), false, false, true, t).buttons, MENU);
        assert_eq!(e.step(pad(0), false, false, false, t).buttons, 0);
        // Two taps: each held, then a gap, also while our menu has the input.
        e.pulses.extend([MENU, X]);
        assert_eq!(e.step(pad(A), true, true, false, ms(0)).buttons, MENU, "the keys are at rest under our menu");
        assert_eq!(e.step(pad(0), true, true, false, ms(100)).buttons, MENU);
        assert_eq!(e.step(pad(0), true, true, false, ms(180)).buttons, 0);
        assert_eq!(e.step(pad(0), true, true, false, ms(250)).buttons, 0);
        assert_eq!(e.step(pad(0), true, true, false, ms(310)).buttons, X);
        assert_eq!(e.step(pad(0), true, true, false, ms(500)).buttons, 0);
        // The menu lets go with Enter (A) still down: up for the title until released.
        assert_eq!(e.step(pad(A), false, true, false, ms(600)).buttons, 0);
        assert_eq!(e.step(pad(A | B), false, true, false, ms(610)).buttons, B);
        assert_eq!(e.step(pad(0), false, true, false, ms(620)).buttons, 0);
        assert_eq!(e.step(pad(A), false, true, false, ms(630)).buttons, A);
    }
}

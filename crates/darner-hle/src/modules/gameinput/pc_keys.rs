//! ReVIctory's PC keys (`DARNER_PC_KEYS=1`, set by the launcher's "PC controls"): the title's PC
//! layout on the keyboard's stand-in pad, the one the PC icon mods picture. Taken from
//! ReVIctory's `gameinput.rs`; the mouse stays this engine's own (`MouseLook`).

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

/// Whether the launcher asked for this layout.
pub(super) fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("DARNER_PC_KEYS").is_some_and(|v| v == "1"));
    *ON
}

/// Common keyboard bindings. Gameplay-specific buttons follow the title's
/// EXPERIMENTAL_LAYOUT, which puts jump on A, sprint on L3 and duck on B.
const KEY_BUTTONS: [(u8, u32); 12] = [
    (0x09, LEFT_SHOULDER),  // Tab: tap holster, hold the weapon wheel
    (0x14, LEFT_STICK | RIGHT_STICK), // Caps Lock: special ability (unverified)
    (0x08, B), // Backspace
    (0x24, X), // Home
    (0x23, Y), // End
    (0x26, UP), // arrows; Up: phone
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (0x21, LEFT_SHOULDER),  // Page Up
    (0x22, RIGHT_SHOULDER), // Page Down
    (b'P', MENU),
];

/// Letters go by position (scan code), not by letter: the same fingers on
/// every layout. Keyboard readings keep what the host reports.
const SCAN_W: u32 = 0x11;
const SCAN_A: u32 = 0x1E;
const SCAN_S: u32 = 0x1F;
const SCAN_D: u32 = 0x20;
const SCAN_E: u32 = 0x12;
const SCAN_R: u32 = 0x13;
const SCAN_F: u32 = 0x21;
const SCAN_H: u32 = 0x23;
const SCAN_X: u32 = 0x2d;
const SCAN_BUTTONS: [(u32, u32); 5] = [
    (SCAN_F, Y),            // F: enter, leave a vehicle (also toggles drive mode)
    (0x2E, RIGHT_STICK),    // C: hold to look behind
    (0x2C, DOWN),           // Z: HUD, radar
    (0x22, RIGHT),          // G: detonate
    (0x32, VIEW),           // M: map (the pad's View; V is first person: aim + both sticks)
];

/// The half period of the A+D sweep, up to down along the ring.
const SWEEP_MS: u64 = 500;
/// When A+D began to be held (ms of [`clock_ms`]), 0 while they are not.
static BOTH_SINCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// V on foot: the game's own first-person view, as right click + Caps Lock gives it (aim, LT,
/// with both sticks clicked): LT held [`V_AIM_MS`] from the press, the sticks clicked in
/// the middle of it. `DARNER_V_MODE=view` holds the pad's View instead (`DARNER_V_HOLD_MS`).
const V_AIM_MS: u64 = 400;
const V_CLICK_MS: (u64, u64) = (150, 300);

fn v_view_mode() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("DARNER_V_MODE").is_ok_and(|v| v == "view"));
    *ON
}

fn v_hold_ms() -> u64 {
    static MS: std::sync::LazyLock<u64> =
        std::sync::LazyLock::new(|| std::env::var("DARNER_V_HOLD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1000));
    *MS
}

/// V's state: whether it is down, and when it was last pressed (ms of [`clock_ms`]).
type VState = (std::sync::atomic::AtomicBool, std::sync::atomic::AtomicU64);
static V: VState = (std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicU64::new(0));

/// The ms since V was pressed at `now`, while under `window`: a press of V (`down`) starts it,
/// however short; holding V does not stretch it.
fn v_since(v: &VState, down: bool, now: u64, window: u64) -> Option<u64> {
    use std::sync::atomic::Ordering::Relaxed;
    if down && !v.0.swap(true, Relaxed) {
        v.1.store(now, Relaxed);
    } else if !down {
        v.0.store(false, Relaxed);
    }
    let since = v.1.load(Relaxed);
    (since != 0).then(|| now.saturating_sub(since)).filter(|t| *t < window)
}

fn clock_ms() -> u64 {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

/// Both sticks for A+D held together `held_ms`: the two-ring minigames (hotwiring a car:
/// W and the mouse in half rings) swept mirrored along the inner half rings, up to down and
/// back. `DARNER_AD_MODE=hold` pushes them toward each other instead, `up` both up.
fn both_sticks(held_ms: u64) -> (f32, f32, f32, f32) {
    static MODE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| std::env::var("DARNER_AD_MODE").unwrap_or_default());
    match MODE.as_str() {
        "hold" => (1.0, 0.0, -1.0, 0.0),
        "up" => (0.0, 1.0, 0.0, 1.0),
        _ => {
            let p = (held_ms % (2 * SWEEP_MS)) as f32 / SWEEP_MS as f32;
            let (s, c) = ((if p > 1.0 { 2.0 - p } else { p }) * std::f32::consts::PI).sin_cos();
            (s, c, -s, c)
        }
    }
}

/// The title's PC layout (`KEY_BUTTONS`, `SCAN_BUTTONS`).
/// In Vehicle/Boat mode (`drive && !menu`), `W` pulls `right_trigger` (gas),
/// `S` pulls `left_trigger` (brake/reverse), `A`/`D` steer `left_x`,
/// `Space` is handbrake (`A`), and `Left Shift`/`Left Alt` pitch `left_y`.
pub(super) fn pc_keys_with(keys: &[KeyState], menu: bool, drive: bool) -> PadState {
    let vk = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
    let at = |scan: u32| keys.iter().any(|k| k.scan_code == scan);
    let level = |on: bool| f32::from(u8::from(on));
    // Opposite keys cancel; a diagonal is as long as a single direction.
    let stick = |right: bool, left: bool, up: bool, down: bool| {
        let (x, y) = (level(right) - level(left), level(up) - level(down));
        let scale = if x != 0.0 && y != 0.0 {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        (x * scale, y * scale)
    };
    let drive_world = drive && !menu;
    let (left_x, left_y) = if drive_world {
        // Full steering lock while pitching (no diagonal scaling).
        (level(at(SCAN_D)) - level(at(SCAN_A)), level(vk(0xA0)) - level(vk(0xA4)))
    } else {
        stick(at(SCAN_D), at(SCAN_A), at(SCAN_W), at(SCAN_S))
    };
    let (right_x, right_y) = stick(vk(b'L'), vk(b'J'), vk(b'I'), vk(b'K'));
    // A and D held together (they cancel otherwise), on foot or in the driver's seat (where
    // hotwiring happens): both sticks swept for the two-ring minigames ([`both_sticks`]).
    let both = !menu && at(SCAN_A) && at(SCAN_D) && !at(SCAN_W) && !at(SCAN_S);
    let since = if both {
        match BOTH_SINCE.load(std::sync::atomic::Ordering::Relaxed) {
            0 => {
                let now = clock_ms();
                BOTH_SINCE.store(now, std::sync::atomic::Ordering::Relaxed);
                now
            }
            t => t,
        }
    } else {
        BOTH_SINCE.store(0, std::sync::atomic::Ordering::Relaxed);
        0
    };
    let (left_x, left_y, right_x, right_y) =
        if both { both_sticks(clock_ms().saturating_sub(since)) } else { (left_x, left_y, right_x, right_y) };
    let mut buttons = KEY_BUTTONS
        .iter()
        .filter(|(key, _)| vk(*key))
        .fold(0, |all, (_, bit)| all | bit)
        | SCAN_BUTTONS
            .iter()
            .filter(|(scan, _)| at(*scan))
            .fold(0, |all, (_, bit)| all | bit)
        | if vk(0x1B) { if menu { B } else { MENU } } else { 0 };
    // V: first person (on foot), or the pad's View held ([`V_AIM_MS`]).
    let window = if v_view_mode() { v_hold_ms() } else { V_AIM_MS };
    let v_aim = match v_since(&V, at(0x2F) && !menu && !drive_world, clock_ms(), window) {
        Some(_) if v_view_mode() => {
            buttons |= VIEW;
            false
        }
        Some(t) => {
            if (V_CLICK_MS.0..V_CLICK_MS.1).contains(&t) {
                buttons |= LEFT_STICK | RIGHT_STICK;
            }
            true
        }
        None => false,
    };
    if vk(0x20) || ((vk(0x0D) || at(SCAN_E)) && menu) {
        // A: accept in menus, jump on foot, handbrake in a vehicle.
        buttons |= A;
    }
    if !menu {
        if drive_world {
            if at(SCAN_E) {
                buttons |= LEFT_STICK; // E: horn.
            }
            if at(SCAN_H) || at(SCAN_X) {
                buttons |= B; // The title shares headlights (tap) and duck (hold).
            }
        } else {
            for (down, button) in [
                (vk(0xA0) || vk(0xA1), LEFT_STICK), // Shift: sprint
                (vk(0xA2) || vk(0xA3), B),         // Ctrl: duck
                (at(0x10), RIGHT_SHOULDER),        // Q: cover
                (at(SCAN_E), Y),                   // E: interact
                (at(SCAN_X), X),                   // X: melee
                (at(SCAN_R), B),                   // R: reload (the pad's B; unarmed it ducks, as Ctrl)
            ] {
                if down {
                    buttons |= button;
                }
            }
        }
    } else {
        // The keys the PC icons show for the menu's prompts: Q next tab (RB),
        // X (X), Ctrl back (B).
        for (down, button) in [
            (at(0x10), RIGHT_SHOULDER),
            (at(SCAN_X), X),
            (vk(0xA2) || vk(0xA3), B),
        ] {
            if down {
                buttons |= button;
            }
        }
    }
    let left_trigger = level(vk(0x2D) || v_aim).max(if drive_world { level(at(SCAN_S)) } else { 0.0 });
    let throttle = drive_world && at(SCAN_W) && !at(SCAN_S);
    let right_trigger = level(vk(0x2E)).max(level(throttle));
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x,
        right_y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(scan_code: u32, virtual_key: u8) -> KeyState {
        KeyState { scan_code, virtual_key, ..Default::default() }
    }

    /// A and D together sweep both sticks, mirrored, from up (on foot and driving); one of
    /// them still steps aside or steers.
    #[test]
    fn a_and_d_sweep_both_sticks() {
        assert_eq!(both_sticks(0), (0.0, 1.0, -0.0, 1.0));
        let (lx, ly, rx, ry) = both_sticks(SWEEP_MS / 2);
        assert!((lx - 1.0).abs() < 1e-5 && ly.abs() < 1e-5 && (rx + 1.0).abs() < 1e-5 && ry.abs() < 1e-5);
        let (_, ly, _, ry) = both_sticks(SWEEP_MS);
        assert!((ly + 1.0).abs() < 1e-5 && (ry + 1.0).abs() < 1e-5);
        assert_eq!(both_sticks(2 * SWEEP_MS), both_sticks(0));
        let ad = [key(SCAN_A, b'A'), key(SCAN_D, b'D')];
        for drive in [false, true] {
            let p = pc_keys_with(&ad, false, drive);
            assert!(p.left_x >= 0.0 && (p.left_x + p.right_x).abs() < 1e-5 && (p.left_y - p.right_y).abs() < 1e-5);
        }
        assert_eq!(pc_keys_with(&ad, true, false).left_y, 0.0, "not in a menu");
        let r = pc_keys_with(&[key(SCAN_R, b'R')], false, false);
        assert_eq!(r.buttons & B, B, "R reloads on foot");
        let a = pc_keys_with(&[key(SCAN_A, b'A')], false, false);
        assert_eq!((a.left_x, a.left_y, a.right_y), (-1.0, 0.0, 0.0));
        assert_eq!(pc_keys_with(&[key(SCAN_A, b'A')], false, true).left_x, -1.0);
    }

    /// A tap of V holds View for the set time; holding V does not stretch it.
    #[test]
    fn v_presses_for_a_while_from_the_press() {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        let v: VState = (AtomicBool::new(false), AtomicU64::new(0));
        assert_eq!(v_since(&v, false, 100, 400), None);
        assert_eq!((v_since(&v, true, 1000, 400), v_since(&v, false, 1100, 400), v_since(&v, false, 1399, 400)), (Some(0), Some(100), Some(399)));
        assert_eq!(v_since(&v, false, 1400, 400), None);
        assert_eq!((v_since(&v, true, 5000, 400), v_since(&v, true, 5300, 400), v_since(&v, true, 5400, 400)), (Some(0), Some(300), None), "held: once");
    }

    /// On foot W walks and Esc pauses; in a menu Esc goes back and Enter accepts; driving, W is the gas.
    #[test]
    fn the_layout_follows_where_the_player_is() {
        let w = [key(SCAN_W, b'W'), key(1, 0x1B)];
        let foot = pc_keys_with(&w, false, false);
        assert_eq!((foot.left_y, foot.buttons, foot.right_trigger), (1.0, MENU, 0.0));
        assert_eq!(pc_keys_with(&[key(1, 0x1B), key(0x1C, 0x0D)], true, false).buttons, B | A);
        let drive = pc_keys_with(&w[..1], false, true);
        assert_eq!((drive.left_y, drive.right_trigger), (0.0, 1.0));
    }
}

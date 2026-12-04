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
const SCAN_BUTTONS: [(u32, u32); 6] = [
    (SCAN_F, Y),            // F: enter, leave a vehicle (also toggles drive mode)
    (0x2E, RIGHT_STICK),    // C: hold to look behind
    (0x2F, VIEW),           // V: View (the layout's TOUCHPAD_CONDITIONAL; unverified)
    (0x2C, DOWN),           // Z: HUD, radar
    (0x22, RIGHT),          // G: detonate
    (0x32, VIEW),           // M: map (the pad's View, as V)
];

/// Which way A+D pushes the right stick: up, or down with `DARNER_AD_RIGHT=down`.
fn both_right() -> f32 {
    static DOWN: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("DARNER_AD_RIGHT").is_some_and(|v| v == "down"));
    if *DOWN { -1.0 } else { 1.0 }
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
    // A and D held together on foot (they cancel otherwise): both sticks pushed, for the
    // two-ring minigames whose prompts show W and the mouse (left stick up, right stick moved).
    let both = !drive_world && !menu && at(SCAN_A) && at(SCAN_D) && !at(SCAN_W) && !at(SCAN_S);
    let (left_y, right_y) = if both { (1.0, both_right()) } else { (left_y, right_y) };
    let mut buttons = KEY_BUTTONS
        .iter()
        .filter(|(key, _)| vk(*key))
        .fold(0, |all, (_, bit)| all | bit)
        | SCAN_BUTTONS
            .iter()
            .filter(|(scan, _)| at(*scan))
            .fold(0, |all, (_, bit)| all | bit)
        | if vk(0x1B) { if menu { B } else { MENU } } else { 0 };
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
    let left_trigger = level(vk(0x2D)).max(if drive_world { level(at(SCAN_S)) } else { 0.0 });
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

    /// A and D together push both sticks on foot only; one of them still steps aside.
    #[test]
    fn a_and_d_push_both_sticks_on_foot() {
        let ad = [key(SCAN_A, b'A'), key(SCAN_D, b'D')];
        let foot = pc_keys_with(&ad, false, false);
        assert_eq!((foot.left_x, foot.left_y, foot.right_y), (0.0, 1.0, 1.0));
        let drive = pc_keys_with(&ad, false, true);
        assert_eq!((drive.left_y, drive.right_y), (0.0, 0.0));
        let r = pc_keys_with(&[key(SCAN_R, b'R')], false, false);
        assert_eq!(r.buttons & B, B, "R reloads on foot");
        let a = pc_keys_with(&[key(SCAN_A, b'A')], false, false);
        assert_eq!((a.left_x, a.left_y, a.right_y), (-1.0, 0.0, 0.0));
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

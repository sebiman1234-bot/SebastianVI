//! ReVIctory's overlay on this engine: our own pause menu (`DARNER_ESC_MENU=1`, [`esc`]),
//! drawn with egui by a painter of ours ([`paint`]) on the swap chain's buffer right before
//! it is presented ([`draw`], called beside the F1 menu's draw in `crate::host`).
//!
//! While the menu is open it has the keyboard and the mouse: the window's input messages
//! stop at [`input::message`] (first thing in the window procedure, `darner_hle`
//! `lifecycle`), and the input module reads every key as released ([`crate::input_taken`]).

pub(crate) mod draw;
pub mod esc;
pub mod feed;
pub mod input;
pub(crate) mod paint;
#[cfg(all(test, feature = "diagnostics"))]
mod shots;
pub(crate) mod ui;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Whether the overlay is there at all: only the ESC menu lives in it on this engine.
/// On by default since it was checked in game; `DARNER_ESC_MENU=0` gives back the game's own pause menu.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("DARNER_ESC_MENU").is_some_and(|v| v == "0"))
}

/// The menu is open (and has the input).
static MENU: AtomicBool = AtomicBool::new(false);

pub(crate) fn menu_open() -> bool {
    MENU.load(Relaxed)
}

/// Whether the menu has the keyboard and the mouse: the title must not get them.
pub fn captured() -> bool {
    MENU.load(Relaxed)
}

pub(crate) fn menu_only() -> bool {
    MENU.load(Relaxed)
}

pub(crate) fn set_menu(open: bool) {
    if !open {
        esc::menu_closed();
    }
    if !enabled() || MENU.swap(open, Relaxed) == open {
        return;
    }
    tracing::info!(open, "overlay: our menu; while open the title gets no keyboard or mouse");
    input::menu_changed(open);
}

/// Pixels per egui point for a picture `height` lines high (1 at 1080 lines).
pub(crate) fn pixels_per_point(height: u32) -> f32 {
    (height as f32 / 1080.0).clamp(0.75, 3.0)
}

/// A user-side picture file (`KBA1`, u32 width, u32 height, zlib RGBA: made on this machine
/// by `esc-menu/tools`, never shipped).
pub(crate) fn kba(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.get(..4)? != b"KBA1" {
        return None;
    }
    let (w, h) = (
        u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize,
        u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize,
    );
    // (A file of the user's: no more than a 4K picture is taken.)
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut rgba = vec![0u8; w * h * 4];
    let (out, rc) = zlib_rs::decompress_slice(&mut rgba, &bytes[12..], zlib_rs::InflateConfig::default());
    (rc == zlib_rs::ReturnCode::Ok && out.len() == w * h * 4).then(|| egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

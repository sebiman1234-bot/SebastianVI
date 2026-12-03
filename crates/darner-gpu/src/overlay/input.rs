//! The overlay's input: the title's window procedure asks [`message`] first
//! (`darner_hle::modules::lifecycle`). While our menu is open every keyboard and mouse
//! message is kept from the title and queued for egui, and the cursor is the user's arrow
//! (or what egui asks for). From ReVIctory's `overlay/input.rs`, without its F1/F3 keys and
//! its poll for a window with no procedure of ours.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A message of the window, kept for the next egui frame. Positions are
/// shares of the client area (0..1), as the picture may be scaled to it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Raw {
    Moved([f32; 2]),
    Button { at: [f32; 2], button: u8, pressed: bool },
    Wheel([f32; 2]),
    Key { vk: u16, pressed: bool, repeat: bool },
    Text(String),
    Gone,
}

/// Modifier keys as a message found them: alt, ctrl, shift.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mods {
    pub(crate) alt: bool,
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
}

/// At most this many messages wait (the presenting thread may stall).
const MOST: usize = 1024;

/// `WM_MOUSELEAVE` (in the system's headers with the tracking calls).
const MOUSE_LEAVE: u32 = 0x02A3;

static QUEUE: Mutex<Vec<(Raw, Mods)>> = Mutex::new(Vec::new());
/// The window messages come from.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// A high surrogate waiting for its low half.
static HIGH: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
/// The cursor egui asks for ([`Cursor`]).
static CURSOR: AtomicU8 = AtomicU8::new(0);

/// The cursors the menu shows (its pages ask for the arrow only so far).
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Cursor {
    Arrow = 0,
    Text = 1,
    Hand = 2,
    SizeWe = 3,
    SizeNs = 4,
    SizeAll = 5,
}

pub(crate) fn set_cursor(cursor: Cursor) {
    CURSOR.store(cursor as u8, Relaxed);
}

/// What egui asks for: the user's own cursor for pointing and clicking, the
/// system's for typing and sizing (their shape says what a drag does).
fn cursor() -> HCURSOR {
    let id = match CURSOR.load(Relaxed) {
        1 => IDC_IBEAM,
        3 => IDC_SIZEWE,
        4 => IDC_SIZENS,
        5 => IDC_SIZEALL,
        _ => return custom_cursor(),
    };
    // SAFETY: a stock cursor.
    unsafe { LoadCursorW(std::ptr::null_mut(), id) }
}

/// The user's cursor (Belobug's `cursor.cur`, hot spot at its tip), made once
/// from a copy written to the temporary folder; the system arrow if that
/// fails. Shared with the title's menus (`victory_hle` `gameinput::mouse`).
pub fn custom_cursor() -> HCURSOR {
    static MADE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MADE.get_or_init(|| {
        use std::os::windows::ffi::OsStrExt;
        let path = std::env::temp_dir().join(format!("sebastianvi-cursor-{}.cur", std::process::id()));
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let loaded = std::fs::write(&path, include_bytes!("../../../../apps/darner/assets/cursor.cur"))
            .ok()
            // SAFETY: a NUL-terminated path of a file just written.
            .map(|()| unsafe { LoadCursorFromFileW(wide.as_ptr()) })
            .filter(|c| !c.is_null());
        let _ = std::fs::remove_file(&path);
        tracing::info!(custom = loaded.is_some(), "overlay: the user's cursor");
        // SAFETY: a stock cursor.
        loaded.unwrap_or_else(|| unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) }) as usize
    }) as HCURSOR
}

fn push(raw: Raw, mods: Mods) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if queue.len() < MOST {
        queue.push((raw, mods));
    }
}

/// The messages since the last call.
pub(crate) fn take() -> Vec<(Raw, Mods)> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn mods() -> Mods {
    // SAFETY: plain queries of this thread's key state.
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk)) } < 0;
    Mods { alt: down(VK_MENU), ctrl: down(VK_CONTROL), shift: down(VK_SHIFT) }
}

/// A point of the client area as shares of it.
fn share(hwnd: HWND, x: i32, y: i32) -> [f32; 2] {
    let mut rect = RECT::default();
    // SAFETY: a window of this process and room for the answer.
    unsafe { GetClientRect(hwnd, &mut rect) };
    let w = (rect.right - rect.left).max(1) as f32;
    let h = (rect.bottom - rect.top).max(1) as f32;
    [x as f32 / w, y as f32 / h]
}

fn point(lparam: isize) -> (i32, i32) {
    (i32::from(lparam as u16 as i16), i32::from((lparam >> 16) as u16 as i16))
}

/// What our window procedure does with `msg` before the title's: `Some`
/// with the answer if the title is not to see it. `hwnd` is the window's
/// handle as an integer.
pub fn message(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    if !super::enabled() {
        return None;
    }
    let window = hwnd as HWND;
    WINDOW.store(hwnd, Relaxed);
    let key_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
    let key_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
    if key_down || key_up {
        let vk = wparam as u16;
        let repeat = lparam & (1 << 30) != 0;
        if !super::captured() {
            return None;
        }
        // Our pause menu takes Esc itself (back a page, or resume).
        if key_down && vk == VK_ESCAPE && !super::esc::is_open() {
            super::set_menu(false);
            return Some(0);
        }
        push(Raw::Key { vk, pressed: key_down, repeat }, mods());
        return Some(0);
    }
    if !super::captured() {
        return None;
    }
    match msg {
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam);
            push(Raw::Moved(share(window, x, y)), mods());
            Some(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK
        | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK => {
            let (x, y) = point(lparam);
            let button = match msg {
                WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => 0,
                WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => 1,
                _ => 2,
            };
            let pressed = !matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP);
            // SAFETY: our own window, on its thread.
            unsafe {
                if pressed {
                    SetCapture(window);
                } else {
                    ReleaseCapture();
                }
            }
            push(Raw::Button { at: share(window, x, y), button, pressed }, mods());
            Some(0)
        }
        WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => Some(1),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let notches = f32::from((wparam >> 16) as u16 as i16) / 120.0;
            let delta = if msg == WM_MOUSEWHEEL { [0.0, notches] } else { [-notches, 0.0] };
            push(Raw::Wheel(delta), mods());
            Some(0)
        }
        MOUSE_LEAVE => {
            push(Raw::Gone, Mods::default());
            Some(0)
        }
        WM_CHAR => {
            let unit = wparam as u16;
            if (0xD800..0xDC00).contains(&unit) {
                HIGH.store(unit, Relaxed);
                return Some(0);
            }
            let units = match HIGH.swap(0, Relaxed) {
                0 => vec![unit],
                high => vec![high, unit],
            };
            let text: String = char::decode_utf16(units).filter_map(Result::ok).filter(|c| !c.is_control()).collect();
            if !text.is_empty() {
                push(Raw::Text(text), mods());
            }
            Some(0)
        }
        WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR | WM_UNICHAR | WM_HOTKEY | WM_APPCOMMAND => Some(0),
        // Raw input must still be let go of by the system.
        // SAFETY: the window's own message, answered as the system would.
        WM_INPUT => Some(unsafe { DefWindowProcW(window, msg, wparam, lparam) }),
        WM_SETCURSOR if lparam as u32 & 0xFFFF == HTCLIENT => {
            // SAFETY: a cursor kept for good, set on the window's thread.
            unsafe { SetCursor(cursor()) };
            Some(1)
        }
        _ => None,
    }
}

/// The menu opened or closed: what was queued goes, and the window is asked
/// to set its cursor again at once (shown with the menu; the title's or
/// none after).
pub(crate) fn menu_changed(open: bool) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    HIGH.store(0, Relaxed);
    if !open {
        set_cursor(Cursor::Arrow);
    }
    let hwnd = WINDOW.load(Relaxed) as HWND;
    if !hwnd.is_null() {
        let lparam = (HTCLIENT as isize) | ((WM_MOUSEMOVE as isize) << 16);
        // SAFETY: an asynchronous post to a window of this process.
        unsafe { PostMessageW(hwnd, WM_SETCURSOR, hwnd as usize, lparam) };
        if !open {
            // SAFETY: as above; a held capture is let go.
            unsafe { ReleaseCapture() };
        }
    }
}

/// egui's name of a virtual key, for those the menu uses.
pub(crate) fn key(vk: u16) -> Option<egui::Key> {
    use egui::Key as K;
    const LETTERS: [K; 26] = [
        K::A, K::B, K::C, K::D, K::E, K::F, K::G, K::H, K::I, K::J, K::K, K::L, K::M, K::N, K::O, K::P, K::Q,
        K::R, K::S, K::T, K::U, K::V, K::W, K::X, K::Y, K::Z,
    ];
    const DIGITS: [K; 10] = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9];
    Some(match vk {
        VK_LEFT => K::ArrowLeft,
        VK_RIGHT => K::ArrowRight,
        VK_UP => K::ArrowUp,
        VK_DOWN => K::ArrowDown,
        VK_ESCAPE => K::Escape,
        VK_TAB => K::Tab,
        VK_BACK => K::Backspace,
        VK_RETURN => K::Enter,
        VK_SPACE => K::Space,
        VK_INSERT => K::Insert,
        VK_DELETE => K::Delete,
        VK_HOME => K::Home,
        VK_END => K::End,
        VK_PRIOR => K::PageUp,
        VK_NEXT => K::PageDown,
        VK_OEM_MINUS | VK_SUBTRACT => K::Minus,
        VK_OEM_PLUS | VK_ADD => K::Plus,
        VK_OEM_PERIOD | VK_DECIMAL => K::Period,
        VK_OEM_COMMA => K::Comma,
        0x30..=0x39 => DIGITS[usize::from(vk - 0x30)],
        0x60..=0x69 => DIGITS[usize::from(vk - 0x60)],
        0x41..=0x5A => LETTERS[usize::from(vk - 0x41)],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_by_name() {
        assert_eq!(key(VK_RETURN), Some(egui::Key::Enter));
        assert_eq!(key(0x41), Some(egui::Key::A));
        assert_eq!(key(0x5A), Some(egui::Key::Z));
        assert_eq!(key(0x39), Some(egui::Key::Num9));
        assert_eq!(key(0x65), Some(egui::Key::Num5));
        assert_eq!(key(VK_F11), None);
    }

    #[test]
    fn points_are_signed() {
        assert_eq!(point(((-5i32 as u16 as isize) << 16) | 12), (12, -5));
    }
}

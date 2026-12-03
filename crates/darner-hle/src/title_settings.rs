//! The title's settings changed its own way, for our pause menu's Settings page
//! (`darner_gpu::overlay`, `DARNER_ESC_MENU=1`; from ReVIctory's `title_settings.rs` and
//! `settings_hook.rs`, game_scarlett_master.exe 1.0.2.1, image offsets).
//!
//! - The service is `[+0xaad3ce0]`, its settings manager `[service + 8]` (vtable
//!   +0x6194cc0). The manager keeps the current settings object at +0x848 (0x6f8 bytes: the
//!   profile's members, then from +0x450 the collection with the quality levels).
//! - The request (+0x2244bf0, through the thunk +0x22427f0 in vtable slot +0x40):
//!   `request(manager, object)` compares the object with the current one; if it differs it
//!   copies it to +0xf40 and sets the flag +0x2488 (or keeps it for a deferred apply).
//! - The update (+0xcab420), on the title's thread: with +0x2488 set it applies +0xf40
//!   (+0x2246720) and clears the flag.
//! - After a change the title's Settings screen calls +0x23a6680(service), which has the
//!   title write its profile save (the file and its checksum are the title's: a save
//!   edited by hand is refused with LOAD ERROR).
//!
//! A change the page asks for ([`feed`]) is made as the title's own screen makes it: a
//! copy of the current object with the members changed goes to the request, on a thread
//! of the title's. That is the update itself ([`install`] hooks its entry) while it runs;
//! under our menu the game is paused and its update does not run, so the change is then
//! made at the title's next reading of its input ([`title_thread_point`]) and applied as
//! the update would. Every function called is compared with its known bytes first:
//! another build of the title, and the page is read-only and says so.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use darner_gpu::overlay::feed::{self, ProfileEdit};
use darner_loader::callhook::{self, Regs};

const MANAGER: usize = 0xaad_3ce0;
const VTABLE: usize = 0x619_4cc0;
const REQUEST_SLOT: usize = 0x40;
const CURRENT: usize = 0x848;
const WRAPPER_LEN: usize = 0x6f8;
const APPLY_FLAG: usize = 0x2488;

/// A function of the title's and how it starts.
struct Site {
    at: usize,
    head: &'static [u8],
}

/// `push rsi ; sub rsp, 20h` (the bytes the hook replaces) `; cmp dword [rcx+840h], 0 ; mov rsi, rcx`.
const UPDATE: Site = Site { at: 0xca_b420, head: &[0x56, 0x48, 0x83, 0xec, 0x20, 0x83, 0xb9, 0x40, 0x08, 0x00, 0x00, 0x00, 0x48, 0x89, 0xce] };
/// `jmp +0x2244bf0`.
const THUNK: Site = Site { at: 0x224_27f0, head: &[0xe9, 0xfb, 0x23, 0x00, 0x00] };
const REQUEST: Site = Site {
    at: 0x224_4bf0,
    head: &[
        0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0x48, 0x81, 0xc1, 0x48, 0x08, 0x00, 0x00, 0x48, 0x89, 0xd7, 0xe8, 0xd6, 0x0e, 0x6e, 0x03, 0x84,
        0xc0, 0x75, 0x61,
    ],
};
/// `cmp byte [rcx+248bh], 0 ; jz +1 ; ret ; lea rdx, [rcx+0f40h] ; xor r8d, r8d ; jmp SetSystemSettingsAndApply`.
const APPLY_REQUESTED: Site = Site {
    at: 0x224_6720,
    head: &[0x80, 0xb9, 0x8b, 0x24, 0x00, 0x00, 0x00, 0x74, 0x01, 0xc3, 0x48, 0x8d, 0x91, 0x40, 0x0f, 0x00, 0x00, 0x45, 0x31, 0xc0, 0xe9],
};
/// `push rsi ; sub rsp, 20h ; mov rsi, rcx ; call ...`.
const AFTER_CHANGE: Site = Site { at: 0x23a_6680, head: &[0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0xe8] };

/// The image the sites were found in (0: none, the page is read-only).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The title's settings update as the hook saw it: when it last ran ([`now_ms`]; 0: never).
static UPDATE_LAST_MS: AtomicU64 = AtomicU64::new(0);
static UPDATE_THREAD: AtomicU32 = AtomicU32::new(0);

/// Milliseconds since the first look.
fn now_ms() -> u64 {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

/// Hooks the title's settings update and gives the page its reader, if our menu is on
/// and the title's code is the one known.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if !darner_gpu::overlay::esc::enabled() {
        return;
    }
    // SAFETY: the caller's promise: the image is mapped, each site lies inside it.
    let differs = [&UPDATE, &THUNK, &REQUEST, &APPLY_REQUESTED, &AFTER_CHANGE]
        .into_iter()
        .find(|s| unsafe { std::slice::from_raw_parts((base + s.at) as *const u8, s.head.len()) } != s.head);
    if let Some(site) = differs {
        tracing::warn!(at = format_args!("{:#x}", site.at), "title settings: the title's code is not the one known (another build?); our Settings page is read-only");
        feed::set_read_only("Read-only: the game's settings code is not the one known (another build?).".to_owned());
        return;
    }
    // SAFETY: the caller's promise; `hook_entry` compares the prologue once more.
    if let Err(e) = unsafe { callhook::hook_entry(base + UPDATE.at, &UPDATE.head[..5], update_entered) } {
        tracing::warn!(error = %e, "title settings: the settings update is not hooked; our Settings page is read-only");
        feed::set_read_only("Read-only: the game's settings update could not be hooked.".to_owned());
        return;
    }
    BASE.store(base, Relaxed);
    feed::set_profile_reader(read);
    tracing::info!("title settings: our Settings page reads the title's settings and changes them through its own request");
}

/// A member of the current settings object, for the page.
fn read(offset: usize, len: usize) -> Option<u64> {
    let base = BASE.load(Relaxed);
    if base == 0 || len > 8 || offset + len > WRAPPER_LEN {
        return None;
    }
    // SAFETY: the title's globals (its build is the one known); each pointer is looked at
    // before it is followed, and the object is `WRAPPER_LEN` bytes inside the manager.
    unsafe {
        let manager = manager(base)?;
        let mut value = [0u8; 8];
        std::ptr::copy_nonoverlapping(manager.add(CURRENT + offset), value.as_mut_ptr(), len);
        Some(u64::from_le_bytes(value))
    }
}

/// The title's settings manager, once it has made it.
unsafe fn manager(base: usize) -> Option<*mut u8> {
    let plausible = |p: usize| (0x1_0000..0x7fff_ffff_0000).contains(&p) && p % 8 == 0;
    // SAFETY: a global of the image; the service and the manager are heap objects of the
    // title's that live for the run once made.
    unsafe {
        let service = ((base + MANAGER) as *const usize).read();
        if !plausible(service) {
            return None;
        }
        let manager = ((service + 8) as *const usize).read();
        (plausible(manager) && (manager as *const usize).read() == base + VTABLE).then_some(manager as *mut u8)
    }
}

/// The title's settings update is entered (on the title's thread, `rcx` its manager): a
/// change that waits is asked for right here, and the update applies it itself.
unsafe extern "C" fn update_entered(regs: *mut Regs) {
    UPDATE_LAST_MS.store(now_ms(), Relaxed);
    if UPDATE_THREAD.load(Relaxed) == 0 {
        // SAFETY: a plain query.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        UPDATE_THREAD.store(thread, Relaxed);
        tracing::info!(thread, "title settings: the game's settings update runs (its first call seen)");
    }
    if feed::pending() {
        // SAFETY: the registers the thunk saved for this call.
        let manager = unsafe { (*regs).rcx } as usize as *mut u8;
        take(manager, false);
    }
}

/// The title reads its input (one of its threads is in our code): a change that waits
/// while the settings update has not run for a second (the game is paused under our menu)
/// is made here, and applied as the update would.
pub(crate) fn title_thread_point() {
    if !feed::pending() {
        return;
    }
    let base = BASE.load(Relaxed);
    let last = UPDATE_LAST_MS.load(Relaxed);
    // (Never seen: the title has not come as far as its settings yet.)
    if base == 0 || last == 0 || now_ms().saturating_sub(last) < 1000 {
        return;
    }
    // SAFETY: the build is the one known.
    if let Some(manager) = unsafe { manager(base) } {
        take(manager, true);
    }
}

/// Makes the request (and, off the update, the apply) and says what came of it.
fn take(manager: *mut u8, fallback: bool) {
    // (One at a time: the update and an input reading may come on two threads.)
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Relaxed) {
        return;
    }
    let base = BASE.load(Relaxed);
    let edits = feed::take_profile_edits();
    // (A panic must not unwind into the title's code.)
    // SAFETY: on a thread of the title's, with its manager, its build the one known.
    let done = std::panic::catch_unwind(|| unsafe { request(base, manager, &edits, fallback) });
    let by = if fallback { "at the title's input reading (its settings update is not running)" } else { "in the title's settings update" };
    match done {
        Ok(Ok((what, changed))) => tracing::info!(what, changed, by, "title settings: asked of the title's own request"),
        Ok(Err(why)) => tracing::warn!(why, by, "title settings: the change was not asked of the title"),
        Err(_) => tracing::warn!(by, "title settings: a panic in our code; nothing changed"),
    }
    BUSY.store(false, Relaxed);
}

/// The settings object as the title's request takes it.
#[repr(C, align(16))]
struct Wrapper([u8; WRAPPER_LEN.next_multiple_of(16)]);

/// Asks the title of the image at `base` for `edits` through the request of `manager`;
/// with `apply`, applies what the request flagged, as the update would. What was set, and
/// whether the title saw a change.
///
/// # Safety
/// `manager` is the title's settings manager, this thread one of the title's, and the
/// image's functions the known ones ([`install`]).
unsafe fn request(base: usize, manager: *mut u8, edits: &[ProfileEdit], apply: bool) -> Result<(String, bool), String> {
    // SAFETY: the manager's first word and its vtable's slot, readable by the caller's promise.
    let known = unsafe { (manager as *const usize).read() == base + VTABLE && ((base + VTABLE + REQUEST_SLOT) as *const usize).read() == base + THUNK.at };
    if !known {
        return Err("the settings manager is not the one expected".to_owned());
    }
    let mut wrapper = Box::new(Wrapper([0; WRAPPER_LEN.next_multiple_of(16)]));
    let mut said = Vec::new();
    let mut profile = false;
    // SAFETY: the title's current settings object (as long as our copy), on a thread of
    // the title's; each edit is checked to lie inside the copy.
    unsafe {
        std::ptr::copy_nonoverlapping(manager.add(CURRENT), wrapper.0.as_mut_ptr(), WRAPPER_LEN);
        for e in edits {
            if !matches!(e.len, 1 | 2 | 4) || e.offset + e.len > WRAPPER_LEN {
                continue;
            }
            std::ptr::copy_nonoverlapping(e.bits.to_le_bytes().as_ptr(), wrapper.0.as_mut_ptr().add(e.offset), e.len);
            profile |= e.offset < feed::COLLECTION;
            said.push(format!("+{:#x} = {}", e.offset, e.bits));
        }
    }
    if said.is_empty() {
        return Ok(("nothing to apply".to_owned(), false));
    }
    type Request = unsafe extern "system" fn(*mut u8, *const u8) -> u8;
    type One = unsafe extern "system" fn(*mut u8);
    // SAFETY: the title's own functions (their bytes compared at load), called as the
    // title calls them: the request with the manager and a settings object (it copies
    // what it needs); the apply with the manager, only with the request's flag set; the
    // screen's "after a change" with the service, which writes the profile save.
    unsafe {
        let ask: Request = std::mem::transmute::<usize, Request>(base + REQUEST.at);
        let changed = ask(manager, wrapper.0.as_ptr()) & 1 != 0;
        if changed && apply && manager.add(APPLY_FLAG).read() != 0 {
            let apply: One = std::mem::transmute::<usize, One>(base + APPLY_REQUESTED.at);
            apply(manager);
            manager.add(APPLY_FLAG).write(0);
        }
        if profile {
            let after: One = std::mem::transmute::<usize, One>(base + AFTER_CHANGE.at);
            after(((base + MANAGER) as *const usize).read() as *mut u8);
        }
        Ok((said.join(", "), changed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The request goes to the title's function with the manager and a copy of the current
    /// settings holding the members asked for, the current ones untouched; the flagged
    /// change is applied only off the update; a manager of another vtable is refused. On a
    /// fake image: a "request" at the request's place that keeps what it got.
    #[test]
    fn the_request_gets_a_changed_copy() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let level = (feed::COLLECTION + 0x50) as u32;
        // mov eax, [rdx+level] ; mov [rcx+10h], eax ; mov [rcx+18h], rdx ;
        // mov byte [rcx+2488h], 1 ; mov al, 1 ; ret
        let mut code = vec![0x8b, 0x82];
        code.extend(level.to_le_bytes());
        code.extend([0x89, 0x41, 0x10, 0x48, 0x89, 0x51, 0x18, 0xc6, 0x81, 0x88, 0x24, 0x00, 0x00, 0x01, 0xb0, 0x01, 0xc3]);
        // The apply: mov dword [rcx+20h], 5ah ; ret.
        let apply = [0xc7, 0x41, 0x20, 0x5a, 0x00, 0x00, 0x00, 0xc3];
        // SAFETY: memory of our own: reserved, the pages used committed, written and run inside it.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), VTABLE + 0x1000, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            assert!(!VirtualAlloc(((base + REQUEST.at) & !0xfff) as *const _, 0x3000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            assert!(!VirtualAlloc((base + VTABLE) as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE).is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), (base + REQUEST.at) as *mut u8, code.len());
            std::ptr::copy_nonoverlapping(apply.as_ptr(), (base + APPLY_REQUESTED.at) as *mut u8, apply.len());
            ((base + VTABLE + REQUEST_SLOT) as *mut usize).write(base + THUNK.at);
            let mut memory = vec![0u64; 0x3000 / 8];
            let m = memory.as_mut_ptr().cast::<u8>();
            (m as *mut usize).write(base + VTABLE);
            let current = m.add(CURRENT + level as usize).cast::<u32>();
            current.write(1);
            let edit = |offset, len, bits| ProfileEdit { offset, len, bits };
            // In the update: asked, flagged, not applied by us; a member that would not fit is left out.
            let said = request(base, m, &[edit(level as usize, 4, 3), edit(WRAPPER_LEN - 2, 4, 9), edit(8, 3, 9)], false).unwrap();
            assert_eq!(said, (format!("+{level:#x} = 3"), true));
            assert_eq!((m.add(0x10).cast::<u32>().read(), m.add(APPLY_FLAG).read(), m.add(0x20).cast::<u32>().read()), (3, 1, 0));
            assert_ne!(m.add(0x18).cast::<usize>().read(), m as usize + CURRENT, "a copy, not the current object");
            assert_eq!(m.add(0x18).cast::<usize>().read() % 16, 0);
            assert_eq!(current.read(), 1);
            // Off the update: applied as the update would, the flag cleared.
            request(base, m, &[edit(level as usize, 4, 2)], true).unwrap();
            assert_eq!((m.add(0x10).cast::<u32>().read(), m.add(APPLY_FLAG).read(), m.add(0x20).cast::<u32>().read()), (2, 0, 0x5a));
            // Nothing asked, and another object: the title's request is not called.
            m.add(0x10).cast::<u32>().write(0);
            assert_eq!(request(base, m, &[], true).unwrap().1, false);
            (m as *mut usize).write(base + VTABLE + 8);
            assert!(request(base, m, &[edit(level as usize, 4, 3)], true).is_err());
            assert_eq!(m.add(0x10).cast::<u32>().read(), 0);
            VirtualFree(base as *mut _, 0, MEM_RELEASE);
        }
    }
}

//! What goes between the ESC menu's Settings page (this crate) and the title's settings
//! (`darner_hle::title_settings`): the members the page changes, and a reader of the live ones.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// One member of the title's settings object: where it is in the object, its length (1, 2
/// or 4) and its new value as the object holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileEdit {
    pub offset: usize,
    pub len: usize,
    pub bits: u32,
}

/// Where the settings collection (the quality levels) starts in the settings object; the
/// profile's members are before it.
pub const COLLECTION: usize = 0x450;

static EDITS: Mutex<Vec<ProfileEdit>> = Mutex::new(Vec::new());
static PENDING: AtomicBool = AtomicBool::new(false);
static READER: std::sync::OnceLock<fn(usize, usize) -> Option<u64>> = std::sync::OnceLock::new();
/// Why the page cannot change settings, if it cannot.
static READ_ONLY: Mutex<Option<String>> = Mutex::new(None);

/// Sets what reads `len` bytes at `offset` of the title's current settings object.
pub fn set_profile_reader(read: fn(usize, usize) -> Option<u64>) {
    let _ = READER.set(read);
}

/// A member as it is now; `None` while the title has no settings yet (or is another build).
pub(crate) fn profile_value(offset: usize, len: usize) -> Option<u64> {
    READER.get().and_then(|read| read(offset, len))
}

/// The page stays read-only, and says `why`.
pub fn set_read_only(why: String) {
    *READ_ONLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
}

pub(crate) fn editable() -> Result<(), String> {
    READ_ONLY.lock().unwrap_or_else(|e| e.into_inner()).clone().map_or(Ok(()), Err)
}

/// The menu changes a member: it goes with the next settings request made on one of the
/// title's threads. One not taken yet for the same member is replaced.
pub(crate) fn request_profile_setting(edit: ProfileEdit) {
    let mut edits = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    edits.retain(|e| e.offset != edit.offset);
    edits.push(edit);
    PENDING.store(true, Relaxed);
    tracing::info!(?edit, "menu: a setting asked of the title");
}

/// Whether a change waits (one load: asked at every input reading of the title's).
pub fn pending() -> bool {
    PENDING.load(Relaxed)
}

/// The members asked for, once.
pub fn take_profile_edits() -> Vec<ProfileEdit> {
    PENDING.store(false, Relaxed);
    std::mem::take(&mut *EDITS.lock().unwrap_or_else(|e| e.into_inner()))
}

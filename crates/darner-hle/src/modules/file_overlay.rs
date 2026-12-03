//! Replacement files for the title's package (not the F1 menu,
//! `darner_gpu::overlay`), kept outside it: with
//! `DARNER_OVERLAY_DIR=<folder>`, a file there at the same path as a file
//! of the package (`G:\`) is opened in its place. A replacement of another
//! size than the package's file is ignored (made from another version of
//! the title). Nothing in the package folder is changed; the files are the
//! user's own, made from their copy of the title (README "Input": PC button
//! symbols).
//!
//! From Belobug (GPL-3.0-or-later), unchanged.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Replacement files by package path (lower case, `\` separated).
pub(crate) struct Overlay {
    files: HashMap<String, PathBuf>,
    /// Paths whose size has been compared with the package's: usable?
    checked: Mutex<HashMap<String, bool>>,
}

static OVERLAY: LazyLock<Overlay> = LazyLock::new(|| {
    let folder = std::env::var_os("DARNER_OVERLAY_DIR").map(PathBuf::from);
    Overlay::new(folder.as_deref())
});

/// The replacement (host path, NUL-terminated) for the package file at
/// `tail` (the title's path after `G:`), the package being at `root`.
pub(crate) fn file(root: &[u16], tail: &[u16]) -> Option<Vec<u16>> {
    OVERLAY.file(root, tail)
}

/// `tail` as a key: lower case, `\` separated, no `.`; `None` for a `..`
/// (it would leave the overlay folder).
fn key(tail: &[u16]) -> Option<String> {
    let tail = String::from_utf16(tail).ok()?;
    let mut parts = Vec::new();
    for part in tail.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part.to_lowercase()),
        }
    }
    (!parts.is_empty()).then(|| parts.join("\\"))
}

impl Overlay {
    pub(crate) fn new(folder: Option<&Path>) -> Overlay {
        let mut files = HashMap::new();
        if let Some(folder) = folder {
            let mut todo = vec![folder.to_path_buf()];
            while let Some(dir) = todo.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    tracing::warn!(dir = %dir.display(), "overlay folder unreadable");
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        todo.push(path);
                    } else if let Ok(relative) = path.strip_prefix(folder)
                        && let Some(k) = key(&wide(relative.as_os_str()))
                    {
                        files.insert(k, path);
                    }
                }
            }
            tracing::info!(folder = %folder.display(), files = files.len(), "overlay");
        }
        Overlay {
            files,
            checked: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn file(&self, root: &[u16], tail: &[u16]) -> Option<Vec<u16>> {
        if self.files.is_empty() {
            return None;
        }
        let k = key(tail)?;
        let replacement = self.files.get(&k)?;
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        let usable = *checked.entry(k.clone()).or_insert_with(|| {
            let original = PathBuf::from(OsString::from_wide(root)).join(&k);
            let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
            let (want, have) = (size(&original), size(replacement));
            let usable = want.is_some() && want == have;
            if usable {
                tracing::info!(file = k, replacement = %replacement.display(), "overlay file used");
            } else {
                tracing::warn!(file = k, ?want, ?have, "overlay file ignored: wrong size");
            }
            usable
        });
        usable.then(|| {
            let mut out = wide(replacement.as_os_str());
            out.push(0);
            out
        })
    }
}

// Patches applied as the title reads (`DARNER_MOD_PATCHES=<file>`): the mod
// loader's list of byte ranges of package files, conflicts already resolved
// (the later mod won), so a 20 GB package file is read in place and nothing
// of it is copied. The size and the original bytes were checked by the
// launcher when it made the list.

use std::sync::Arc;

/// A package file's patches: sorted, not overlapping.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FilePatches {
    /// The size of the package file they were made for.
    pub size: u64,
    pub segments: Vec<(u64, Vec<u8>)>,
}

impl FilePatches {
    /// Puts the patches over `buf`, the bytes read from `offset`.
    pub fn apply(&self, offset: u64, buf: &mut [u8]) {
        let end = offset + buf.len() as u64;
        // The first segment that ends after `offset`.
        let first = self.segments.partition_point(|(at, data)| at + data.len() as u64 <= offset);
        for (at, data) in &self.segments[first..] {
            if *at >= end {
                break;
            }
            let (from, to) = ((*at).max(offset), (at + data.len() as u64).min(end));
            buf[(from - offset) as usize..(to - offset) as usize].copy_from_slice(&data[(from - at) as usize..(to - at) as usize]);
        }
    }
}

/// `patches` (offset, bytes) in load order made into sorted ranges that do
/// not overlap: where two overlap, the later one wins.
pub fn flatten(patches: impl IntoIterator<Item = (u64, Vec<u8>)>) -> Vec<(u64, Vec<u8>)> {
    let mut segs: Vec<(u64, Vec<u8>)> = Vec::new();
    for (at, data) in patches {
        let end = at + data.len() as u64;
        let mut next = Vec::with_capacity(segs.len() + 2);
        for (s, d) in segs {
            let e = s + d.len() as u64;
            if e <= at || end <= s {
                next.push((s, d));
                continue;
            }
            if s < at {
                next.push((s, d[..(at - s) as usize].to_vec()));
            }
            if end < e {
                next.push((end, d[(end - s) as usize..].to_vec()));
            }
        }
        next.push((at, data));
        next.sort_by_key(|(s, _)| *s);
        segs = next;
    }
    segs
}

const MAGIC: &[u8; 8] = b"VMPATCH1";

/// The list as a file: per package file (`key` form) its size and segments.
pub fn encode(files: &[(String, FilePatches)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend((files.len() as u32).to_le_bytes());
    for (name, f) in files {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(f.size.to_le_bytes());
        out.extend((f.segments.len() as u32).to_le_bytes());
        for (at, data) in &f.segments {
            out.extend(at.to_le_bytes());
            out.extend((data.len() as u64).to_le_bytes());
            out.extend(data);
        }
    }
    out
}

/// What [`encode`] made; `Err` says what is wrong with the file.
pub fn decode(bytes: &[u8]) -> Result<HashMap<String, Arc<FilePatches>>, String> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let end = at.checked_add(n).filter(|e| *e <= bytes.len()).ok_or("the patch list ends too soon")?;
        let part = &bytes[at..end];
        at = end;
        Ok(part)
    };
    if take(8)? != MAGIC {
        return Err("not a patch list".into());
    }
    let u32_of = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    let u64_of = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    let mut out = HashMap::new();
    for _ in 0..u32_of(take(4)?) {
        let n = u32_of(take(4)?) as usize;
        let name = String::from_utf8(take(n)?.to_vec()).map_err(|e| e.to_string())?;
        let size = u64_of(take(8)?);
        let mut segments: Vec<(u64, Vec<u8>)> = Vec::new();
        for _ in 0..u32_of(take(4)?) {
            let (offset, len) = (u64_of(take(8)?), u64_of(take(8)?) as usize);
            let data = take(len)?.to_vec();
            if segments.last().is_some_and(|(s, d)| s + d.len() as u64 > offset) || offset + len as u64 > size {
                return Err(format!("{name}: patches overlap or reach past the file"));
            }
            segments.push((offset, data));
        }
        out.insert(name, Arc::new(FilePatches { size, segments }));
    }
    Ok(out)
}

static PATCHES: LazyLock<HashMap<String, Arc<FilePatches>>> = LazyLock::new(|| {
    let Some(path) = std::env::var_os("DARNER_MOD_PATCHES").map(PathBuf::from) else {
        return HashMap::new();
    };
    match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| decode(&b)) {
        Ok(list) => {
            tracing::info!(file = %path.display(), files = list.len(), "mod patches");
            list
        }
        Err(error) => {
            tracing::warn!(file = %path.display(), error, "mod patches ignored");
            HashMap::new()
        }
    }
});

/// The patches of the package file the title opened at `path` (`G:\...`).
pub(crate) fn patches(path: &[u16]) -> Option<Arc<FilePatches>> {
    if PATCHES.is_empty() {
        return None;
    }
    let rest = path.strip_prefix(&[u16::from(b'\\'), u16::from(b'\\'), u16::from(b'?'), u16::from(b'\\')][..]).unwrap_or(path);
    let [letter, colon, tail @ ..] = rest else { return None };
    (u8::try_from(*letter).is_ok_and(|l| l.eq_ignore_ascii_case(&b'G')) && *colon == u16::from(b':'))
        .then(|| PATCHES.get(&key(tail)?))
        .flatten()
        .cloned()
}

/// The list's name for a package path (as [`key`]).
pub fn normalize(path: &str) -> Option<String> {
    key(&path.encode_utf16().collect::<Vec<u16>>())
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn replacements_of_the_same_size_take_the_package_files_place() {
        let package = tempfile::tempdir().unwrap();
        let mods = tempfile::tempdir().unwrap();
        std::fs::create_dir(package.path().join("pack")).unwrap();
        std::fs::create_dir(mods.path().join("pack")).unwrap();
        std::fs::write(package.path().join("data.rpf"), b"orig").unwrap();
        std::fs::write(mods.path().join("data.rpf"), b"mine").unwrap();
        std::fs::write(package.path().join("pack").join("a.rpf"), b"orig").unwrap();
        std::fs::write(mods.path().join("pack").join("A.rpf"), b"longer").unwrap();
        let overlay = Overlay::new(Some(mods.path()));
        let root = wide(package.path().as_os_str());
        let found = |tail: &str| {
            overlay.file(&root, &w(tail)).map(|p| {
                std::fs::read(OsString::from_wide(&p[..p.len() - 1])).unwrap()
            })
        };
        assert_eq!(found("\\data.rpf").as_deref(), Some(&b"mine"[..]));
        assert_eq!(found("/DATA.RPF").as_deref(), Some(&b"mine"[..]));
        assert_eq!(found("\\.\\data.rpf").as_deref(), Some(&b"mine"[..]));
        // Another size: another version of the title.
        assert_eq!(found("\\pack\\a.rpf"), None);
        assert_eq!(found("\\audio.rpf"), None);
        assert_eq!(found("\\pack\\..\\data.rpf"), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn patches_overlay_reads_that_start_or_end_inside_one() {
        let f = FilePatches { size: 100, segments: vec![(10, vec![1, 2, 3, 4]), (20, vec![9, 9]), (98, vec![7, 7])] };
        let base: Vec<u8> = (0..100).collect();
        let read = |offset: u64, len: usize| {
            let mut b = base[offset as usize..offset as usize + len].to_vec();
            f.apply(offset, &mut b);
            b
        };
        // Whole, then cut at every place inside the first patch.
        assert_eq!(read(8, 8), [8, 9, 1, 2, 3, 4, 14, 15]);
        assert_eq!(read(12, 4), [3, 4, 14, 15]);
        assert_eq!(read(5, 7), [5, 6, 7, 8, 9, 1, 2]);
        assert_eq!(read(11, 2), [2, 3]);
        assert_eq!(read(10, 1), [1]);
        assert_eq!(read(13, 1), [4]);
        assert_eq!(read(14, 6), [14, 15, 16, 17, 18, 19]);
        // A read over several patches, and at the end of the file.
        let all = read(0, 100);
        assert_eq!(&all[8..16], [8, 9, 1, 2, 3, 4, 14, 15]);
        assert_eq!(&all[19..23], [19, 9, 9, 22]);
        assert_eq!(&all[96..], [96, 97, 7, 7]);
        assert_eq!(read(99, 1), [7]);
        assert_eq!(read(30, 20), base[30..50]);
        let mut none: [u8; 0] = [];
        f.apply(10, &mut none);
    }

    #[test]
    fn later_patches_win_and_the_list_round_trips() {
        let flat = flatten([(10, vec![1; 10]), (15, vec![2; 10]), (12, vec![3; 2]), (40, vec![4; 2])]);
        assert_eq!(
            flat,
            [(10, vec![1, 1]), (12, vec![3, 3]), (14, vec![1]), (15, vec![2; 10]), (40, vec![4, 4])]
        );
        let mut merged = vec![0u8; 50];
        for (at, d) in &flat {
            merged[*at as usize..*at as usize + d.len()].copy_from_slice(d);
        }
        let mut want = vec![0u8; 50];
        for (at, d) in [(10, vec![1; 10]), (15, vec![2; 10]), (12, vec![3; 2]), (40, vec![4; 2])] {
            want[at..at + d.len()].copy_from_slice(&d);
        }
        assert_eq!(merged, want);
        let bytes = encode(&[("pack\\a.rpf".into(), FilePatches { size: 50, segments: flat.clone() })]);
        let back = decode(&bytes).unwrap();
        assert_eq!(back["pack\\a.rpf"].segments, flat);
        assert_eq!(back["pack\\a.rpf"].size, 50);
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode(b"nonsense").is_err());
        let past = encode(&[("a".into(), FilePatches { size: 5, segments: vec![(4, vec![0; 3])] })]);
        assert!(decode(&past).is_err());
        assert_eq!(normalize("Pack/Story000/X.RPF").as_deref(), Some("pack\\story000\\x.rpf"));
    }

    #[test]
    fn no_folder_no_replacements() {
        let overlay = Overlay::new(None);
        assert_eq!(overlay.file(&w("C:\\game"), &w("\\data.rpf")), None);
    }
}

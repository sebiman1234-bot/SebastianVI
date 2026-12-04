//! The mod loader: reads the mod folders of `%LOCALAPPDATA%\revictory\mods\<id>\`,
//! checks them against the game's files, finds mods that patch the same bytes,
//! and composes the enabled ones into one overlay folder (`VICTORY_OVERLAY_DIR`).
//!
//! A mod is a folder with a format 1 `mod.json` (same-size patches at fixed
//! offsets, each checked by the SHA-256 of the bytes it replaces; a patch has
//! either `data_base64`, `bit_splices` or `zlib_edits`, as `victory-mods\Build-Overlay.ps1`
//! and `work-space\mkoverlay.py` apply them), or loose same-size files that
//! replace the game's file of the same relative path.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

// ---------------------------------------------------------------- SHA-256

pub(super) struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    n: usize,
    len: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01,
    0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
    0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08,
    0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    pub(super) fn new() -> Self {
        Sha256 {
            h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            buf: [0; 64],
            n: 0,
            len: 0,
        }
    }

    fn block(&mut self, b: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = self.h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (h, v) in self.h.iter_mut().zip(v) {
            *h = h.wrapping_add(v);
        }
    }

    pub(super) fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.n > 0 {
            let take = (64 - self.n).min(data.len());
            self.buf[self.n..self.n + take].copy_from_slice(&data[..take]);
            self.n += take;
            data = &data[take..];
            if self.n == 64 {
                let b = self.buf;
                self.block(&b);
                self.n = 0;
            }
        }
        while data.len() >= 64 {
            self.block(&data[..64]);
            data = &data[64..];
        }
        self.buf[..data.len()].copy_from_slice(data);
        self.n += data.len();
    }

    pub(super) fn hex(mut self) -> String {
        let bits = self.len * 8;
        self.update(&[0x80]);
        while self.n != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_be_bytes());
        self.h.iter().map(|v| format!("{v:08x}")).collect()
    }
}

pub(super) fn sha256_hex(data: &[u8]) -> String {
    let mut s = Sha256::new();
    s.update(data);
    s.hex()
}

// ------------------------------------------------------------ JSON, base64

#[derive(Debug)]
enum J {
    /// `true`, `false`, `null`.
    Word,
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn str(&self) -> Option<&str> {
        if let J::Str(s) = self { Some(s) } else { None }
    }
    fn num(&self) -> Option<u64> {
        match self {
            J::Num(n) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as u64),
            _ => None,
        }
    }
    fn arr(&self) -> Option<&[J]> {
        if let J::Arr(a) = self { Some(a) } else { None }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Result<()> {
        self.ws();
        ensure!(self.b.get(self.i) == Some(&c), "expected '{}' at byte {}", c as char, self.i);
        self.i += 1;
        Ok(())
    }
    fn value(&mut self) -> Result<J> {
        self.ws();
        match *self.b.get(self.i).context("unexpected end")? {
            b'{' => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(J::Obj(o));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.eat(b':')?;
                    o.push((k, self.value()?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(J::Obj(o));
                        }
                        _ => bail!("expected ',' or '}}' at byte {}", self.i),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(J::Arr(a));
                }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(J::Arr(a));
                        }
                        _ => bail!("expected ',' or ']' at byte {}", self.i),
                    }
                }
            }
            b'"' => Ok(J::Str(self.string()?)),
            b't' | b'f' | b'n' => {
                for (word, v) in [("true", J::Word), ("false", J::Word), ("null", J::Word)] {
                    if self.b[self.i..].starts_with(word.as_bytes()) {
                        self.i += word.len();
                        return Ok(v);
                    }
                }
                bail!("bad word at byte {}", self.i)
            }
            _ => {
                let start = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[start..self.i])?;
                Ok(J::Num(t.parse().with_context(|| format!("bad number at byte {start}"))?))
            }
        }
    }
    fn string(&mut self) -> Result<String> {
        ensure!(self.b.get(self.i) == Some(&b'"'), "expected a string at byte {}", self.i);
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i).context("unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return Ok(String::from_utf8(out)?),
                b'\\' => {
                    let e = *self.b.get(self.i).context("unterminated string")?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let hex = |p: &mut Self| -> Result<u32> {
                                let h = std::str::from_utf8(p.b.get(p.i..p.i + 4).context("short \\u")?)?;
                                p.i += 4;
                                Ok(u32::from_str_radix(h, 16)?)
                            };
                            let mut cp = hex(self)?;
                            if (0xd800..0xdc00).contains(&cp) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                cp = 0x10000 + ((cp - 0xd800) << 10) + (hex(self)?.wrapping_sub(0xdc00) & 0x3ff);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            out.extend_from_slice(ch.to_string().as_bytes());
                        }
                        other => out.push(other), // " \ /
                    }
                }
                _ => out.push(c),
            }
        }
    }
}

fn parse_json(bytes: &[u8]) -> Result<J> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut p = Parser { b: bytes, i: 0 };
    let v = p.value()?;
    p.ws();
    ensure!(p.i == bytes.len(), "trailing text at byte {}", p.i);
    Ok(v)
}

fn base64(text: &str) -> Result<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => bail!("bad base64 character"),
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ mods

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Op {
    /// The bytes written at the offset.
    Data(Vec<u8>),
    /// A deflate stream edited bit by bit (`mkoverlay.py`'s second patch kind).
    Splice { stream_bits: usize, adler32: u32, splices: Vec<(usize, usize, String)>, after: Option<String> },
    /// A zlib stream of the game's, inflated, edited as (position, bytes dropped, bytes put), padded
    /// with zeros to `inflated` bytes and deflated again. Only our edits are in the mod, never the
    /// game's bytes. shortcut: the bytes of the result are those of zlib-rs at `level`, so a mod
    /// is made with that level and promises them by `after`; upgrade if a stream needs a stronger deflater.
    Zlib { level: i32, inflated: usize, edits: Vec<(usize, usize, Vec<u8>)>, after: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Patch {
    pub file: String,
    /// The size of the game file the patch was made for.
    pub size: u64,
    pub offset: u64,
    /// Bytes of the file it reads and replaces.
    pub len: u64,
    pub before: String,
    pub op: Op,
}

/// A patch of the mapped title program (`image_patches`): at an RVA, `before`
/// must be there, `data` goes over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ImagePatch {
    pub rva: u32,
    pub before: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Choice {
    pub id: String,
    pub label: String,
    pub patches: Vec<Patch>,
    pub images: Vec<ImagePatch>,
}

/// A setting of a mod: the choice picked adds its patches to the mod's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct OptionDef {
    pub id: String,
    pub label: String,
    pub default: String,
    pub choices: Vec<Choice>,
}

impl OptionDef {
    /// The index of the choice `sel` picks: the default for none or an unknown one.
    pub(super) fn picked(&self, sel: &BTreeMap<String, String>) -> usize {
        let at = |id: &str| self.choices.iter().position(|c| c.id == id);
        sel.get(&self.id).and_then(|c| at(c)).or_else(|| at(&self.default)).unwrap_or(0)
    }
}

/// Values for some of a mod's options in one click.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Preset {
    pub id: String,
    pub label: String,
    pub values: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Mod {
    /// The folder's name.
    pub id: String,
    /// `mod.json`'s "name" (the folder's name for loose files).
    pub name: String,
    pub version: String,
    /// `mod.json`'s "category" (as written; see [`Mod::category_name`]).
    pub category: String,
    pub dir: PathBuf,
    pub patches: Vec<Patch>,
    pub images: Vec<ImagePatch>,
    pub options: Vec<OptionDef>,
    pub presets: Vec<Preset>,
    /// What was picked (flattened mods): `option=choice;...`, for the cache key.
    pub selection: String,
    /// Loose replacement files: relative path and size.
    pub loose: Vec<(String, u64)>,
    /// Why the mod cannot be read.
    pub problem: Option<String>,
    /// blake3 of `mod.json`.
    pub json_hash: String,
    /// `mod.json`'s "env": what a run with the mod on sets (`VICTORY_*` only).
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Status {
    #[default]
    Ok,
    Conflict,
    Mismatch,
    MissingFile,
}

impl Status {
    pub(super) fn label(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Conflict => "CONFLICT",
            Status::Mismatch => "MISMATCH",
            Status::MissingFile => "MISSING FILE",
        }
    }
}

/// The name the title program's image patches go by in the lists of files.
const EXE_IMAGE: &str = "(game exe)";

fn safe_rel(file: &str) -> bool {
    !file.is_empty()
        && !file.starts_with(['/', '\\'])
        && !file.contains(':')
        && file.split(['/', '\\']).all(|part| !part.is_empty() && part != "..")
}

fn parse_patch(p: &J) -> Result<Patch> {
    let file = p.get("file").and_then(J::str).context("a patch has no file")?.replace('\\', "/");
    ensure!(safe_rel(&file), "bad path {file}");
    let num = |k: &str| p.get(k).and_then(J::num).with_context(|| format!("{file}: patch without {k}"));
    let before = p.get("before_sha256").and_then(J::str).with_context(|| format!("{file}: patch without before_sha256"))?;
    let (size, offset) = (num("size")?, num("offset")?);
    let (len, op) = if let Some(data) = p.get("data_base64").and_then(J::str) {
        let data = base64(data)?;
        (data.len() as u64, Op::Data(data))
    } else if let Some(edits) = p.get("zlib_edits").and_then(J::arr) {
        let mut list = Vec::new();
        for e in edits {
            let e = e.arr().filter(|e| e.len() == 3).context("bad zlib_edit")?;
            list.push((e[0].num().context("bad zlib_edit")? as usize, e[1].num().context("bad zlib_edit")? as usize, base64(e[2].str().context("bad zlib_edit")?)?));
        }
        let op = Op::Zlib {
            level: num("zlib_level")? as i32,
            inflated: num("inflated_size")? as usize,
            edits: list,
            after: p.get("after_sha256").and_then(J::str).map(str::to_ascii_lowercase),
        };
        (num("length")?, op)
    } else {
        let mut splices = Vec::new();
        for s in p.get("bit_splices").and_then(J::arr).with_context(|| format!("{file}: patch with none of data_base64, zlib_edits and bit_splices"))? {
            let s = s.arr().filter(|s| s.len() == 3).context("bad bit_splice")?;
            // (Spaces may break the digits up: the repository's policy refuses long runs of them.)
            let bits: String = s[2].str().context("bad bit_splice bits")?.chars().filter(|c| !c.is_whitespace()).collect();
            ensure!(bits.bytes().all(|c| c == b'0' || c == b'1'), "bad bit_splice bits");
            splices.push((s[0].num().context("bad bit_splice")? as usize, s[1].num().context("bad bit_splice")? as usize, bits));
        }
        let op = Op::Splice {
            stream_bits: num("stream_bits")? as usize,
            adler32: num("adler32")? as u32,
            splices,
            after: p.get("after_sha256").and_then(J::str).map(str::to_ascii_lowercase),
        };
        (num("length")?, op)
    };
    ensure!(len > 0 && offset + len <= size, "{file}: patch outside the file");
    Ok(Patch { file, size, offset, len, before: before.to_ascii_lowercase(), op })
}

fn hex(text: &str) -> Result<Vec<u8>> {
    let t: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    ensure!(t.len() % 2 == 0, "odd hex");
    t.chunks(2)
        .map(|p| Ok(u8::from_str_radix(std::str::from_utf8(p)?, 16)?))
        .collect()
}

fn parse_image_patch(p: &J) -> Result<ImagePatch> {
    let rva = p.get("rva").and_then(J::num).and_then(|r| u32::try_from(r).ok()).context("an image patch without rva")?;
    let text = |k: &str| p.get(k).and_then(J::str).map(hex).with_context(|| format!("an image patch without {k}"));
    let (before, data) = (text("before_hex")??, text("data_hex")??);
    ensure!(!data.is_empty() && before.len() == data.len(), "image patch at {rva:#x}: before_hex and data_hex differ in length");
    Ok(ImagePatch { rva, before, data })
}

fn parse_list<T>(j: &J, key: &str, f: fn(&J) -> Result<T>) -> Result<Vec<T>> {
    j.get(key).and_then(J::arr).unwrap_or(&[]).iter().map(f).collect()
}

fn parse_option(o: &J) -> Result<OptionDef> {
    let id = o.get("id").and_then(J::str).filter(|s| !s.is_empty()).context("an option without id")?.to_owned();
    let mut choices = Vec::new();
    for c in o.get("choices").and_then(J::arr).context("an option without choices")? {
        let cid = c.get("id").and_then(J::str).context("a choice without id")?.to_owned();
        choices.push(Choice {
            label: c.get("label").and_then(J::str).unwrap_or(&cid).to_owned(),
            id: cid,
            patches: parse_list(c, "patches", parse_patch)?,
            images: parse_list(c, "image_patches", parse_image_patch)?,
        });
    }
    ensure!(!choices.is_empty(), "option {id} has no choices");
    Ok(OptionDef {
        label: o.get("label").and_then(J::str).unwrap_or(&id).to_owned(),
        default: o.get("default").and_then(J::str).map_or_else(|| choices[0].id.clone(), str::to_owned),
        id,
        choices,
    })
}

fn parse_preset(p: &J) -> Result<Preset> {
    let id = p.get("id").and_then(J::str).context("a preset without id")?.to_owned();
    let values = match p.get("values") {
        Some(J::Obj(o)) => o.iter().filter_map(|(k, v)| Some((k.clone(), v.str()?.to_owned()))).collect(),
        _ => Vec::new(),
    };
    Ok(Preset { label: p.get("label").and_then(J::str).unwrap_or(&id).to_owned(), id, values })
}

/// `"env": {"VICTORY_X": "1"}`: switches of the emulator a mod turns on. Only
/// `VICTORY_` names (a mod must not reach the system's own variables).
fn parse_env(j: &J) -> Result<Vec<(String, String)>> {
    let Some(env) = j.get("env") else { return Ok(Vec::new()) };
    let J::Obj(pairs) = env else { bail!("env is not an object") };
    pairs
        .iter()
        .map(|(k, v)| {
            let ok = k.strip_prefix("VICTORY_").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'));
            ensure!(ok, "env: {k} is not an engine switch");
            let v = v.str().with_context(|| format!("env: {k} is not a string"))?;
            ensure!(!v.contains('\0'), "env: {k} has a NUL");
            Ok((k.clone(), v.to_owned()))
        })
        .collect()
}

/// A format 1 `mod.json` (with options, presets and image patches); unknown fields are left.
fn parse_mod(id: &str, bytes: &[u8]) -> Result<Mod> {
    let j = parse_json(bytes)?;
    ensure!(j.get("format").and_then(J::num) == Some(1), "not a format 1 mod");
    let m = Mod {
        id: id.to_owned(),
        name: j.get("name").and_then(J::str).filter(|n| !n.trim().is_empty()).unwrap_or(id).to_owned(),
        version: j.get("version").and_then(J::str).unwrap_or("").to_owned(),
        category: j.get("category").and_then(J::str).unwrap_or("").to_owned(),
        patches: parse_list(&j, "patches", parse_patch)?,
        images: parse_list(&j, "image_patches", parse_image_patch)?,
        options: parse_list(&j, "options", parse_option)?,
        presets: parse_list(&j, "presets", parse_preset)?,
        env: parse_env(&j)?,
        ..Mod::default()
    };
    ensure!(!(m.patches.is_empty() && m.images.is_empty() && m.options.is_empty() && m.env.is_empty()), "no patches");
    Ok(m)
}

/// The categories of the mod list, in the order shown; a mod of no or another category is "Other".
pub(super) const CATEGORIES: [&str; 8] =
    ["PC Controls", "Cheat Console", "Gameplay", "Police & Wanted", "World & City", "Visuals & Camera", "Vehicles", "Subtitles"];
pub(super) const OTHER: &str = "Other";
/// Entries of the list that are the launcher's own settings, not folders: the PC keys and mouse, the FPS stats.
pub(super) const KEYS: &str = "@pc-keys";
pub(super) const FPS: &str = "@fps";
pub(super) const ICONS: &str = "pc-icons-v3";
pub(super) const MENUS: &str = "pc-menus";

pub(super) fn builtins() -> Vec<Mod> {
    use super::choices::{SENS_STEPS, sens_value};
    let flag = |id: &str, label: &str| OptionDef {
        id: id.into(),
        label: label.into(),
        default: "off".into(),
        choices: ["off", "on"].map(|c| Choice { id: c.into(), label: if c == "on" { "On" } else { "Off" }.into(), ..Choice::default() }).into(),
    };
    let sens = |id: &str, label: &str, default: usize| OptionDef {
        id: id.into(),
        label: label.into(),
        default: format!("{:.2}", sens_value(default)),
        choices: (0..SENS_STEPS).map(|k| Choice { id: format!("{:.2}", sens_value(k)), label: format!("{:.2}", sens_value(k)), ..Choice::default() }).collect(),
    };
    let keys = Mod {
        id: KEYS.into(),
        name: "PC Keys & Mouse (SebastianVI mod)".into(),
        category: CATEGORIES[0].into(),
        options: vec![flag("drive", "Start in drive mode"), sens("mouse", "Mouse sensitivity", 3), sens("ads", "Aiming sensitivity ×", 2), flag("invert", "Invert mouse Y")],
        ..Mod::default()
    };
    let fps = Mod { id: FPS.into(), name: "FPS stats overlay".into(), category: CATEGORIES[5].into(), ..Mod::default() };
    vec![keys, fps]
}

/// What a built-in entry does, for its details.
pub(super) fn builtin_help(id: &str) -> &'static str {
    if id == KEYS {
        "W A S D move, Shift sprint, Space jump, Ctrl crouch, Q cover, E interact, R reload, LMB fire, RMB aim. F enters or leaves a vehicle; B or F4 switches Vehicle/Boat mode (W gas, S brake, A/D steer, Space handbrake, E horn), F5 back on foot. Esc: pause or back in menus. Key system by Belobug."
    } else {
        "FPS, frame time, GPU and memory, with real and AI-generated frames apart. The same switch as F3 in game: what F3 leaves is kept for the next start."
    }
}

impl Mod {
    pub(super) fn builtin(&self) -> bool {
        self.id.starts_with('@')
    }

    pub(super) fn category_name(&self) -> &'static str {
        CATEGORIES.iter().find(|c| c.eq_ignore_ascii_case(self.category.trim())).copied().unwrap_or(OTHER)
    }

    /// The mod with what `sel` picks of its options added to its own patches
    /// (an unknown option or choice is the default): what a run applies.
    pub(super) fn flatten(&self, sel: &BTreeMap<String, String>) -> Mod {
        let mut m = Mod { options: Vec::new(), presets: Vec::new(), ..self.clone() };
        let mut picked = Vec::new();
        for o in &self.options {
            let c = &o.choices[o.picked(sel)];
            m.patches.extend(c.patches.iter().cloned());
            m.images.extend(c.images.iter().cloned());
            picked.push(format!("{}={}", o.id, c.id));
        }
        m.selection = picked.join(";");
        m
    }

    /// Index of the preset the picks of `sel` equal (options it names not at
    /// its value, others at their default, make it another), if any.
    pub(super) fn active_preset(&self, sel: &BTreeMap<String, String>) -> Option<usize> {
        self.presets.iter().position(|p| {
            self.options.iter().all(|o| {
                let want = p.values.iter().find(|(k, _)| *k == o.id).map(|(_, v)| v.as_str()).unwrap_or(&o.default);
                o.choices[o.picked(sel)].id == want
            })
        })
    }

    /// `sel` with the preset `p`'s values (the other options at their default).
    pub(super) fn with_preset(&self, p: usize) -> BTreeMap<String, String> {
        self.options
            .iter()
            .map(|o| (o.id.clone(), self.presets[p].values.iter().find(|(k, _)| *k == o.id).map_or(o.default.clone(), |(_, v)| v.clone())))
            .collect()
    }
}

fn blake_hex(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

fn read_mod(dir: &Path) -> Option<Mod> {
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let mut m = Mod { id: id.clone(), name: id.clone(), dir: dir.to_owned(), ..Mod::default() };
    let json = dir.join("mod.json");
    if json.is_file() {
        match std::fs::read(&json).map_err(anyhow::Error::from).and_then(|b| {
            m.json_hash = blake_hex(&b);
            parse_mod(&id, &b)
        }) {
            Ok(parsed) => m = Mod { dir: m.dir, json_hash: m.json_hash, ..parsed },
            Err(e) => m.problem = Some(format!("mod.json: {e:#}")),
        }
        return Some(m);
    }
    for e in walkdir::WalkDir::new(dir).sort_by_file_name().into_iter().flatten().filter(|e| e.file_type().is_file()) {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".bak") || name.ends_with(".partial") || name.ends_with(".v2.bak") {
            continue;
        }
        let rel = e.path().strip_prefix(dir).ok()?.to_string_lossy().replace('\\', "/");
        m.loose.push((rel, e.metadata().ok()?.len()));
    }
    (!m.loose.is_empty()).then_some(m)
}

/// Every mod folder of `root` (those starting with a dot are ours), by name.
pub(super) fn scan(root: &Path) -> Vec<Mod> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    dirs.sort_by_key(|d| d.file_name().map(|n| n.to_ascii_lowercase()));
    dirs.iter().filter_map(|d| read_mod(d)).collect()
}

/// The mods the program carries (`apps/darner/mods`): patches made of our edits only, which are
/// rebuilt against the user's own game files, so nothing of the game is in them.
const SHIPPED: [(&str, &str); 4] = [
    ("pc-icons-v3", include_str!("../../mods/pc-icons-v3/mod.json")),
    ("pc-menus", include_str!("../../mods/pc-menus/mod.json")),
    ("console-mod", include_str!("../../mods/console-mod/mod.json")),
    ("pc-graphics-menu", include_str!("../../mods/pc-graphics-menu/mod.json")),
];

/// Writes the shipped mods into `root` where their folder is missing (one already there, the
/// user's own copy or edit, stays). Best effort: a mod that is not written is just not listed.
pub(super) fn install_shipped(root: &Path) {
    for (id, json) in SHIPPED {
        let dir = root.join(id);
        if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join("mod.json"), json);
        }
    }
}

/// `mods` in the saved load order; new ones go last.
pub(super) fn in_order(mut mods: Vec<Mod>, saved: &[String]) -> Vec<Mod> {
    mods.sort_by_key(|m| saved.iter().position(|s| *s == m.id).unwrap_or(usize::MAX));
    mods
}

impl Mod {
    /// Per file: patches (or 1 for a loose file) and bytes covered.
    pub(super) fn files(&self) -> BTreeMap<String, (usize, u64)> {
        let mut out: BTreeMap<String, (usize, u64)> = BTreeMap::new();
        for p in &self.patches {
            let e = out.entry(p.file.clone()).or_default();
            *e = (e.0 + 1, e.1 + p.len);
        }
        for (f, size) in &self.loose {
            out.insert(f.clone(), (1, *size));
        }
        if !self.images.is_empty() {
            out.insert(EXE_IMAGE.to_owned(), (self.images.len(), self.images.iter().map(|i| i.data.len() as u64).sum()));
        }
        out
    }

    /// `(file, start, end, whole file)` of what the mod writes.
    fn spans(&self) -> Vec<(&str, u64, u64, bool)> {
        let mut v: Vec<_> = self.patches.iter().map(|p| (p.file.as_str(), p.offset, p.offset + p.len, false)).collect();
        v.extend(self.loose.iter().map(|(f, _)| (f.as_str(), 0, u64::MAX, true)));
        v.extend(self.images.iter().map(|i| (EXE_IMAGE, u64::from(i.rva), u64::from(i.rva) + i.data.len() as u64, false)));
        v
    }
}

fn read_range(path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
    let mut f = File::open(path).with_context(|| format!("{} could not be opened", path.display()))?;
    f.seek(SeekFrom::Start(offset))?;
    let mut b = vec![0; len as usize];
    f.read_exact(&mut b).with_context(|| format!("{} ends before {}", path.display(), offset + len))?;
    Ok(b)
}

/// The mod against the game's files, whatever the other mods: `Ok`,
/// `Mismatch` or `MissingFile`, and what is wrong.
pub(super) fn check_own(m: &Mod, game: &Path) -> (Status, Vec<String>) {
    if let Some(p) = &m.problem {
        return (Status::Mismatch, vec![p.clone()]);
    }
    if !game.is_dir() {
        return (Status::MissingFile, vec!["The game folder is not known yet (choose the game first).".into()]);
    }
    let (mut missing, mut bad) = (Vec::new(), Vec::new());
    let size_of = |f: &str| std::fs::metadata(game.join(f)).ok().filter(|m| m.is_file()).map(|m| m.len());
    for p in &m.patches {
        let Some(size) = size_of(&p.file) else {
            let note = format!("{} is not in the game folder.", p.file);
            if !missing.contains(&note) {
                missing.push(note);
            }
            continue;
        };
        if size != p.size {
            bad.push(format!("{} is {size} bytes; the mod was made for {}.", p.file, p.size));
        } else if p.offset + p.len > size {
            bad.push(format!("A patch of {} reaches past its end.", p.file));
        } else if read_range(&game.join(&p.file), p.offset, p.len).map(|b| sha256_hex(&b)) .map_or(true, |h| h != p.before) {
            bad.push(format!("{} differs from the version the mod was made for (offset {}).", p.file, p.offset));
        }
    }
    for (f, size) in &m.loose {
        match size_of(f) {
            None => missing.push(format!("{f} is not in the game folder.")),
            Some(s) if s != *size => bad.push(format!("{f} is {s} bytes in the game; the replacement has {size}.")),
            Some(_) => {}
        }
    }
    let mut spans = m.spans();
    spans.sort();
    if spans.windows(2).any(|w| w[0].0 == w[1].0 && w[1].1 < w[0].2) {
        bad.push("Its own patches overlap.".into());
    }
    let status = if !missing.is_empty() {
        Status::MissingFile
    } else if !bad.is_empty() {
        Status::Mismatch
    } else {
        Status::Ok
    };
    missing.extend(bad);
    (status, missing)
}

/// For each of `list` (load number from 1, mod; in load order, the enabled
/// ones): what it conflicts with. Of two mods the later in load order wins.
pub(super) fn conflicts(list: &[(usize, &Mod)]) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new(); list.len()];
    let spans: Vec<_> = list.iter().map(|(_, m)| m.spans()).collect();
    for a in 0..list.len() {
        for b in a + 1..list.len() {
            // (overlapping bytes, a whole file was replaced) per file
            let mut files: BTreeMap<&str, (u64, bool, bool)> = BTreeMap::new();
            for &(fa, sa, ea, wa) in &spans[a] {
                for &(fb, sb, eb, wb) in &spans[b] {
                    if fa == fb && sa < eb && sb < ea {
                        let e = files.entry(fa).or_default();
                        e.0 = e.0.saturating_add(ea.min(eb) - sa.max(sb));
                        e.1 |= wa || wb;
                        e.2 |= wa && wb;
                    }
                }
            }
            let ((la, ma), (lb, mb)) = (list[a], list[b]);
            for (file, (bytes, whole, both)) in files {
                let what = if both {
                    "both replace the whole file".to_owned()
                } else if whole {
                    "one replaces the whole file, the other patches it".to_owned()
                } else {
                    format!("{bytes} overlapping bytes")
                };
                out[a].push(format!("Conflicts with {} (#{lb}) on {file}: {what}. {} is higher in load order and wins.", mb.name, mb.name));
                out[b].push(format!("Conflicts with {} (#{la}) on {file}: {what}. This mod is higher in load order and wins.", ma.name));
            }
        }
    }
    out
}

/// The bytes a patch writes at its offset, given the `len` bytes of the
/// game's file there.
pub(super) fn apply(p: &Patch, original: &[u8]) -> Result<Vec<u8>> {
    match &p.op {
        Op::Data(d) => Ok(d.clone()),
        Op::Splice { stream_bits, adler32, splices, after } => {
            let mut bits: Vec<u8> = original.iter().flat_map(|b| (0..8).map(move |i| b >> i & 1)).collect();
            let mut order: Vec<&(usize, usize, String)> = splices.iter().collect();
            order.sort_by(|a, b| b.cmp(a));
            for (pos, n, s) in order {
                let start = (*pos).min(bits.len());
                let end = (pos + n).min(bits.len());
                bits.splice(start..end, s.bytes().map(|c| c - b'0'));
            }
            bits.truncate(*stream_bits);
            while bits.len() % 8 != 0 {
                bits.push(0);
            }
            let mut out: Vec<u8> = bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |a, (i, b)| a | b << i)).collect();
            out.extend_from_slice(&adler32.to_be_bytes());
            ensure!(out.len() as u64 <= p.len, "{}: the edited stream is longer than its place", p.file);
            out.resize(p.len as usize, 0);
            if let Some(after) = after {
                ensure!(sha256_hex(&out) == *after, "{}: the edited stream is not the one the mod promises", p.file);
            }
            Ok(out)
        }
        Op::Zlib { level, inflated, edits, after } => {
            let mut raw = vec![0u8; *inflated];
            let (got, rc) = zlib_rs::decompress_slice(&mut raw, original, zlib_rs::InflateConfig::default());
            ensure!(rc == zlib_rs::ReturnCode::Ok && got.len() == *inflated, "{}: the game's stream is not the one the mod was made for", p.file);
            let mut order: Vec<&(usize, usize, Vec<u8>)> = edits.iter().collect();
            order.sort_by(|a, b| b.0.cmp(&a.0));
            for (pos, n, data) in order {
                ensure!(pos + n <= raw.len(), "{}: an edit is outside the stream", p.file);
                raw.splice(*pos..pos + n, data.iter().copied());
            }
            ensure!(raw.len() <= *inflated, "{}: the edited stream is longer than the original", p.file);
            raw.resize(*inflated, 0);
            let mut packed = vec![0u8; zlib_rs::compress_bound(raw.len())];
            let (packed, rc) = zlib_rs::compress_slice(&mut packed, &raw, zlib_rs::DeflateConfig::new(*level));
            ensure!(rc == zlib_rs::ReturnCode::Ok && packed.len() as u64 <= p.len, "{}: the edited stream does not fit its place", p.file);
            let mut out = packed.to_vec();
            out.resize(p.len as usize, 0);
            if let Some(after) = after {
                ensure!(sha256_hex(&out) == *after, "{}: the edited stream is not the one the mod promises", p.file);
            }
            Ok(out)
        }
    }
}

enum Step<'a> {
    /// A loose file replaces the whole.
    Replace(PathBuf),
    Patch(&'a Patch),
}

fn mtime_nanos(path: &Path) -> u128 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// What a run gets of the mods.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Composed {
    /// `DARNER_OVERLAY_DIR`: loose replacement files.
    pub overlay_dir: Option<PathBuf>,
    /// `DARNER_MOD_PATCHES`: the patches put over the title's reads.
    pub patches: Option<PathBuf>,
    /// `DARNER_IMAGE_PATCHES`: patches of the title program's image.
    pub images: Option<PathBuf>,
    /// The enabled mods' "env", in load order (the first of a name stands).
    pub env: Vec<(String, String)>,
}

/// Makes what the enabled `mods` (in load order, later wins) need in `out`:
///
/// * `patches.bin`: the patches of every file, flattened so that where two
///   overlap the later mod's bytes stand. The title puts them over what it
///   reads from the real game file, so a 20 GB package file is not copied;
/// * `files\`: the loose replacement files (hard links to the mod's, or
///   copies), which the title opens in place of the game's. A loose file
///   replaces the whole file, so the patches of mods earlier in the order are
///   left out.
///
/// The mods are checked against the game's files (size, SHA-256 of the
/// bytes patched) every time; the building is done once per change of the
/// set, its `.key` being the hash of the mods' contents and the files' sizes
/// and times.
pub(super) fn compose(mods: &[&Mod], game: &Path, out: &Path, say: &dyn Fn(&str)) -> Result<Composed> {
    let mut plan: BTreeMap<&str, Vec<Step>> = BTreeMap::new();
    for m in mods {
        let (status, why) = check_own(m, game);
        ensure!(status == Status::Ok, "Mod \"{}\" cannot be used ({}): {}", m.name, status.label(), why.join(" "));
        for p in &m.patches {
            plan.entry(&p.file).or_default().push(Step::Patch(p));
        }
        for (f, _) in &m.loose {
            let steps = plan.entry(f).or_default();
            steps.clear();
            steps.push(Step::Replace(m.dir.join(f)));
        }
    }
    let composed = Composed {
        overlay_dir: plan.values().any(|s| matches!(s.first(), Some(Step::Replace(_)))).then(|| out.join("files")),
        patches: plan.values().any(|s| s.iter().any(|s| matches!(s, Step::Patch(_)))).then(|| out.join("patches.bin")),
        images: mods.iter().any(|m| !m.images.is_empty()).then(|| out.join("image_patches.txt")),
        env: mods.iter().flat_map(|m| m.env.iter().cloned()).collect(),
    };
    let key_file = out.join(".key");
    if plan.is_empty() && composed.images.is_none() {
        let _ = std::fs::remove_file(&key_file);
        return Ok(composed);
    }
    let mut key = blake3::Hasher::new();
    key.update(b"revictory-mods-3");
    for (file, steps) in &plan {
        let g = game.join(file);
        key.update(format!("|{file}|{}|{}", std::fs::metadata(&g)?.len(), mtime_nanos(&g)).as_bytes());
        if let Some(Step::Replace(path)) = steps.first() {
            key.update(format!("|loose|{}|{}", std::fs::metadata(path)?.len(), mtime_nanos(path)).as_bytes());
        }
    }
    for m in mods {
        key.update(format!("|mod|{}|{}|{}", m.id, m.json_hash, m.selection).as_bytes());
    }
    let key = key.finalize().to_hex().to_string();
    let present = |p: &Option<PathBuf>| p.as_ref().is_none_or(|p| p.exists());
    if std::fs::read_to_string(&key_file).is_ok_and(|k| k.trim() == key) && present(&composed.overlay_dir) && present(&composed.patches) && present(&composed.images) {
        say("Mods are up to date.");
        return Ok(composed);
    }
    let _ = std::fs::remove_file(&key_file);
    std::fs::create_dir_all(out)?;
    let _ = std::fs::remove_dir_all(out.join("files"));
    let _ = std::fs::remove_file(out.join("patches.bin"));
    let _ = std::fs::remove_file(out.join("image_patches.txt"));
    // The patches of every file.
    let mut lists = Vec::new();
    for (n, (file, steps)) in plan.iter().enumerate() {
        say(&format!("Preparing the mods: {file} ({}/{}) ...", n + 1, plan.len()));
        let original = game.join(file);
        let mut patches = Vec::new();
        for step in steps {
            if let Step::Patch(p) = step {
                patches.push((p.offset, apply(p, &read_range(&original, p.offset, p.len)?)?));
            }
        }
        if !patches.is_empty() {
            let size = std::fs::metadata(&original)?.len();
            let name = darner_hle::modules::file_overlay::normalize(file).with_context(|| format!("bad path {file}"))?;
            lists.push((name, darner_hle::modules::file_overlay::FilePatches { size, segments: darner_hle::modules::file_overlay::flatten(patches) }));
        }
        if let Some(Step::Replace(path)) = steps.first() {
            let target = out.join("files").join(file);
            std::fs::create_dir_all(target.parent().unwrap_or(out))?;
            if std::fs::hard_link(path, &target).is_err() {
                std::fs::copy(path, &target).with_context(|| format!("{} could not be copied", path.display()))?;
            }
        }
    }
    if let Some(path) = &composed.patches {
        let partial = path.with_extension("partial");
        std::fs::write(&partial, darner_hle::modules::file_overlay::encode(&lists))?;
        std::fs::rename(&partial, path)?;
    }
    if let Some(path) = &composed.images {
        let all: Vec<&ImagePatch> = mods.iter().flat_map(|m| &m.images).collect();
        std::fs::write(path, encode_images(&all))?;
    }
    std::fs::write(&key_file, &key)?;
    Ok(composed)
}

/// The list as the lines `rva before_hex data_hex`, in load order.
fn encode_images(list: &[&ImagePatch]) -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    list.iter().map(|i| format!("{:x} {} {}
", i.rva, hex(&i.before), hex(&i.data))).collect()
}

fn decode_images(text: &str) -> Result<Vec<ImagePatch>> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let [rva, before, data] = l.split_whitespace().collect::<Vec<_>>()[..] else { bail!("bad image patch line: {l}") };
            let (before, data) = (hex(before)?, hex(data)?);
            ensure!(before.len() == data.len() && !data.is_empty(), "bad image patch line: {l}");
            Ok(ImagePatch { rva: u32::from_str_radix(rva, 16)?, before, data })
        })
        .collect()
}

/// Puts `list` over an image's `bytes` (`offset_of` gives where an RVA is).
/// Every `before` must be what the image has (before any of the patches),
/// else nothing is changed and the error says which.
pub(super) fn apply_images(list: &[ImagePatch], bytes: &mut [u8], offset_of: impl Fn(u32) -> Option<usize>) -> Result<()> {
    let mut spots = Vec::new();
    for i in list {
        let at = offset_of(i.rva).filter(|o| o + i.data.len() <= bytes.len());
        let at = at.with_context(|| format!("image patch at RVA {:#x}: outside the image", i.rva))?;
        ensure!(
            bytes[at..at + i.data.len()] == i.before[..],
            "image patch at RVA {:#x}: the game's bytes are not those the mod was made for (another version of the title?)",
            i.rva
        );
        spots.push(at);
    }
    for (i, at) in list.iter().zip(spots) {
        bytes[at..at + i.data.len()].copy_from_slice(&i.data);
    }
    Ok(())
}

/// `DARNER_IMAGE_PATCHES`: the mods' patches of the title program, put over
/// the prepared image before it is mapped.
pub(super) fn apply_image_patches(image: &mut darner_loader::PreparedImage) -> Result<()> {
    let Some(path) = std::env::var_os("DARNER_IMAGE_PATCHES") else { return Ok(()) };
    let text = std::fs::read_to_string(&path).with_context(|| format!("{} could not be read", Path::new(&path).display()))?;
    let list = decode_images(&text)?;
    apply_images(&list, &mut image.bytes, |rva| image.info.rva_to_file_offset(rva).map(|o| o as usize))?;
    tracing::info!(patches = list.len(), "mod image patches applied");
    Ok(())
}

/// What a run needs: the enabled mods composed into `<mods>\.active`.
pub(super) fn prepare(order: &[String], on: &[String], opts: &BTreeMap<String, String>, game: &Path, say: &dyn Fn(&str)) -> Result<Composed> {
    let root = super::home()?.join("mods");
    let mods: Vec<Mod> = in_order(scan(&root), order)
        .into_iter()
        .filter(|m| on.contains(&m.id))
        .map(|m| {
            let picks = m.options.iter().filter_map(|o| Some((o.id.clone(), opts.get(&format!("{}.{}", m.id, o.id))?.clone()))).collect();
            m.flatten(&picks)
        })
        .collect();
    let refs: Vec<&Mod> = mods.iter().collect();
    compose(&refs, game, &root.join(".active"), say)
}

/// The window's view of the folder: the mods in load order, how each stands.
#[derive(Default)]
pub(super) struct ModList {
    /// The mods as flattened with their picks (what a run applies).
    pub mods: Vec<Mod>,
    /// The mods as read, with their options and presets.
    pub raw: Vec<Mod>,
    /// Per mod: the picks, option to choice.
    pub chosen: Vec<BTreeMap<String, String>>,
    /// Per mod: how it stands against the game alone, and what is wrong.
    pub own: Vec<(Status, Vec<String>)>,
    /// Per mod: its conflicts with the other enabled ones.
    pub conflicts: Vec<Vec<String>>,
    pub enabled: Vec<bool>,
    pub sel: Option<usize>,
    /// The details of a mod are shown (not a built-in row's).
    pub focus: bool,
    pub scroll: usize,
    /// Hovered row and whether over its checkbox / arrows.
    pub hot: Option<(usize, Part)>,
    /// The game's folder.
    pub game: PathBuf,
    /// Categories shown folded, and the one the list is limited to.
    pub collapsed: std::collections::BTreeSet<&'static str>,
    pub filter: Option<&'static str>,
}

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Header { cat: &'static str, on: usize, total: usize, collapsed: bool },
    Item(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Part {
    Row,
    Check,
    Up,
    Down,
}

/// `launcher.txt`'s `mod_opts`: `<mod>.<option>=<choice>;...`.
pub(super) fn parse_opts(text: &str) -> BTreeMap<String, String> {
    text.split(';').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect()
}

pub(super) fn opts_text(opts: &BTreeMap<String, String>) -> String {
    opts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";")
}

impl ModList {
    /// The mods of `raw` in this order, `on` of them enabled, with the picks in `opts` (`<mod>.<option>`).
    pub(super) fn from_raw(raw: Vec<Mod>, on: &[String], opts: &BTreeMap<String, String>, game_exe: &str) -> ModList {
        let game = Path::new(game_exe).parent().unwrap_or(Path::new("")).to_owned();
        let chosen: Vec<BTreeMap<String, String>> = raw
            .iter()
            .map(|m| m.options.iter().filter_map(|o| Some((o.id.clone(), opts.get(&format!("{}.{}", m.id, o.id))?.clone()))).collect())
            .collect();
        let mods: Vec<Mod> = raw.iter().zip(&chosen).map(|(m, c)| m.flatten(c)).collect();
        let own = mods.iter().map(|m| if m.builtin() { (Status::Ok, Vec::new()) } else { check_own(m, &game) }).collect();
        let enabled = raw.iter().map(|m| on.contains(&m.id)).collect();
        let mut l = ModList { mods, raw, chosen, own, enabled, game, ..ModList::default() };
        l.sel = (!l.mods.is_empty()).then_some(0);
        l.focus = l.sel.is_some();
        l.recheck();
        l
    }

    pub(super) fn load(order: &[String], on: &[String], opts: &BTreeMap<String, String>, game_exe: &str) -> ModList {
        let raw = super::home()
            .map(|h| {
                install_shipped(&h.join("mods"));
                in_order(scan(&h.join("mods")), order)
            })
            .unwrap_or_default();
        ModList::from_raw([builtins(), raw].concat(), on, opts, game_exe)
    }

    pub(super) fn recheck(&mut self) {
        let list: Vec<(usize, &Mod)> =
            self.mods.iter().enumerate().filter(|(i, m)| self.enabled[*i] && !m.builtin()).map(|(i, m)| (self.load_no(i), m)).collect();
        let found = conflicts(&list);
        let mut all = vec![Vec::new(); self.mods.len()];
        for (((_, m), c), slot) in list.iter().zip(found).zip(0..) {
            let at = self.mods.iter().position(|x| x.id == m.id).unwrap_or(slot);
            all[at] = c;
        }
        self.conflicts = all;
    }

    /// What the row shows.
    pub(super) fn status(&self, i: usize) -> Status {
        match self.own[i].0 {
            Status::Ok if !self.conflicts[i].is_empty() => Status::Conflict,
            s => s,
        }
    }

    pub(super) fn toggle(&mut self, i: usize) {
        self.enabled[i] = !self.enabled[i];
        self.recheck();
    }

    /// Mod `i` with the picks `chosen`: flattened and checked again.
    pub(super) fn pick(&mut self, i: usize, chosen: BTreeMap<String, String>) {
        self.mods[i] = self.raw[i].flatten(&chosen);
        if !self.mods[i].builtin() {
            self.own[i] = check_own(&self.mods[i], &self.game);
        }
        self.chosen[i] = chosen;
        self.recheck();
    }

    /// Option `o` of mod `i` stepped to choice `c`.
    pub(super) fn set_choice(&mut self, i: usize, o: usize, c: usize) {
        let opt = &self.raw[i].options[o];
        let mut chosen = self.chosen[i].clone();
        chosen.insert(opt.id.clone(), opt.choices[c.min(opt.choices.len() - 1)].id.clone());
        self.pick(i, chosen);
    }

    /// The choice index of every option of mod `i`.
    pub(super) fn picked(&self, i: usize) -> Vec<usize> {
        self.raw[i].options.iter().map(|o| o.picked(&self.chosen[i])).collect()
    }

    /// The place of mod `i` among the mods of folders (from 1).
    pub(super) fn load_no(&self, i: usize) -> usize {
        self.mods[..=i].iter().filter(|m| !m.builtin()).count()
    }

    /// Moves mod `i` past the next mod of its category (`up`: before the
    /// previous): the load order stays one for all the mods.
    pub(super) fn neighbour(&self, i: usize, up: bool) -> Option<usize> {
        if self.mods[i].builtin() {
            return None;
        }
        let cat = self.mods[i].category_name();
        let same = |k: &usize| !self.mods[*k].builtin() && self.mods[*k].category_name() == cat;
        if up { (0..i).rev().find(same) } else { (i + 1..self.mods.len()).find(same) }
    }

    pub(super) fn shift(&mut self, i: usize, up: bool) -> Option<usize> {
        let j = self.neighbour(i, up)?;
        fn mv<T>(v: &mut Vec<T>, from: usize, to: usize) {
            let x = v.remove(from);
            v.insert(to, x);
        }
        mv(&mut self.mods, i, j);
        mv(&mut self.raw, i, j);
        mv(&mut self.chosen, i, j);
        mv(&mut self.own, i, j);
        mv(&mut self.enabled, i, j);
        self.sel = Some(j);
        self.recheck();
        Some(j)
    }

    /// The categories that have a mod, in order.
    pub(super) fn categories(&self) -> Vec<&'static str> {
        CATEGORIES.iter().copied().chain([OTHER]).filter(|c| self.mods.iter().any(|m| m.category_name() == *c)).collect()
    }

    /// What the list shows: each category (the one `filter` names, or all) with its mods unless folded.
    pub(super) fn view(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for cat in self.categories().into_iter().filter(|c| self.filter.is_none_or(|f| f == *c)) {
            let items: Vec<usize> = (0..self.mods.len()).filter(|&i| self.mods[i].category_name() == cat).collect();
            let on = items.iter().filter(|&&i| self.enabled[i]).count();
            let collapsed = self.collapsed.contains(cat);
            rows.push(Row::Header { cat, on, total: items.len(), collapsed });
            if !collapsed {
                rows.extend(items.into_iter().map(Row::Item));
            }
        }
        rows
    }

    /// The PC Controls bundle: the keys, the icons and the menus on.
    pub(super) fn enable_pc_controls(&mut self) {
        for (i, m) in self.mods.iter().enumerate() {
            if [KEYS, ICONS, MENUS].contains(&m.id.as_str()) {
                self.enabled[i] = true;
            }
        }
        self.recheck();
    }

    /// The built-in entries as the launcher's settings have them.
    pub(super) fn adopt(&mut self, c: &super::choices::Choices) {
        use super::choices::sens_value;
        let flag = |b: bool| if b { "on" } else { "off" }.to_owned();
        for i in 0..self.mods.len() {
            match self.mods[i].id.as_str() {
                KEYS => {
                    self.enabled[i] = c.pc_keys;
                    let picks = [("drive", flag(c.drive_start)), ("mouse", format!("{:.2}", sens_value(c.mouse_sens))), ("ads", format!("{:.2}", sens_value(c.ads_sens))), ("invert", flag(c.invert_y))];
                    self.pick(i, picks.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
                }
                FPS => self.enabled[i] = c.fps_hud,
                _ => {}
            }
        }
        self.recheck();
    }

    /// The settings as the built-in entries have them.
    pub(super) fn export(&self, c: &mut super::choices::Choices) {
        for (i, m) in self.raw.iter().enumerate() {
            match m.id.as_str() {
                KEYS => {
                    let at = |o: usize| m.options[o].picked(&self.chosen[i]);
                    (c.pc_keys, c.drive_start, c.mouse_sens, c.ads_sens, c.invert_y) = (self.enabled[i], at(0) == 1, at(1), at(2), at(3) == 1);
                }
                FPS => c.fps_hud = self.enabled[i],
                _ => {}
            }
        }
    }

    pub(super) fn pc_controls_on(&self) -> bool {
        [KEYS, ICONS, MENUS].iter().all(|id| self.mods.iter().position(|m| m.id == *id).is_some_and(|i| self.enabled[i]))
    }

    pub(super) fn order(&self) -> Vec<String> {
        self.mods.iter().filter(|m| !m.builtin()).map(|m| m.id.clone()).collect()
    }

    pub(super) fn on(&self) -> Vec<String> {
        self.mods.iter().zip(&self.enabled).filter(|(m, on)| **on && !m.builtin()).map(|(m, _)| m.id.clone()).collect()
    }

    /// The picks as `<mod>.<option>` to choice (those not at the default).
    pub(super) fn opts(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (m, chosen) in self.raw.iter().zip(&self.chosen).filter(|(m, _)| !m.builtin()) {
            for o in &m.options {
                let c = &o.choices[o.picked(chosen)].id;
                if *c != o.default {
                    out.insert(format!("{}.{}", m.id, o.id), c.clone());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch_json(file: &str, size: u64, offset: u64, before: &str, data: &str) -> String {
        format!(r#"{{"file":"{file}","size":{size},"offset":{offset},"before_sha256":"{before}","data_base64":"{data}"}}"#)
    }

    fn write_mod(root: &Path, id: &str, name: &str, patches: &[String]) {
        std::fs::create_dir_all(root.join(id)).unwrap();
        let json = format!(r#"{{"format":1,"id":"{id}","name":"{name}","version":"1.0","patches":[{}]}}"#, patches.join(","));
        std::fs::write(root.join(id).join("mod.json"), json).unwrap();
    }

    /// A game folder with `data.rpf` of 0..64 and the mods folder beside it.
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (game, mods) = (t.path().join("game"), t.path().join("mods"));
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("data.rpf"), (0..64u8).collect::<Vec<_>>()).unwrap();
        (t, game, mods)
    }

    fn before(offset: usize, len: usize) -> String {
        sha256_hex(&(0..64u8).collect::<Vec<_>>()[offset..offset + len])
    }

    #[test]
    fn sha256_and_base64_and_json() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
        assert_eq!(base64("AQID").unwrap(), [1, 2, 3]);
        assert_eq!(base64("AQI=").unwrap(), [1, 2]);
        let j = parse_json(b"\xef\xbb\xbf{\"a\": [1, 2.5e1, \"x\\u00e9\\\"\"], \"b\": null}").unwrap();
        assert_eq!(j.get("a").unwrap().arr().unwrap()[1].num(), Some(25));
        assert_eq!(j.get("a").unwrap().arr().unwrap()[2].str(), Some("x\u{e9}\""));
        assert!(parse_json(b"{\"a\": }").is_err());
    }

    #[test]
    fn names_come_from_mod_json_and_loose_files_are_found() {
        let (_t, _game, mods) = setup();
        write_mod(&mods, "subs", "Subtitles (non-supported game)", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        std::fs::create_dir_all(mods.join("loose")).unwrap();
        std::fs::write(mods.join("loose").join("data.rpf"), [0u8; 64]).unwrap();
        std::fs::write(mods.join("loose").join("data.rpf.v2.bak"), [0u8; 64]).unwrap();
        std::fs::create_dir_all(mods.join(".active")).unwrap();
        std::fs::create_dir_all(mods.join("bad")).unwrap();
        std::fs::write(mods.join("bad").join("mod.json"), "{").unwrap();
        let found = scan(&mods);
        assert_eq!(found.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["bad", "loose", "subs"]);
        assert_eq!(found[2].name, "Subtitles (non-supported game)");
        assert_eq!(found[1].loose, [("data.rpf".to_owned(), 64)]);
        assert!(found[0].problem.is_some());
        let order = in_order(found, &["subs".into(), "bad".into()]);
        assert_eq!(order.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["subs", "bad", "loose"]);
    }

    #[test]
    fn status_of_a_mod_against_the_game() {
        let (_t, game, mods) = setup();
        write_mod(&mods, "good", "Good", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        write_mod(&mods, "wrong", "Wrong", &[patch_json("data.rpf", 64, 4, &before(5, 3), "AQID")]);
        write_mod(&mods, "short", "Short", &[patch_json("data.rpf", 99, 4, &before(4, 3), "AQID")]);
        write_mod(&mods, "gone", "Gone", &[patch_json("other.bin", 64, 4, &before(4, 3), "AQID")]);
        let by = |id: &str| check_own(scan(&mods).iter().find(|m| m.id == id).unwrap(), &game).0;
        assert_eq!(by("good"), Status::Ok);
        assert_eq!(by("wrong"), Status::Mismatch);
        assert_eq!(by("short"), Status::Mismatch);
        assert_eq!(by("gone"), Status::MissingFile);
    }

    #[test]
    fn overlapping_enabled_mods_conflict_and_the_later_wins() {
        let (_t, _game, mods) = setup();
        write_mod(&mods, "a", "Alpha", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        write_mod(&mods, "b", "Beta", &[patch_json("data.rpf", 64, 6, &before(6, 3), "BAUG")]);
        write_mod(&mods, "c", "Gamma", &[patch_json("data.rpf", 64, 7, &before(7, 3), "BAUG")]);
        std::fs::create_dir_all(mods.join("d")).unwrap();
        std::fs::write(mods.join("d").join("data.rpf"), [0u8; 64]).unwrap();
        let all = scan(&mods);
        let [a, b, c, d] = [&all[0], &all[1], &all[2], &all[3]];
        // Alpha [4,7) and Beta [6,9) overlap by 1 byte; Gamma [7,10) touches neither Alpha nor...
        let found = conflicts(&[(1, a), (2, b), (3, c)]);
        assert_eq!(found[0].len(), 1);
        assert!(found[0][0].contains("Beta (#2)") && found[0][0].contains("1 overlapping bytes") && found[0][0].contains("Beta is higher"));
        assert!(found[1].iter().any(|t| t.contains("Alpha (#1)") && t.contains("This mod is higher")));
        assert!(found[1].iter().any(|t| t.contains("Gamma (#3)")), "Beta [6,9) and Gamma [7,10) overlap");
        assert_eq!(found[2].len(), 1);
        // Disjoint patches do not conflict; a whole-file replacement conflicts with any patch of the file.
        assert!(conflicts(&[(1, a), (2, c)]).iter().all(Vec::is_empty));
        let whole = conflicts(&[(1, a), (2, d)]);
        assert!(whole[0][0].contains("replaces the whole file"));
        let both = conflicts(&[(1, d), (2, d)]);
        assert!(both[1][0].contains("both replace the whole file"));
    }

    #[test]
    fn splice_patch_applies_as_the_script_does() {
        // 0xFF 0x00 is 11111111 00000000 (low bit first); 3 bits at 2 become 000.
        let p = Patch {
            file: "f".into(),
            size: 99,
            offset: 0,
            len: 8,
            before: String::new(),
            op: Op::Splice { stream_bits: 12, adler32: 0x01020304, splices: vec![(2, 3, "000".into())], after: None },
        };
        assert_eq!(apply(&p, &[0xFF, 0x00, 9, 9, 9, 9, 9, 9]).unwrap(), [0xE3, 0x00, 1, 2, 3, 4, 0, 0]);
        let Op::Splice { stream_bits, adler32, splices, .. } = p.op.clone() else { unreachable!() };
        let wrong = Patch { op: Op::Splice { stream_bits, adler32, splices, after: Some("00".into()) }, ..p.clone() };
        assert!(apply(&wrong, &[0xFF; 8]).is_err());
        let short = Patch { len: 5, ..p };
        assert!(apply(&short, &[0xFF; 5]).is_err());
    }

    #[test]
    fn zlib_patch_edits_the_inflated_stream_and_fits_its_place() {
        let deflate = |raw: &[u8], level: i32| {
            let mut p = vec![0u8; zlib_rs::compress_bound(raw.len())];
            let (out, _) = zlib_rs::compress_slice(&mut p, raw, zlib_rs::DeflateConfig::new(level));
            out.to_vec()
        };
        let mut place = deflate(b"hello wonderful world, hello world", 9);
        let len = place.len() + 8;
        place.resize(len, 0);
        let p = Patch {
            file: "f".into(),
            size: 99,
            offset: 0,
            len: len as u64,
            before: String::new(),
            op: Op::Zlib { level: 9, inflated: 34, edits: vec![(6, 9, b"big".to_vec())], after: None },
        };
        let out = apply(&p, &place).unwrap();
        assert_eq!(out.len(), len);
        let mut raw = [0u8; 34];
        let (got, rc) = zlib_rs::decompress_slice(&mut raw, &out, zlib_rs::InflateConfig::default());
        assert_eq!((rc, &got[..]), (zlib_rs::ReturnCode::Ok, &b"hello big world, hello world      "[..]));
        let wrong = Patch { op: Op::Zlib { level: 9, inflated: 34, edits: Vec::new(), after: Some("00".into()) }, ..p.clone() };
        assert!(apply(&wrong, &place).is_err());
        // A stream that is not the game's inflates to something else or fails.
        assert!(apply(&p, &[0u8; 40]).is_err());
    }

    use darner_hle::modules::file_overlay::decode;

    /// The game file `data.rpf` as the title reads it with `composed`'s patches.
    fn read_through(game: &Path, composed: &Composed, file: &str) -> Vec<u8> {
        let mut bytes = std::fs::read(game.join(file)).unwrap();
        if let Some(p) = &composed.patches {
            let list = decode(&std::fs::read(p).unwrap()).unwrap();
            if let Some(f) = list.get(file) {
                f.apply(0, &mut bytes);
            }
        }
        bytes
    }

    #[test]
    fn compose_patches_in_load_order_and_is_cached() {
        let (_t, game, mods) = setup();
        write_mod(&mods, "a", "Alpha", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        write_mod(&mods, "b", "Beta", &[patch_json("data.rpf", 64, 6, &before(6, 3), "BAUG")]);
        let all = scan(&mods);
        let out = mods.join(".active");
        let say = |_: &str| {};
        let r = compose(&[&all[0], &all[1]], &game, &out, &say).unwrap();
        assert_eq!(r.overlay_dir, None);
        let mut want: Vec<u8> = (0..64).collect();
        want[4..7].copy_from_slice(&[1, 2, 3]);
        want[6..9].copy_from_slice(&[4, 5, 6]); // Beta, later, wins at 6
        assert_eq!(read_through(&game, &r, "data.rpf"), want);
        assert_eq!(std::fs::read(game.join("data.rpf")).unwrap(), (0..64u8).collect::<Vec<_>>(), "the game is only read");
        assert!(!out.join("data.rpf").exists(), "nothing of the game file is copied");
        // Reversed: Alpha wins at 6.
        let r = compose(&[&all[1], &all[0]], &game, &out, &say).unwrap();
        let mut want2 = want.clone();
        want2[6] = 3;
        assert_eq!(read_through(&game, &r, "data.rpf"), want2);
        // Unchanged: not built again.
        let said = std::cell::RefCell::new(Vec::new());
        compose(&[&all[1], &all[0]], &game, &out, &|m: &str| said.borrow_mut().push(m.to_owned())).unwrap();
        assert_eq!(*said.borrow(), ["Mods are up to date."]);
        // No mods: nothing.
        assert_eq!(compose(&[], &game, &out, &say).unwrap(), Composed::default());
        // A broken mod is refused, not applied.
        write_mod(&mods, "w", "Wrong", &[patch_json("data.rpf", 64, 4, &before(5, 3), "AQID")]);
        let all = scan(&mods);
        let wrong = all.iter().find(|m| m.id == "w").unwrap();
        let err = compose(&[wrong], &game, &out, &say).unwrap_err().to_string();
        assert!(err.contains("Wrong") && err.contains("MISMATCH"), "{err}");
    }

    #[test]
    fn loose_files_replace_and_later_patches_go_on_top() {
        let (_t, game, mods) = setup();
        std::fs::create_dir_all(mods.join("l").join("sub")).unwrap();
        std::fs::write(mods.join("l").join("data.rpf"), [7u8; 64]).unwrap();
        std::fs::create_dir_all(game.join("sub")).unwrap();
        std::fs::write(game.join("sub").join("x.bin"), [1u8; 8]).unwrap();
        std::fs::write(mods.join("l").join("sub").join("x.bin"), [2u8; 8]).unwrap();
        write_mod(&mods, "p", "Patch", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        let all = scan(&mods);
        let (l, p) = (&all[0], &all[1]);
        let out = mods.join(".active");
        let r = compose(&[l, p], &game, &out, &|_| {}).unwrap();
        let files = r.overlay_dir.clone().unwrap();
        assert_eq!(std::fs::read(files.join("sub").join("x.bin")).unwrap(), [2u8; 8]);
        // The title opens the replacement and puts the patch over it.
        let mut opened = std::fs::read(files.join("data.rpf")).unwrap();
        decode(&std::fs::read(r.patches.unwrap()).unwrap()).unwrap()["data.rpf"].apply(0, &mut opened);
        assert_eq!(&opened[..4], [7; 4]);
        assert_eq!(&opened[4..7], [1, 2, 3]);
        // Replaced after the patch: the patch is gone.
        let r = compose(&[p, l], &game, &out, &|_| {}).unwrap();
        assert_eq!(r.patches, None);
        assert_eq!(std::fs::read(r.overlay_dir.unwrap().join("data.rpf")).unwrap(), [7u8; 64]);
        // A replacement of another size is a mismatch.
        std::fs::write(mods.join("l").join("data.rpf"), [7u8; 10]).unwrap();
        let l = scan(&mods).remove(0);
        assert_eq!(check_own(&l, &game).0, Status::Mismatch);
    }

    /// Test inputs come from environment variables (the title's folder and the mod files on
    /// the developer's machine); when one is missing the test skips.
    fn env_path(var: &str, default: &str) -> PathBuf {
        std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(default))
    }

    /// The real pc-icons v3 mod (the title's files) composed as the launcher does
    /// reads as the prebuilt overlay `mods\pc-icons\data.rpf`, byte for byte.
    /// Skipped where those files are not.
    #[test]
    fn pc_icons_v3_through_the_patch_list_is_the_prebuilt_file() {
        let game_dir = env_path("DARNER_TEST_GAME_DIR", r"C:\Games\Title");
        let game = game_dir.as_path();
        let json_path = env_path("DARNER_TEST_PC_ICONS_JSON", r"C:\Users\user\mods\pc-icons-v3\mod.json");
        let json = json_path.as_path();
        let mods_dir = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("revictory"));
        // (Where the migration moved it, or where it was.)
        let prebuilt = mods_dir.into_iter().flat_map(|d| [d.join("mods-backup").join("pc-icons"), d.join("mods").join("pc-icons")]).map(|d| d.join("data.rpf")).find(|p| p.is_file());
        let Some(prebuilt) = prebuilt.filter(|_| game.join("data.rpf").is_file() && json.is_file()) else {
            eprintln!("skipped: the game, the mod or the prebuilt file is not here");
            return;
        };
        // (A mod.json made after the prebuilt file has other art: nothing to compare.)
        if std::fs::metadata(json).and_then(|m| m.modified()).unwrap() > std::fs::metadata(&prebuilt).and_then(|m| m.modified()).unwrap() {
            eprintln!("skipped: the mod was changed after the prebuilt file was made");
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("mods").join("pc-icons-v3");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(json, dir.join("mod.json")).unwrap();
        let mods = scan(&t.path().join("mods"));
        assert_eq!((mods[0].name.as_str(), mods[0].patches.len()), ("PC key and mouse icons (Codex art)", 2));
        let r = compose(&[&mods[0]], game, &t.path().join("active"), &|_| {}).unwrap();
        let list = decode(&std::fs::read(r.patches.unwrap()).unwrap()).unwrap();
        let patches = &list["data.rpf"];
        // The whole file, in chunks, as the title would read it.
        let (mut a, mut b) = (File::open(game.join("data.rpf")).unwrap(), File::open(&prebuilt).unwrap());
        let (mut sa, mut sb) = (Sha256::new(), Sha256::new());
        let (mut ba, mut bb) = (vec![0u8; (1 << 20) + 12_345], vec![0u8; (1 << 20) + 12_345]);
        let mut offset = 0u64;
        loop {
            let n = a.read(&mut ba).unwrap();
            if n == 0 {
                break;
            }
            b.read_exact(&mut bb[..n]).unwrap();
            patches.apply(offset, &mut ba[..n]);
            assert!(ba[..n] == bb[..n], "differs in the chunk at {offset}");
            sa.update(&ba[..n]);
            sb.update(&bb[..n]);
            offset += n as u64;
        }
        assert_eq!(offset, patches.size);
        assert_eq!(sa.hex(), sb.hex());
    }

    /// The mods the program carries write the same bytes over the game's file as the owner's
    /// own copies (whole replaced streams), and carry no run of the game's bytes. Skipped
    /// where the game or those copies are not.
    #[test]
    fn shipped_mods_write_what_the_installed_ones_do() {
        let game_dir = env_path("DARNER_TEST_GAME_DIR", r"C:\Games\Title");
        let Some(root) = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("revictory").join("mods")).filter(|r| r.is_dir() && game_dir.join("data.rpf").is_file()) else {
            eprintln!("skipped: no installed mods or game");
            return;
        };
        let read = |file: &str, offset: u64, len: u64| {
            let mut f = File::open(game_dir.join(file)).unwrap();
            f.seek(SeekFrom::Start(offset)).unwrap();
            let mut b = vec![0u8; len as usize];
            f.read_exact(&mut b).unwrap();
            b
        };
        // What a mod's patches write: byte at (file, offset).
        let written = |m: &Mod| {
            let mut w = BTreeMap::new();
            for p in &m.patches {
                let original = read(&p.file, p.offset, p.len);
                assert_eq!(sha256_hex(&original), p.before, "{}: before_sha256", m.id);
                for (i, b) in apply(p, &original).unwrap().into_iter().enumerate() {
                    w.insert((p.file.clone(), p.offset + i as u64), b);
                }
            }
            w
        };
        for (id, json) in SHIPPED {
            let shipped = parse_mod(id, json.as_bytes()).unwrap();
            let Ok(owner) = std::fs::read(root.join(id).join("mod.json")).map(|b| parse_mod(id, &b).unwrap()) else { continue };
            if owner.patches.iter().any(|p| matches!(p.op, Op::Zlib { .. })) {
                continue; // (this machine already has a shipped copy)
            }
            // A re-deflated stream is not the owner's bytes (theirs came from zlib, ours from zlib-rs) but inflates to them.
            let inflate = |bytes: &[u8], n: usize| {
                let mut raw = vec![0u8; n];
                let (got, rc) = zlib_rs::decompress_slice(&mut raw, bytes, zlib_rs::InflateConfig::default());
                assert_eq!(rc, zlib_rs::ReturnCode::Ok);
                got.to_vec()
            };
            let mut streams = Vec::new();
            for p in &shipped.patches {
                if let Op::Zlib { inflated, .. } = p.op {
                    let original = read(&p.file, p.offset, p.len);
                    let theirs = owner.patches.iter().find(|o| o.file == p.file && o.offset == p.offset).expect("the owner's patch of the stream");
                    let Op::Data(theirs) = &theirs.op else { panic!("the owner's patch is whole bytes") };
                    assert_eq!(inflate(&apply(p, &original).unwrap(), inflated), inflate(theirs, inflated), "{id}: the stream inflates to other bytes");
                    streams.push((p.file.clone(), p.offset..p.offset + p.len));
                }
            }
            let owned = |file: &String, off: u64| streams.iter().any(|(f, r)| f == file && r.contains(&off));
            let (a, b) = (written(&owner), written(&shipped));
            let (a, b): (BTreeMap<_, _>, BTreeMap<_, _>) = (
                a.into_iter().filter(|((f, o), _)| !owned(f, *o)).collect(),
                b.into_iter().filter(|((f, o), _)| !owned(f, *o)).collect(),
            );
            // Every byte the shipped mod writes is the owner's; every byte only the owner writes is the game's own.
            for ((file, off), byte) in &b {
                assert_eq!(a.get(&(file.clone(), *off)), Some(byte), "{id}: {file}@{off}");
            }
            for ((file, off), byte) in &a {
                if !b.contains_key(&(file.clone(), *off)) {
                    assert_eq!(read(file, *off, 1)[0], *byte, "{id}: {file}@{off} differs and the shipped mod leaves it");
                }
            }
            // The patches are not made of the game's bytes: no 64 of a row are the original's.
            for p in &shipped.patches {
                if let Op::Data(d) = &p.op {
                    let original = read(&p.file, p.offset, p.len);
                    assert!(d.windows(64).zip(original.windows(64)).all(|(x, y)| x != y), "{id}: a run of the game's bytes");
                }
            }
        }
    }

    /// The mods installed on this PC list with their names and fit the game. Skipped where not.
    #[test]
    fn the_installed_mods_list_and_fit() {
        let game_dir = env_path("DARNER_TEST_GAME_DIR", r"C:\Games\Title");
        let game = game_dir.as_path();
        let Some(root) = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("revictory").join("mods")).filter(|r| r.join("subtitles-ro").is_dir() && game.is_dir()) else {
            eprintln!("skipped: no installed mods");
            return;
        };
        let found = scan(&root);
        let name = |id: &str| found.iter().find(|m| m.id == id).map(|m| m.name.clone());
        assert_eq!(name("subtitles-ro").as_deref(), Some("Subtitles (non-supported game)"));
        assert_eq!(name("pc-icons-v3").as_deref(), Some("PC key and mouse icons (Codex art)"));
        for m in &found {
            assert_eq!(check_own(m, game), (Status::Ok, vec![]), "{}", m.id);
        }
        // Both through the patch list: the 20 GB file is not copied.
        let t = tempfile::tempdir().unwrap();
        let refs: Vec<&Mod> = found.iter().collect();
        let r = compose(&refs, game, t.path(), &|_| {}).unwrap();
        let list = decode(&std::fs::read(r.patches.unwrap()).unwrap()).unwrap();
        assert!(list.contains_key("data.rpf") && list.contains_key("pack\\story000\\story000.rpf"));
        // (A mod with image patches, such as pc-graphics-menu, adds image_patches.txt.)
        assert!(std::fs::read_dir(t.path()).unwrap().count() <= 3, "only the list, the key and the image patches");
    }

    /// The Romanian subtitle mod's format 1 patch (a 20 GB package file) is read; not enabled.
    #[test]
    fn the_subtitle_mod_json_parses() {
        let json_path = env_path("DARNER_TEST_SUBS_JSON", r"C:\Users\user\mods\subs-ro-test\mod.json");
        let json = json_path.as_path();
        let Ok(bytes) = std::fs::read(json) else {
            eprintln!("skipped: no subtitle mod here");
            return;
        };
        let m = parse_mod("subs-ro-test", &bytes).unwrap();
        let (name, patches) = (m.name, m.patches);
        assert_eq!(name, "Subtitle test (upper case)");
        assert_eq!(patches.len(), 1);
        let p = &patches[0];
        assert_eq!((p.file.as_str(), p.size, p.offset), ("pack/story000/story000.rpf", 20_022_508_672, 14_360_006_672));
        assert_eq!(p.len, 19_612);
    }

    /// A mod with a base patch, two options (one with a patch only for a choice), a preset and an image patch.
    fn options_mod(root: &Path) {
        let base = patch_json("data.rpf", 64, 4, &before(4, 3), "AQID");
        let half = patch_json("data.rpf", 64, 20, &before(20, 3), "BAUG");
        let bad = patch_json("data.rpf", 64, 30, &before(31, 3), "BAUG");
        let json = format!(
            r#"{{"format":1,"id":"opts","name":"Karma","version":"1","description":"x","patches":[{base}],
            "image_patches":[{{"rva":16,"before_hex":"1011","data_hex":"aaBB"}}],
            "options":[
              {{"id":"evil","label":"Evil","default":"normal","choices":[{{"id":"normal","label":"Normal","patches":[]}},{{"id":"half","label":"Half","patches":[{half}],"image_patches":[{{"rva":2,"before_hex":"0203","data_hex":"ffee"}}]}},{{"id":"bad","patches":[{bad}]}}]}},
              {{"id":"good","default":"x1","choices":[{{"id":"x1","patches":[]}},{{"id":"x2","patches":[]}}]}}],
            "presets":[{{"id":"outlaw","label":"Outlaw","values":{{"evil":"half","good":"x2"}}}},{{"id":"std","label":"Standard","values":{{}}}}]}}"#
        );
        std::fs::create_dir_all(root.join("opts")).unwrap();
        std::fs::write(root.join("opts").join("mod.json"), json).unwrap();
    }

    fn pick(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn options_add_their_choices_patches_and_unknown_picks_are_the_default() {
        let (_t, game, mods) = setup();
        options_mod(&mods);
        let m = scan(&mods).remove(0);
        assert_eq!((m.name.as_str(), m.options.len(), m.presets.len(), m.patches.len()), ("Karma", 2, 2, 1));
        assert_eq!(m.options[0].choices[2].label, "bad", "a choice's label is its id if none");
        let offsets = |f: &Mod| f.patches.iter().map(|p| p.offset).collect::<Vec<_>>();
        assert_eq!(offsets(&m.flatten(&BTreeMap::new())), [4]);
        assert_eq!(offsets(&m.flatten(&pick(&[("evil", "half")]))), [4, 20]);
        assert_eq!(offsets(&m.flatten(&pick(&[("evil", "nonsense"), ("nothing", "half")]))), [4]);
        let half = m.flatten(&pick(&[("evil", "half")]));
        assert_eq!((half.images.len(), half.selection.as_str()), (2, "evil=half;good=x1"));
        // Mismatch counts for the selected patches only.
        assert_eq!(check_own(&m.flatten(&BTreeMap::new()), &game).0, Status::Ok);
        assert_eq!(check_own(&m.flatten(&pick(&[("evil", "half")])), &game).0, Status::Ok);
        assert_eq!(check_own(&m.flatten(&pick(&[("evil", "bad")])), &game).0, Status::Mismatch);
    }

    #[test]
    fn presets_set_options_and_a_change_afterwards_is_custom() {
        let (_t, _game, mods) = setup();
        options_mod(&mods);
        let m = scan(&mods).remove(0);
        // The defaults are the preset that names nothing.
        assert_eq!(m.active_preset(&BTreeMap::new()), Some(1));
        let outlaw = m.with_preset(0);
        assert_eq!(outlaw, pick(&[("evil", "half"), ("good", "x2")]));
        assert_eq!(m.active_preset(&outlaw), Some(0));
        let mut custom = outlaw.clone();
        custom.insert("good".into(), "x1".into());
        assert_eq!(m.active_preset(&custom), None);
        // The picks are kept as `mod.option=choice`, those at the default left out.
        let mut l = ModList::from_raw(scan(&mods), &["opts".into()], &BTreeMap::new(), "");
        l.pick(0, outlaw);
        assert_eq!(opts_text(&l.opts()), "opts.evil=half;opts.good=x2");
        assert_eq!(l.picked(0), [1, 1]);
        let back = ModList::from_raw(scan(&mods), &["opts".into()], &parse_opts(&opts_text(&l.opts())), "");
        assert_eq!(back.picked(0), [1, 1]);
        l.set_choice(0, 1, 0);
        assert_eq!(opts_text(&l.opts()), "opts.evil=half");
        assert!(parse_opts("a.b=c;;junk;d.e=f").len() == 2);
    }

    #[test]
    fn chosen_options_take_part_in_conflicts_and_composition() {
        let (_t, game, mods) = setup();
        options_mod(&mods);
        write_mod(&mods, "z", "Zed", &[patch_json("data.rpf", 64, 21, &before(21, 3), "AQID")]);
        let raw = scan(&mods);
        let (opts, z) = (raw.iter().find(|m| m.id == "opts").unwrap(), raw.iter().find(|m| m.id == "z").unwrap());
        // Without the choice nothing of the options mod is at 20..23: no conflict.
        let (plain, half) = (opts.flatten(&BTreeMap::new()), opts.flatten(&pick(&[("evil", "half")])));
        assert!(conflicts(&[(1, &plain), (2, z)]).iter().all(Vec::is_empty));
        let found = conflicts(&[(1, &half), (2, z)]);
        assert!(found[0][0].contains("Zed (#2)") && found[1][0].contains("Karma (#1)"), "{found:?}");
        // Composed: the base patch, and the choice's, the later mod over it.
        let out = mods.join(".active");
        let r = compose(&[&half, z], &game, &out, &|_| {}).unwrap();
        let mut want: Vec<u8> = (0..64).collect();
        want[4..7].copy_from_slice(&[1, 2, 3]);
        want[20..23].copy_from_slice(&[4, 5, 6]);
        want[21..24].copy_from_slice(&[1, 2, 3]);
        assert_eq!(read_through(&game, &r, "data.rpf"), want);
        // The image patches (base, then the choice's) are listed in load order.
        let text = std::fs::read_to_string(r.images.clone().unwrap()).unwrap();
        assert_eq!(text, "10 1011 aabb\n2 0203 ffee\n");
        // Another pick is another overlay (the cache key holds the picks).
        let r = compose(&[&plain, z], &game, &out, &|_| {}).unwrap();
        assert_eq!(&read_through(&game, &r, "data.rpf")[20..24], [20, 1, 2, 3]);
        assert_eq!(std::fs::read_to_string(r.images.unwrap()).unwrap(), "10 1011 aabb\n");
    }

    #[test]
    fn image_patches_parse_verify_and_apply() {
        let list = decode_images("10 1011 aabb\n\n2 0203 ffee\n").unwrap();
        assert_eq!(list[1], ImagePatch { rva: 2, before: vec![2, 3], data: vec![0xff, 0xee] });
        assert!(decode_images("10 1011").is_err() && decode_images("10 10 aabb").is_err() && decode_images("zz 10 aa").is_err());
        let image: Vec<u8> = (0..32).collect();
        // RVA r is at file offset r + 100 in this image's (pretend) layout; only the first 32 bytes exist.
        let at = |rva: u32| (rva < 40).then_some(rva as usize);
        let mut bytes = image.clone();
        apply_images(&list, &mut bytes, at).unwrap();
        assert_eq!(&bytes[2..4], [0xff, 0xee]);
        assert_eq!(&bytes[16..18], [0xaa, 0xbb]);
        // A mismatch changes nothing and names the place.
        let mut bytes = image.clone();
        let wrong = [list[0].clone(), ImagePatch { rva: 5, before: vec![9], data: vec![1] }];
        let error = apply_images(&wrong, &mut bytes, at).unwrap_err().to_string();
        assert!(error.contains("0x5") && error.contains("another version"), "{error}");
        assert_eq!(bytes, image);
        let past = [ImagePatch { rva: 31, before: vec![31, 32], data: vec![1, 2] }];
        assert!(apply_images(&past, &mut bytes, at).unwrap_err().to_string().contains("outside"));
        // In a mod.json, with hex in either case; before and data must be as long.
        let json = br#"{"format":1,"image_patches":[{"rva":4096,"before_hex":"AB","data_hex":"cd"}]}"#;
        let m = parse_mod("i", json).unwrap();
        assert_eq!(m.images, [ImagePatch { rva: 4096, before: vec![0xab], data: vec![0xcd] }]);
        assert!(parse_mod("i", br#"{"format":1,"image_patches":[{"rva":1,"before_hex":"AB","data_hex":"cdef"}]}"#).is_err());
    }

    /// A mod of switches only ("env", no patches) is read, passes what it sets
    /// on when enabled, and may set only `VICTORY_` switches.
    #[test]
    fn env_mods_pass_their_switches() {
        let (t, game, mods) = setup();
        std::fs::create_dir_all(mods.join("console-mod")).unwrap();
        let json = r#"{"format":1,"id":"console-mod","name":"Cheat Console (SebasFork)","category":"Cheat Console","env":{"VICTORY_CONSOLE":"1"},"patches":[]}"#;
        std::fs::write(mods.join("console-mod").join("mod.json"), json).unwrap();
        let found = scan(&mods);
        let m = &found[0];
        assert_eq!((m.problem.as_deref(), m.category_name()), (None, "Cheat Console"));
        assert_eq!(m.env, [("VICTORY_CONSOLE".to_owned(), "1".to_owned())]);
        let r = compose(&[m], &game, &t.path().join("active"), &|_| {}).unwrap();
        assert_eq!(r, Composed { env: vec![("VICTORY_CONSOLE".to_owned(), "1".to_owned())], ..Composed::default() });
        assert_eq!(compose(&[], &game, &t.path().join("active"), &|_| {}).unwrap().env, []);
        for bad in [r#"{"PATH":"x"}"#, r#"{"VICTORY_":"1"}"#, r#"{"victory_console":"1"}"#, r#"{"VICTORY_X":1}"#, r#"["VICTORY_X"]"#] {
            assert!(parse_mod("e", format!(r#"{{"format":1,"env":{bad}}}"#).as_bytes()).is_err(), "{bad}");
        }
        assert!(parse_mod("e", br#"{"format":1,"env":{}}"#).unwrap_err().to_string().contains("no patches"));
    }

    #[test]
    fn list_orders_and_toggles() {
        let (_t, _game, mods) = setup();
        write_mod(&mods, "a", "Alpha", &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        write_mod(&mods, "b", "Beta", &[patch_json("data.rpf", 64, 6, &before(6, 3), "BAUG")]);
        let m = scan(&mods);
        let n = m.len();
        let mut l = ModList::from_raw(m, &["a".into(), "b".into()], &BTreeMap::new(), "");
        l.own = vec![(Status::Ok, vec![]); n];
        l.recheck();
        assert_eq!((l.status(0), l.status(1)), (Status::Conflict, Status::Conflict));
        l.toggle(0);
        assert_eq!((l.status(0), l.status(1)), (Status::Ok, Status::Ok));
        assert_eq!(l.on(), ["b"]);
        l.toggle(0);
        assert_eq!(l.shift(1, true), Some(0));
        assert_eq!(l.order(), ["b", "a"]);
        assert_eq!(l.shift(0, true), None);
    }

    fn with_category(root: &Path, id: &str, category: &str) {
        write_mod(root, id, id, &[patch_json("data.rpf", 64, 4, &before(4, 3), "AQID")]);
        let f = root.join(id).join("mod.json");
        let t = std::fs::read_to_string(&f).unwrap().replace(r#""version":"1.0""#, &format!(r#""version":"1.0","category":"{category}""#));
        std::fs::write(f, t).unwrap();
    }

    #[test]
    fn categories_group_collapse_filter_and_keep_one_load_order() {
        let (_t, _game, mods) = setup();
        for (id, c) in [("pc-icons-v3", "PC Controls"), ("pc-menus", "pc controls"), ("subs", "Subtitles"), ("misc", ""), ("odd", "Nonsense"), ("g1", "Gameplay"), ("g2", "Gameplay")] {
            with_category(&mods, id, c);
        }
        let raw = in_order(scan(&mods), &["g1".into(), "misc".into(), "g2".into()]);
        let cats: Vec<_> = raw.iter().map(|m| (m.id.as_str(), m.category_name())).collect();
        assert!(cats.contains(&("pc-menus", "PC Controls")) && cats.contains(&("odd", "Other")) && cats.contains(&("misc", "Other")));
        let mut l = ModList::from_raw([builtins(), raw].concat(), &["g1".into(), "g2".into(), "subs".into()], &BTreeMap::new(), "");
        assert_eq!(l.categories(), ["PC Controls", "Gameplay", "Visuals & Camera", "Subtitles", "Other"]);
        let heads = |l: &ModList| l.view().iter().filter_map(|r| if let Row::Header { cat, on, total, .. } = r { Some((*cat, *on, *total)) } else { None }).collect::<Vec<_>>();
        assert_eq!(heads(&l)[0], ("PC Controls", 0, 3));
        assert_eq!(heads(&l)[1], ("Gameplay", 2, 2));
        // Folding hides the mods of a category but not its header; the count stays.
        let all = l.view().len();
        l.collapsed.insert("PC Controls");
        assert_eq!(l.view().len(), all - 3);
        l.collapsed.clear();
        l.filter = Some("Gameplay");
        assert_eq!(l.view().len(), 3);
        l.filter = None;
        // Load order is one list: g1 can only pass g2 (the same category), and the order drops the built-ins.
        let g1 = l.mods.iter().position(|m| m.id == "g1").unwrap();
        assert_eq!(l.neighbour(g1, true), None);
        let to = l.shift(g1, false).unwrap();
        assert_eq!(l.mods[to].id, "g1");
        let order = l.order();
        assert!(!order.iter().any(|id| id.starts_with('@')));
        assert!(order.iter().position(|i| i == "g2") < order.iter().position(|i| i == "g1"));
        assert_eq!(l.load_no(to), order.iter().position(|i| i == "g1").unwrap() + 1);
        assert!(!l.on().iter().any(|id| id.starts_with('@')) && l.opts().is_empty());
    }

    #[test]
    fn pc_controls_bundle_and_the_built_in_settings_follow_each_other() {
        use super::super::choices::Choices;
        let (_t, _game, mods) = setup();
        with_category(&mods, "pc-icons-v3", "PC Controls");
        with_category(&mods, "pc-menus", "PC Controls");
        let mut l = ModList::from_raw([builtins(), scan(&mods)].concat(), &[], &BTreeMap::new(), "");
        assert!(!l.pc_controls_on());
        l.enable_pc_controls();
        assert!(l.pc_controls_on());
        let mut c = Choices::default();
        l.export(&mut c);
        assert!(c.pc_keys, "the bundle switches the keys on");
        assert!(l.on().contains(&"pc-icons-v3".into()) && l.on().contains(&"pc-menus".into()));
        // Settings made in the launcher show as the options of the pseudo-mod, and back.
        let keys = l.mods.iter().position(|m| m.id == KEYS).unwrap();
        l.set_choice(keys, 0, 1);
        l.set_choice(keys, 1, 7);
        l.set_choice(keys, 3, 1);
        l.export(&mut c);
        assert_eq!((c.drive_start, c.mouse_sens, c.ads_sens, c.invert_y), (true, 7, 2, true));
        let mut again = ModList::from_raw([builtins(), scan(&mods)].concat(), &[], &BTreeMap::new(), "");
        again.adopt(&c);
        assert_eq!((again.enabled[keys], again.picked(keys)), (true, vec![1, 7, 2, 1]));
        c.fps_hud = true;
        again.adopt(&c);
        assert!(again.enabled[again.mods.iter().position(|m| m.id == FPS).unwrap()]);
    }
}

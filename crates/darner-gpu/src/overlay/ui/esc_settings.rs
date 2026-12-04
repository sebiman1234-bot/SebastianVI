//! The ESC menu's Settings page: the game's own Settings screen, drawn by us
//! with the mouse working. A tab strip, sections, slider rows with their
//! value, stepper rows (`Standard 1 / 4 < >`), switches, and on the right
//! the chosen row's title and description, laid out as the game's in its
//! 1280 x 720 and scaled to the window.
//!
//! The game's tabs and rows are not written here: they are read from
//! `%LOCALAPPDATA%\revictory\esc-menu\settings.txt`, made on this machine
//! from the game's own data (its text stays there, never in the source).
//! Each row is one member of the title's profile settings: read live from
//! its settings object and changed through the title's own settings request
//! (`overlay::feed::request_profile_setting`), so the game applies it at
//! once and writes its profile save itself.
//!
//! After the game's tabs comes ours, in the same dress: GRAPHICS ([`graphics_tab`]: the
//! game's quality levels, members of the same settings object changed the same way, and
//! what the engine runs with, read-only). From ReVIctory's page, without its REVICTORY
//! and LIGHTING tabs (its engine's live switches).

use std::time::Instant;

use egui::text::LayoutJob;
use egui::{Align2, Color32, FontFamily, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, TextFormat, pos2, vec2};

use super::super::feed::{self, ProfileEdit};
use super::MenuState;
use super::pc_graphics::{self, chevron, family, game_face, heavy, heavy_galley};

const INK: Color32 = Color32::from_rgb(34, 30, 42);
const PINK: Color32 = Color32::from_rgb(255, 134, 178);
const SOFT: Color32 = Color32::from_rgb(226, 216, 238);
/// The list (1280 x 720, measured on the game's screen at 4K): its left and
/// right end, where its first line starts, the part of the screen it shows
/// in, a row's height, a section heading's height and the gap before one
/// that follows rows.
const LIST: (f32, f32) = (22.0, 646.0);
const TOP: f32 = 114.5;
const SHOWN: (f32, f32) = (112.0, 562.0);
const ROW: f32 = 45.6;
const HEADING: f32 = 44.2;
const GAP: f32 = 20.2;
/// A slider's track and where its value stands; a stepper's name's right
/// end, its count and its chevrons; a switch's word's right end and its pill.
const TRACK: (f32, f32) = (447.0, 567.0);
const VALUE: f32 = 604.0;
const NAME: f32 = 504.0;
const COUNT: (f32, f32, f32) = (522.0, 541.0, 560.0);
const CHEVRONS: (f32, f32) = (595.0, 619.0);
const WORD: f32 = 565.0;
const PILL: (f32, f32) = (583.0, 623.0);
/// The tab strip: where it shows, and the tabs' top and bottom. Unlike the
/// game's (half the screen, sliding), ours spans the page so that every tab
/// is in view and a click away: asked for on PC.
const STRIP: (f32, f32) = (52.0, 1228.0);
const TABS_Y: (f32, f32) = (51.0, 75.0);
/// A tab's text size (the game's condensed bold face) and the room around it.
const TAB_TEXT: f32 = 17.0;
const TAB_PAD: f32 = 23.0;
/// The right side: its left end, and how wide its text runs.
/// The rows' text size.
const TEXT: f32 = 17.2;
const ABOUT: f32 = 787.0;
const ABOUT_WIDTH: f32 = 462.0;

/// What a row of the game's is drawn as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Slider,
    Stepper,
    Toggle,
    /// Opens a screen of the game's (a calibration): nothing to set here.
    Button,
    /// Only says something (its one option's name): what the engine runs with.
    Info,
}

/// A row of the game's Settings: one member of its profile settings.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Row {
    kind: Kind,
    /// Where the member is in the title's settings object (`None`: not a member).
    offset: Option<usize>,
    /// The member's type as the game's member records name it: 0 a bool
    /// (one byte), 5 an i32, 6 a u32, 7 an f32, 14 an enum (u32).
    ty: u8,
    min: f32,
    max: f32,
    step: f32,
    default: f32,
    label: String,
    about: String,
    /// A stepper's options from `min` up, or a switch's off and on: the
    /// name and the description while it is chosen.
    options: Vec<(String, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Line {
    Section(String),
    Row(Row),
    /// A context of the Control Scheme tab's key diagram (On Foot, Aiming, ...).
    Preview(String),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Tab {
    name: String,
    lines: Vec<Line>,
}

/// The tabs of `settings.txt`: tab separated lines, `T name`, `S section`,
/// `R kind path offset type min max step default label description` and,
/// after a row, `O name description` for each of its options; `P name` a
/// context of the key diagram (the Control Scheme tab). A line that does not
/// parse is left out.
pub(crate) fn parse(text: &str) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match (f[0], tabs.last_mut()) {
            ("T", _) if f.len() >= 2 => tabs.push(Tab { name: f[1].to_owned(), lines: Vec::new() }),
            ("S", Some(tab)) if f.len() >= 2 => tab.lines.push(Line::Section(f[1].to_owned())),
            ("P", Some(tab)) if f.len() >= 2 => tab.lines.push(Line::Preview(f[1].to_owned())),
            ("R", Some(tab)) if f.len() >= 11 => {
                let kind = match f[1] {
                    "slider" => Kind::Slider,
                    "stepper" => Kind::Stepper,
                    "toggle" => Kind::Toggle,
                    _ => Kind::Button,
                };
                let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
                tab.lines.push(Line::Row(Row {
                    kind,
                    offset: f[3].parse::<usize>().ok(),
                    ty: f[4].parse().unwrap_or(6),
                    min: n(5),
                    max: n(6),
                    step: if n(7) > 0.0 { n(7) } else { 1.0 },
                    default: n(8),
                    label: f[9].to_owned(),
                    about: f[10].to_owned(),
                    options: Vec::new(),
                }));
            }
            ("O", Some(tab)) if f.len() >= 3 => {
                if let Some(Line::Row(row)) = tab.lines.last_mut() {
                    row.options.push((f[1].to_owned(), f[2].to_owned()));
                }
            }
            _ => {}
        }
    }
    tabs
}

impl Row {
    /// The member's length in the settings object.
    fn len(&self) -> usize {
        match self.ty {
            0 => 1,
            4 => 2,
            _ => 4,
        }
    }

    /// A value read from the settings object.
    fn from_bits(&self, bits: u64) -> f32 {
        match self.ty {
            7 => f32::from_bits(bits as u32),
            5 => bits as u32 as i32 as f32,
            0 => f32::from(bits as u8 != 0),
            _ => bits as u32 as f32,
        }
    }

    /// A value as the settings object holds it.
    fn bits(&self, value: f32) -> u32 {
        match self.ty {
            7 => value.to_bits(),
            _ => value.round() as i32 as u32,
        }
    }

    /// The value `how` makes of `now`, within the row's limits.
    fn changed(&self, now: f32, how: How) -> f32 {
        let snap = |v: f32| (self.min + ((v - self.min) / self.step).round() * self.step).clamp(self.min, self.max);
        match (self.kind, how) {
            (Kind::Button | Kind::Info, _) => now,
            // (A default under the row's least value: none is known.)
            (_, How::Default) => if self.default < self.min { now } else { self.default },
            (Kind::Slider, How::Step(d)) => snap(now + d as f32 * self.step),
            (Kind::Slider, How::Set(v)) => snap(self.min + v * (self.max - self.min)),
            (Kind::Toggle, _) => 1.0 - now.round().clamp(0.0, 1.0),
            (Kind::Stepper, How::Step(d)) => {
                let n = (self.max - self.min).round() as i32 + 1;
                self.min + ((now - self.min).round() as i32 + d).rem_euclid(n.max(1)) as f32
            }
            (Kind::Stepper, How::Set(_)) => now,
        }
    }
}

/// Whether a row of the game's holds something other than its default.
fn off_default(act: Act, asked: &[(usize, f32, Instant)]) -> bool {
    let Act::Profile(tab, line) = act else { return false };
    let Some(Line::Row(row)) = data().get(tab).and_then(|t| t.lines.get(line)) else { return false };
    value(row, asked).is_some_and(|now| row.changed(now, How::Default) != now)
}

/// How a row is changed: by steps (the arrows, the chevrons, a click), to a
/// place along its slider (0 to 1), or back to its default.
#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    Step(i32),
    Set(f32),
    Default,
}

/// The game's tabs, read once.
fn data() -> &'static [Tab] {
    static DATA: std::sync::OnceLock<Vec<Tab>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let Some(path) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("revictory").join("esc-menu").join("settings.txt")) else {
            return Vec::new();
        };
        let mut tabs = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let tabs = parse(&text);
                tracing::info!(path = %path.display(), tabs = tabs.len(), "ESC menu: the game's settings rows loaded");
                tabs
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), "ESC menu: the game's settings rows are not there ({e}); only our own tab is shown");
                Vec::new()
            }
        };
        tabs.push(graphics_tab(&std::fs::read_to_string(path.with_file_name("..").join("sebastianvi-settings.txt")).unwrap_or_default()));
        tabs
    })
}

/// Our GRAPHICS tab as rows of the game's kind: its quality levels (4-byte members of the
/// settings collection, at [`feed::COLLECTION`] of the same object; no default is known for
/// them), then what the launcher's settings file (`engine`: `KEY=value` lines) has the
/// engine run with. Those are only shown: the launcher and F1 set them, for the next start.
fn graphics_tab(engine: &str) -> Tab {
    let mut lines = vec![Line::Section("GAME QUALITY".to_owned())];
    for k in pc_graphics::KNOBS {
        // (Up to 3: the values seen and decoded stay within it.)
        let max = k.max.min(3);
        lines.push(Line::Row(Row {
            kind: Kind::Stepper,
            offset: Some(feed::COLLECTION + k.offset),
            ty: 6,
            min: 0.0,
            max: max as f32,
            step: 1.0,
            default: -1.0,
            label: k.label.to_owned(),
            about: k.about.to_owned(),
            options: (0..=max).map(|v| (pc_graphics::knob_value(k.name, v), String::new())).collect(),
        }));
    }
    lines.push(Line::Section("ENGINE".to_owned()));
    let set = |key: &str| engine.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_uppercase()));
    let about = "What SebastianVI runs with. Set in the launcher, or with F1 while playing; used from the next start.";
    for (label, key) in [("Output", "DARNER_MENU_RES"), ("PC upscaler", "DARNER_MENU_PC_UPSCALE"), ("Frame generation", "DARNER_MENU_FRAMEGEN"), ("Frame generation kind", "DARNER_MENU_FG_TYPE"), ("Frame rate limit", "DARNER_MENU_FPS"), ("Ray tracing", "DARNER_MENU_RT")] {
        let Some(value) = set(key) else { continue };
        lines.push(Line::Row(Row { kind: Kind::Info, offset: None, ty: 6, min: 0.0, max: 0.0, step: 1.0, default: 0.0, label: label.to_owned(), about: about.to_owned(), options: vec![(value, String::new())] }));
    }
    Tab { name: "GRAPHICS".to_owned(), lines }
}

/// A picture of the game's own for our menu, where the user's machine has
/// it: `%LOCALAPPDATA%/revictory/esc-menu/<name>.kba` (made from the running
/// game by `esc-menu/tools/make_bg.py` and `make_logo.py`; never in the
/// repository). Loaded once; without it our own stand-in ([`built_in`]) or the plain look.
pub(super) fn picture(ctx: &egui::Context, name: &'static str) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("esc menu picture", name));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let t = load(ctx, name);
    tracing::info!(name, found = t.is_some(), "ESC menu: a picture of the game's");
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Our own stand-ins (original art made for SebastianVI, in the same look) for the pictures a
/// machine without the game's own ones lacks, so the menu does not fall back to a plain page.
fn built_in(name: &str) -> Option<&'static [u8]> {
    match name {
        "settings-bg" => Some(include_bytes!("esc-art/settings-bg.kba")),
        "logo" => Some(include_bytes!("esc-art/logo.kba")),
        _ => None,
    }
}

fn load(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    let path = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("revictory").join("esc-menu").join(format!("{name}.kba")));
    let bytes = path.and_then(|p| std::fs::read(p).ok());
    let image = match bytes.as_deref().and_then(crate::overlay::kba) {
        Some(image) => image,
        None => crate::overlay::kba(built_in(name)?)?,
    };
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

/// Where the Control Scheme tab's key diagram is on the game's screen (1280
/// x 720): the part `esc-menu/tools/make_schemes.py` cuts out of it.
const DIAGRAM: (f32, f32, f32, f32) = (366.0, 96.0, 1280.0, 664.0);

/// How long RESTORE ALL is held before it restores, in seconds.
const HOLD: f32 = 1.0;

/// How long the game's diagram shows each of its two states (the tap
/// actions, then the hold actions), in seconds.
const DIAGRAM_TURN: f64 = 3.1;

/// The game's key diagram of control scheme `scheme` in context `preview`,
/// in its state `state` (0 or 1): the picture
/// `scheme-<scheme>-<preview>-<state>.kba` (see [`picture`]); a context with
/// one state has the first only. One context's pictures are kept at a time:
/// they are large, and one is looked at.
fn diagram(ctx: &egui::Context, scheme: usize, preview: usize, state: usize) -> Option<egui::TextureHandle> {
    type Kept = ((usize, usize), [Option<egui::TextureHandle>; 2]);
    let id = egui::Id::new("esc menu key diagram");
    let kept = ctx.data(|d| d.get_temp::<Kept>(id)).filter(|k| k.0 == (scheme, preview)).unwrap_or_else(|| {
        let kept: Kept = ((scheme, preview), [0, 1].map(|n| load(ctx, &format!("scheme-{scheme}-{preview}-{n}"))));
        ctx.data_mut(|d| d.insert_temp(id, kept.clone()));
        kept
    });
    kept.1[state % 2].clone().or_else(|| kept.1[0].clone())
}

/// What is drawn at a row's right.
#[derive(Clone, PartialEq, Debug)]
enum Widget {
    /// A track filled to `at` (0 to 1) and the value as text.
    Slider { at: f32, text: String },
    /// `name  pos / len  < >`.
    Stepper { name: String, pos: usize, len: usize },
    /// `name  < >`: a stepper that does not say how many there are.
    Choice { name: String },
    Toggle { on: bool },
    /// A context of the key diagram: a ring, filled on the one shown.
    Radio,
    Plain,
}

/// What a row changes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    /// A row of the game's: the tab and the line in [`data`].
    Profile(usize, usize),
    /// A row that only says something.
    Nothing,
    /// A screen of the game's own: our menu gives way to the game's.
    Own,
    /// Shows a context of the key diagram.
    Preview(usize),
}

struct Shown {
    label: String,
    about: String,
    /// Said under the description, in a softer colour.
    note: Option<String>,
    enabled: bool,
    widget: Widget,
    act: Act,
}

enum Item {
    Section(String),
    Row(Shown),
}

/// The page's own state between frames (egui's temp data).
#[derive(Clone, Default)]
struct View {
    tab: usize,
    /// The chosen row, counted among the tab's rows.
    selected: usize,
    scroll: f32,
    /// Values asked of the game and not read back yet (offset, value,
    /// when): shown in place of the live value for a moment.
    asked: Vec<(usize, f32, Instant)>,
    /// The slider row being dragged.
    drag: Option<usize>,
    /// The context of the key diagram that is shown (the Control Scheme tab).
    preview: usize,
    /// The diagram's state it is paused at (PAUSE PREVIEW).
    paused: Option<usize>,
    /// Since when RESTORE ALL is held, and whether that hold has restored already.
    hold: Option<(Instant, bool)>,
}

const ID: &str = "esc settings page";

/// Opens the page at the tab named `tab` (as the root menu's PC Graphics row does).
pub(super) fn open_at(ctx: &egui::Context, tab: &str) {
    let id = egui::Id::new(ID);
    let mut view: View = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    if let Some(i) = tab_names().iter().position(|n| n == tab) {
        view.tab = i;
        view.selected = 0;
        view.scroll = 0.0;
    }
    ctx.data_mut(|d| d.insert_temp(id, view));
}

fn tab_names() -> Vec<String> {
    data().iter().map(|t| t.name.clone()).collect()
}

/// A number as the game shows it: whole, or with one decimal.
fn number(v: f32) -> String {
    if (v - v.round()).abs() < 0.01 { format!("{:.0}", v.round()) } else { format!("{v:.1}") }
}

/// A row's live value: what was just asked for (for three seconds, until
/// the game holds it), else what the title's settings object holds.
fn value(row: &Row, asked: &[(usize, f32, Instant)]) -> Option<f32> {
    let offset = row.offset?;
    if let Some((_, v, _)) = asked.iter().find(|a| a.0 == offset) {
        return Some(*v);
    }
    if cfg!(test) {
        // No game under the tests: the rows show their defaults.
        return Some(row.default);
    }
    feed::profile_value(offset, row.len()).map(|bits| row.from_bits(bits))
}

/// A row of the game's as it is drawn now.
fn game_row(tab: usize, line: usize, row: &Row, asked: &[(usize, f32, Instant)], edit: &Result<(), String>) -> Shown {
    if row.kind == Kind::Info {
        let name = row.options.first().map_or_else(String::new, |o| o.0.clone());
        return Shown { label: row.label.clone(), about: row.about.clone(), note: None, enabled: false, widget: Widget::Choice { name }, act: Act::Nothing };
    }
    let now = value(row, asked);
    let mut about = row.about.clone();
    let widget = match (row.kind, now) {
        (Kind::Button | Kind::Info, _) | (_, None) => Widget::Plain,
        (Kind::Slider, Some(v)) => Widget::Slider { at: ((v - row.min) / (row.max - row.min).max(f32::EPSILON)).clamp(0.0, 1.0), text: number(v) },
        (Kind::Toggle, Some(v)) => {
            let on = v >= 0.5;
            if let Some((_, text)) = row.options.get(usize::from(on)).filter(|o| !o.1.is_empty()) {
                about = text.clone();
            }
            Widget::Toggle { on }
        }
        (Kind::Stepper, Some(v)) => {
            let len = (row.max - row.min).round() as usize + 1;
            let pos = ((v - row.min).round().max(0.0) as usize).min(len - 1);
            let name = row.options.get(pos).map_or_else(|| (pos + 1).to_string(), |o| o.0.clone());
            if let Some((_, text)) = row.options.get(pos).filter(|o| !o.1.is_empty()) {
                about = text.clone();
            }
            Widget::Stepper { name, pos, len }
        }
    };
    if row.kind == Kind::Button || row.offset.is_none() {
        return own_row(&row.label, about);
    }
    let note = if now.is_none() {
        Some("Waiting for the game's settings: they are there once a game is loaded.".to_owned())
    } else {
        edit.as_ref().err().cloned()
    };
    Shown { label: row.label.clone(), about, enabled: note.is_none(), note, widget, act: Act::Profile(tab, line) }
}

/// A row for a screen of the game's own (its calibration screens, the
/// language list, the account pages): choosing it opens the game's menu.
fn own_row(label: &str, about: String) -> Shown {
    let note = "A screen of the game's own. Choosing this opens the game's pause menu: it is under Settings there.".to_owned();
    Shown { label: label.to_owned(), about, note: Some(note), enabled: true, widget: Widget::Plain, act: Act::Own }
}

/// The lines of a tab of the game's as they are now.
fn game_items(t: &Tab, tab: usize, asked: &[(usize, f32, Instant)], edit: &Result<(), String>) -> Vec<Item> {
    let mut items = Vec::new();
    let mut previews = 0;
    for (i, line) in t.lines.iter().enumerate() {
        items.push(match line {
            Line::Section(name) => Item::Section(name.clone()),
            Line::Row(row) => Item::Row(game_row(tab, i, row, asked, edit)),
            Line::Preview(name) => {
                previews += 1;
                // Said only where the diagram's pictures are not on this machine.
                let about = "The key diagram of this context is shown here once its pictures are made on this machine (esc-menu/tools/make_schemes.py).".to_owned();
                Item::Row(Shown { label: name.clone(), about, note: None, enabled: true, widget: Widget::Radio, act: Act::Preview(previews - 1) })
            }
        });
    }
    // A tab of the game's with no setting in it (its ACCOUNT tab).
    if items.is_empty() {
        items.push(Item::Row(own_row("Account, Support & Legal", "The account, support and legal pages are screens of the game's own.".to_owned())));
    }
    items
}

/// The lines of tab `tab` as they are now.
fn items(tab: usize, asked: &[(usize, f32, Instant)]) -> Vec<Item> {
    let edit = if cfg!(test) { Ok(()) } else { feed::editable() };
    data().get(tab).map_or_else(Vec::new, |t| game_items(t, tab, asked, &edit))
}

/// Where each line stands in the list (from its top, before scrolling): a
/// heading's middle, or a row's top; and the list's whole height.
fn layout(items: &[Item]) -> (Vec<f32>, f32) {
    let mut y = 0.0;
    let mut at = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Section(_) => {
                let gap = if i == 0 { 0.0 } else { GAP };
                at.push(y + gap + 22.5);
                y += gap + HEADING;
            }
            Item::Row(_) => {
                at.push(y);
                y += ROW;
            }
        }
    }
    (at, y)
}

/// Where the tabs stand in the strip (each one's left and right end, from
/// the strip's start), given their names' widths at the game's size, and
/// the scale they are drawn at: the game's size where they all fit in
/// `room`, smaller in step where they do not. Never clipped, never sliding.
fn strip(text_widths: &[f32], room: f32) -> (Vec<(f32, f32)>, f32) {
    const GAP: f32 = 3.0;
    let total: f32 = text_widths.iter().map(|w| w + TAB_PAD).sum::<f32>() + GAP * text_widths.len().saturating_sub(1) as f32;
    let k = (room / total.max(1.0)).min(1.0);
    let mut x = 0.0;
    let ends = text_widths
        .iter()
        .map(|w| {
            let from = x;
            x += (w + TAB_PAD) * k + GAP * k;
            (from, from + (w + TAB_PAD) * k)
        })
        .collect();
    (ends, k)
}

/// The scroll that shows the row whose top is `top` (and the heading right
/// above it, `lead` higher) with two more rows under it, as the game's list
/// does (its chosen row's middle is never under 445), moving as little as
/// it can from `scroll`.
fn scroll_to(scroll: f32, top: f32, lead: f32, total: f32) -> f32 {
    let shown = SHOWN.1 - TOP;
    let s = scroll.max(top + 3.0 * ROW - (shown - 3.0)).min(top - lead);
    s.clamp(0.0, (total - shown).max(0.0))
}

/// The PC keys of the inputs the settings texts name most (the game's key
/// diagram, Settings > Control Scheme, default scheme).
/// shortcut: the default scheme's keys only, and the other inputs stay as `[name]`; read the
/// game's bindings when the Control Scheme page is ours too.
const KEYS: [(&str, &str); 5] =
    [("INPUTGROUP_MOVE", "W A S D"), ("INPUTGROUP_LOOK", "MOUSE"), ("INPUT_AIM", "RIGHT MOUSE"), ("INPUT_OPEN_WHEEL_MENU", "TAB"), ("INPUT_REVEAL_HUD", "DOWN ARROW")];

/// The game's text markup as runs of plain and bold text: `~n~` a new line,
/// `~b~` bold on and off, and `~INPUT..~` (a key's picture in the game) the
/// key's name in bold where [`KEYS`] has it, else the input's name in brackets.
fn markup(text: &str) -> Vec<(String, bool)> {
    let mut runs: Vec<(String, bool)> = vec![(String::new(), false)];
    let mut bold = false;
    let mut rest = text;
    while let Some(start) = rest.find('~') {
        let Some(len) = rest[start + 1..].find('~') else { break };
        runs.last_mut().unwrap().0.push_str(&rest[..start]);
        let token = &rest[start + 1..start + 1 + len];
        match token {
            "n" => runs.last_mut().unwrap().0.push('\n'),
            "b" => {
                bold = !bold;
                runs.push((String::new(), bold));
            }
            t if t.starts_with("INPUT") => match KEYS.iter().find(|k| k.0 == t) {
                Some((_, key)) => {
                    runs.push(((*key).to_owned(), true));
                    runs.push((String::new(), bold));
                }
                None => {
                    let name = t.trim_start_matches("INPUTGROUP_").trim_start_matches("INPUT_").replace('_', " ").to_lowercase();
                    runs.last_mut().unwrap().0.push_str(&format!("[{name}]"));
                }
            },
            _ => {}
        }
        rest = &rest[start + len + 2..];
    }
    runs.last_mut().unwrap().0.push_str(rest);
    runs.retain(|r| !r.0.is_empty());
    runs
}

/// For the pictures (`overlay/shots.rs`): how many tabs there are, and tab `tab` drawn.
#[cfg(all(test, feature = "diagnostics"))]
pub(crate) fn tab_count() -> usize {
    data().len()
}

#[cfg(all(test, feature = "diagnostics"))]
pub(crate) fn tab_for_picture(ctx: &egui::Context, state: &mut MenuState, tab: usize) {
    draw(ctx, state, &mut View { tab, selected: 1, ..View::default() });
}

/// The page; false once the player goes back.
pub(super) fn page(ctx: &egui::Context, state: &mut MenuState) -> bool {
    let id = egui::Id::new(ID);
    let mut view: View = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let open = draw(ctx, state, &mut view);
    ctx.data_mut(|d| d.insert_temp(id, view));
    open
}

fn draw(ctx: &egui::Context, _: &mut MenuState, view: &mut View) -> bool {
    let names = tab_names();
    view.tab = view.tab.min(names.len() - 1);
    // What was asked is shown until the game holds it, three seconds at most.
    view.asked.retain(|(offset, v, at)| {
        at.elapsed().as_secs_f32() < 3.0
            && data().iter().flat_map(|t| &t.lines).find_map(|l| match l {
                Line::Row(r) if r.offset == Some(*offset) => Some(r),
                _ => None,
            })
            .is_some_and(|r| feed::profile_value(*offset, r.len()).map(|b| r.from_bits(b)) != Some(*v))
    });
    let items = items(view.tab, &view.asked);
    let (at_y, total) = layout(&items);
    let rows: Vec<usize> = items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Row(_))).map(|(i, _)| i).collect();
    view.selected = view.selected.min(rows.len().saturating_sub(1));
    // The Control Scheme tab, as the game's: a narrow list (its right end
    // and what stands at it 299 further left), the key diagram beside it.
    let narrow = items.iter().any(|i| matches!(i, Item::Row(r) if r.widget == Widget::Radio));
    let dx = if narrow { -299.0 } else { 0.0 };
    let list_end = LIST.1 + dx;
    let scheme = items.iter().find_map(|i| match i {
        Item::Row(Shown { widget: Widget::Stepper { pos, .. }, .. }) => Some(*pos),
        _ => None,
    });

    let fam = family(ctx);
    let regular = game_face(ctx, "gta_art_deco_regular").unwrap_or(FontFamily::Proportional);
    let bold = game_face(ctx, "gta_art_deco_bold").unwrap_or_else(|| regular.clone());
    let screen = ctx.content_rect();
    let s = (screen.width() / 1280.0).min(screen.height() / 720.0);
    let origin = screen.center() - vec2(640.0, 360.0) * s;
    let at = |x: f32, y: f32| origin + vec2(x * s, y * s);
    let span = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let light = |size: f32| FontId::new(size * s, regular.clone());

    let mut open = true;
    let mut tab_to: Option<usize> = None;
    let mut act: Option<(Act, How)> = None;
    let mut restore_all = false;

    egui::Area::new(egui::Id::new("esc settings area")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        let p = ui.painter();
        // The game's Settings screen: magenta purple, lighter at the top right.
        super::quad_gradient(p, screen, Color32::from_rgb(112, 66, 114), Color32::from_rgb(146, 82, 136), Color32::from_rgb(100, 63, 107), Color32::from_rgb(68, 44, 80));
        if let Some(t) = picture(ctx, "settings-bg") {
            p.image(t.id(), screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let heavy_w = |text: &str, size: f32| heavy_galley(p, &fam, text, size * s, Color32::WHITE).size().x / s;
        let heavy_at = |pos: Pos2, align: Align2, text: &str, size: f32, color: Color32| heavy(p, &fam, pos, align, text, size * s, color);
        let chip = |right: f32, y: f32, key: &str, lit: bool| -> f32 {
            let g = p.layout_no_wrap(key.to_owned(), FontId::new(11.5 * s, fam.clone()), INK);
            let w = (g.size().x / s + 9.0).max(19.0);
            let r = span(right - w, y - 9.5, right, y + 9.5);
            p.rect_filled(r, 3.0 * s, if lit { Color32::WHITE } else { Color32::from_white_alpha(110) });
            p.galley(r.center() - g.size() / 2.0, g, INK);
            w
        };

        // Input.
        let (up, down, left, right, enter, back, next, prev, restore, wheel, pressed, held, pointer) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::W),
                i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::S),
                i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::A),
                i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::D),
                i.key_pressed(Key::Enter) || i.key_pressed(Key::Space),
                i.key_pressed(Key::Backspace) || i.key_pressed(Key::Escape),
                i.key_pressed(Key::Q) || i.key_pressed(Key::E) || i.key_pressed(Key::PageDown),
                i.key_pressed(Key::Tab) || i.key_pressed(Key::PageUp),
                i.key_pressed(Key::X),
                i.raw_scroll_delta.y,
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
            )
        });
        let moving = ctx.input(|i| i.pointer.is_moving());
        let local = |q: Pos2| ((q.x - origin.x) / s, (q.y - origin.y) / s);
        let hover = resp.hover_pos().map(local);
        let click = resp.clicked().then(|| resp.interact_pointer_pos().map(local)).flatten();
        if back || resp.secondary_clicked() {
            open = false;
        }
        if next {
            tab_to = Some((view.tab + 1) % names.len());
        }
        if prev {
            tab_to = Some((view.tab + names.len() - 1) % names.len());
        }

        // The title and the tab strip: slanted tabs, the chosen one white.
        heavy_at(at(22.0, 31.0), Align2::LEFT_CENTER, "SETTINGS", 21.5, Color32::WHITE);
        let tab_face = game_face(ctx, "gta_art_deco_condensed_bold").unwrap_or_else(|| fam.clone());
        let tab_text = |name: &str, k: f32, color: Color32| {
            let format = TextFormat { font_id: FontId::new(TAB_TEXT * k * s, tab_face.clone()), extra_letter_spacing: 0.5 * k * s, color, ..Default::default() };
            p.layout_job(LayoutJob::single_section(name.to_owned(), format))
        };
        let text_w: Vec<f32> = names.iter().map(|n| tab_text(n, 1.0, Color32::WHITE).size().x / s).collect();
        let (ends, k) = strip(&text_w, STRIP.1 - STRIP.0);
        for (i, name) in names.iter().enumerate() {
            let (x0, x1) = (STRIP.0 + 1.0 + ends[i].0, STRIP.0 + 1.0 + ends[i].1);
            let chosen = i == view.tab;
            let over = hover.is_some_and(|(x, y)| (x0..x1).contains(&x) && (TABS_Y.0..TABS_Y.1).contains(&y));
            let shape = vec![at(x0 + 4.0, TABS_Y.0), at(x1, TABS_Y.0), at(x1 - 4.0, TABS_Y.1), at(x0, TABS_Y.1)];
            let fill = if chosen { Color32::WHITE } else { Color32::from_white_alpha(if over { 70 } else { 34 }) };
            p.add(Shape::convex_polygon(shape, fill, Stroke::new(1.0 * s, Color32::from_white_alpha(if chosen { 255 } else { 60 }))));
            let g = tab_text(name, k, if chosen { INK } else { Color32::WHITE });
            p.galley(at((x0 + x1) / 2.0, (TABS_Y.0 + TABS_Y.1) / 2.0 + 0.5) - g.size() / 2.0, g, Color32::WHITE);
            if over && click.is_some() {
                tab_to = Some(i);
            }
        }
        // The keys that change tab, before the first tab and after the last; clicked like buttons.
        let end = STRIP.0 + 1.0 + ends.last().map_or(0.0, |e| e.1);
        for (right, key, to) in [(42.0, "TAB", (view.tab + names.len() - 1) % names.len()), (end + 27.0, "Q", (view.tab + 1) % names.len())] {
            let w = chip(right, 63.0, key, true);
            if click.is_some_and(|(x, y)| (right - w..right).contains(&x) && (53.0..73.0).contains(&y)) {
                tab_to = Some(to);
            }
        }

        // The list: keys, the wheel, hover and clicks.
        let before = view.selected;
        if up {
            view.selected = view.selected.saturating_sub(1);
        }
        if down {
            view.selected = (view.selected + 1).min(rows.len().saturating_sub(1));
        }
        let shown = SHOWN.1 - TOP;
        if wheel != 0.0 {
            view.scroll = (view.scroll - wheel.signum() * ROW).clamp(0.0, (total - shown).max(0.0));
        }
        if view.selected != before
            && let Some(&item) = rows.get(view.selected)
        {
            let lead = if item > 0 && matches!(items[item - 1], Item::Section(_)) { HEADING + if item > 1 { GAP } else { 0.0 } } else { 0.0 };
            view.scroll = scroll_to(view.scroll, at_y[item], lead, total);
        }
        view.scroll = view.scroll.clamp(0.0, (total - shown).max(0.0));
        let scroll = view.scroll;
        let row_top = |item: usize| TOP - scroll + at_y[item];
        // A row the list's ends would cut is not shown (the game's list).
        let whole = |top: f32| top > SHOWN.0 - 0.5 && top + ROW < SHOWN.1 + 0.5;
        let more_below = scroll < total - shown - 0.5;
        let row_at = |(x, y): (f32, f32)| -> Option<usize> {
            (LIST.0..list_end).contains(&x).then(|| rows.iter().position(|&i| whole(row_top(i)) && (row_top(i)..row_top(i) + ROW).contains(&y))).flatten()
        };
        if moving
            && view.drag.is_none()
            && let Some(n) = hover.and_then(row_at)
        {
            view.selected = n;
        }
        let chosen = rows.get(view.selected).map(|&i| match &items[i] {
            Item::Row(r) => r,
            Item::Section(_) => unreachable!("rows holds rows only"),
        });
        // The diagram follows the chosen context: hover, a click or the arrows.
        if let Some(Act::Preview(n)) = chosen.map(|r| r.act) {
            view.preview = n;
        }
        // A slider is pressed and dragged along its track.
        let along = |x: f32| ((x - TRACK.0) / (TRACK.1 - TRACK.0)).clamp(0.0, 1.0);
        if pressed
            && let Some((x, y)) = pointer.map(local)
            && let Some(n) = row_at((x, y))
            && let Item::Row(r) = &items[rows[n]]
            && matches!(r.widget, Widget::Slider { .. })
            && r.enabled
            && (TRACK.0 - 8.0..TRACK.1 + 8.0).contains(&x)
        {
            view.selected = n;
            view.drag = Some(n);
        }
        if !held {
            view.drag = None;
        }
        if let Some(n) = view.drag
            && let Some((x, _)) = pointer.map(local)
            && let Some(Item::Row(r)) = rows.get(n).map(|&i| &items[i])
        {
            act = Some((r.act, How::Set(along(x))));
        } else if let Some((x, y)) = click
            && let Some(n) = row_at((x, y))
            && let Item::Row(r) = &items[rows[n]]
        {
            view.selected = n;
            // The < steps back; anywhere else on the row, forward.
            let back = (CHEVRONS.0 + dx - 12.0..CHEVRONS.0 + dx + 12.0).contains(&x) && matches!(r.widget, Widget::Stepper { .. } | Widget::Choice { .. });
            if !matches!(r.widget, Widget::Slider { .. }) {
                act = Some((r.act, How::Step(if back { -1 } else { 1 })));
            }
        } else if let Some(r) = chosen {
            if left || right {
                act = Some((r.act, How::Step(i32::from(right) - i32::from(left))));
            } else if enter && !matches!(r.widget, Widget::Slider { .. }) {
                act = Some((r.act, How::Step(1)));
            } else if restore {
                act = Some((r.act, How::Default));
            }
        }

        // The lines.
        let list = p.with_clip_rect(span(0.0, SHOWN.0, list_end + 12.0, SHOWN.1));
        for (i, item) in items.iter().enumerate() {
            let y = TOP - scroll + at_y[i];
            // The last 60 units fade out while more follows, as the game's.
            let dim = |mid: f32| if more_below { ((SHOWN.1 - mid) / 60.0).clamp(0.0, 1.0) } else { 1.0 };
            match item {
                Item::Section(name) if y - 14.0 > SHOWN.0 && y + 14.0 < SHOWN.1 => heavy(&list, &fam, at(LIST.0, y), Align2::LEFT_CENTER, name, 21.0 * s, Color32::WHITE.gamma_multiply(dim(y))),
                Item::Section(_) => {}
                Item::Row(_) if !whole(y) => {}
                Item::Row(row) => {
                    let mid = y + ROW / 2.0;
                    let is_chosen = rows.get(view.selected) == Some(&i);
                    let fade = dim(mid) * if row.enabled { 1.0 } else { 0.45 };
                    if is_chosen {
                        bar(&list, span(LIST.0, y, list_end, y + ROW - 0.6));
                    } else {
                        list.line_segment([at(LIST.0, y + ROW - 0.3), at(list_end - 16.0, y + ROW - 0.3)], Stroke::new(1.0 * s, Color32::from_white_alpha(38).gamma_multiply(dim(mid))));
                    }
                    let fg = (if is_chosen { INK } else { Color32::from_rgb(236, 230, 242) }).gamma_multiply(fade);
                    // In the narrow list a stepper's own name gives way to its option's.
                    let label = match &row.widget {
                        Widget::Stepper { name, .. } if narrow => name,
                        _ => &row.label,
                    };
                    list.text(at(33.0, mid), Align2::LEFT_CENTER, label, light(TEXT), fg);
                    match &row.widget {
                        Widget::Slider { at: t, text } => {
                            let track = span(TRACK.0, mid - 3.5, TRACK.1, mid + 3.5);
                            let x = TRACK.0 + (TRACK.1 - TRACK.0) * t;
                            let edge = Stroke::new(1.0 * s, INK.gamma_multiply(fade));
                            list.rect_filled(track, 0.0, (if is_chosen { Color32::from_rgb(214, 204, 222) } else { Color32::from_white_alpha(70) }).gamma_multiply(fade));
                            list.rect_filled(span(TRACK.0, mid - 3.5, x, mid + 3.5), 0.0, PINK.gamma_multiply(fade));
                            list.rect_stroke(track, 0.0, edge, egui::StrokeKind::Outside);
                            let knob = span(x - 1.5, mid - 6.5, x + 1.5, mid + 6.5);
                            list.rect_filled(knob, 0.0, PINK.gamma_multiply(fade));
                            list.rect_stroke(knob, 0.0, edge, egui::StrokeKind::Outside);
                            list.text(at(VALUE, mid), Align2::CENTER_CENTER, text, light(TEXT), fg);
                        }
                        Widget::Stepper { name, pos, len } => {
                            if !narrow {
                                list.text(at(NAME, mid), Align2::RIGHT_CENTER, name, light(TEXT), fg);
                            }
                            list.text(at(COUNT.0 + dx, mid), Align2::CENTER_CENTER, (pos + 1).to_string(), light(TEXT), fg);
                            list.text(at(COUNT.1 + dx, mid), Align2::CENTER_CENTER, "/", light(TEXT), fg.gamma_multiply(0.55));
                            list.text(at(COUNT.2 + dx, mid), Align2::CENTER_CENTER, len.to_string(), light(TEXT), fg);
                            chevron(&list, at(CHEVRONS.0 + dx, mid), true, 11.0 * s, fg);
                            chevron(&list, at(CHEVRONS.1 + dx, mid), false, 11.0 * s, fg);
                        }
                        Widget::Radio => {
                            let c = at(list_end - 21.0, mid);
                            list.circle(c, 10.6 * s, Color32::from_white_alpha(14).gamma_multiply(fade), Stroke::new(1.0 * s, Color32::from_white_alpha(70).gamma_multiply(fade)));
                            let edge = Stroke::new(1.3 * s, INK.gamma_multiply(fade));
                            if row.act == Act::Preview(view.preview) {
                                list.circle(c, 6.6 * s, PINK.gamma_multiply(fade), edge);
                            } else {
                                list.circle_stroke(c, 6.9 * s, edge);
                            }
                        }
                        Widget::Choice { name } => {
                            list.text(at(COUNT.2 + 6.0, mid), Align2::RIGHT_CENTER, name, light(TEXT), fg);
                            if row.enabled {
                                chevron(&list, at(CHEVRONS.0, mid), true, 11.0 * s, fg);
                                chevron(&list, at(CHEVRONS.1, mid), false, 11.0 * s, fg);
                            }
                        }
                        Widget::Toggle { on } => {
                            list.text(at(WORD, mid), Align2::RIGHT_CENTER, if *on { "On" } else { "Off" }, light(TEXT), fg);
                            let pill = span(PILL.0, mid - 9.5, PILL.1, mid + 9.5);
                            let fill = if *on { PINK } else if is_chosen { Color32::from_rgb(150, 140, 160) } else { Color32::from_white_alpha(70) };
                            list.rect_filled(pill, 9.5 * s, fill.gamma_multiply(fade));
                            list.rect_stroke(pill, 9.5 * s, Stroke::new(1.0 * s, INK.gamma_multiply(fade)), egui::StrokeKind::Outside);
                            let x = if *on { PILL.1 - 9.5 } else { PILL.0 + 9.5 };
                            list.circle_filled(at(x, mid), 6.5 * s, (if *on { Color32::WHITE } else { Color32::from_rgb(232, 226, 238) }).gamma_multiply(fade));
                            list.circle_stroke(at(x, mid), 6.5 * s, Stroke::new(1.0 * s, INK.gamma_multiply(fade)));
                        }
                        Widget::Plain => {}
                    }
                }
            }
        }
        // The list's scroll thumb, and the chosen row's number.
        if total > shown {
            let (y0, y1) = (SHOWN.0 + 4.0, SHOWN.1);
            let (a, b) = (scroll / total, (scroll + shown) / total);
            p.rect_filled(span(652.0 + dx, y0 + (y1 - y0) * a, 656.0 + dx, y0 + (y1 - y0) * b), 2.0 * s, Color32::from_white_alpha(120));
        }
        if !rows.is_empty() {
            let n = p.layout_no_wrap((view.selected + 1).to_string(), light(16.0), Color32::WHITE);
            let w = n.size().x / s;
            p.galley(at(23.0, 586.0) - vec2(0.0, n.size().y / 2.0), n, Color32::WHITE);
            p.text(at(23.0 + w + 9.0, 586.0), Align2::LEFT_CENTER, format!("/   {}", rows.len()), light(16.0), Color32::from_white_alpha(130));
        }

        // On the right: the key diagram where the tab has one and its picture
        // is here, else the chosen row's name, a line, what it does.
        let turn = view.paused.unwrap_or((ctx.input(|i| i.time) / DIAGRAM_TURN) as usize);
        let shown_diagram = if narrow { diagram(ctx, scheme.unwrap_or(0), view.preview, turn) } else { None };
        if let Some(t) = &shown_diagram {
            p.image(t.id(), span(DIAGRAM.0, DIAGRAM.1, DIAGRAM.2, DIAGRAM.3), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else if let Some(row) = chosen {
            heavy_at(at(ABOUT, 137.0), Align2::LEFT_CENTER, &row.label.to_uppercase(), 21.0, Color32::WHITE);
            let mut line = egui::Mesh::default();
            let (l, r) = (at(ABOUT, 157.5), at(1256.0, 159.0));
            for (i, (x, c)) in [(l.x, Color32::from_rgb(255, 170, 205)), (l.x + (r.x - l.x) * 0.55, Color32::from_rgba_unmultiplied(255, 150, 195, 150)), (r.x, Color32::TRANSPARENT)].into_iter().enumerate() {
                line.colored_vertex(pos2(x, l.y), c);
                line.colored_vertex(pos2(x, r.y), c);
                if i > 0 {
                    let b = (2 * i) as u32;
                    line.add_triangle(b - 2, b - 1, b);
                    line.add_triangle(b - 1, b + 1, b);
                }
            }
            p.add(line);
            let mut job = LayoutJob::default();
            job.wrap.max_width = ABOUT_WIDTH * s;
            for (text, is_bold) in markup(&row.about) {
                let font_id = FontId::new(17.3 * s, if is_bold { bold.clone() } else { regular.clone() });
                job.append(&text, 0.0, TextFormat { font_id, color: Color32::WHITE, line_height: Some(26.0 * s), ..Default::default() });
            }
            let about = p.layout_job(job);
            let h = about.size().y / s;
            p.galley(at(ABOUT, 174.0), about, Color32::WHITE);
            if let Some(note) = &row.note {
                let g = p.layout(note.clone(), light(15.5), SOFT, ABOUT_WIDTH * s);
                p.galley(at(ABOUT, 174.0 + h + 22.0), g, SOFT);
            }
        }

        // Prompts, bottom right, as the game's footer: the label, then its
        // key. RESTORE DEFAULT is lit where the chosen row is off its
        // default; RESTORE ALL (F, or the mouse on it, held for a second)
        // where any row of the tab is, as on the game's screen.
        let off = |r: &Shown| r.enabled && off_default(r.act, &view.asked);
        let can_restore = chosen.is_some_and(off);
        let any_off = items.iter().any(|i| matches!(i, Item::Row(r) if off(r)));
        let (f_down, c_key) = ctx.input(|i| (i.key_down(Key::F), i.key_pressed(Key::C)));
        let second = if chosen.is_some_and(|r| matches!(r.act, Act::Own)) { ("SPACE", "SELECT", true, 2) } else { ("X", "RESTORE DEFAULT", can_restore, 1) };
        let mut prompts = vec![("ESC", "BACK", true, 0), second];
        if data().get(view.tab).is_some() {
            prompts.push(("F", "RESTORE ALL", any_off, 3));
        }
        let mut pause = false;
        if shown_diagram.is_some() {
            prompts.push(("C", if view.paused.is_some() { "RESUME PREVIEW" } else { "PAUSE PREVIEW" }, true, 4));
            pause = c_key;
        }
        let mut holding = false;
        let mut x = 1252.0;
        for (key, label, lit, what) in prompts {
            let color = if lit { Color32::WHITE } else { Color32::from_white_alpha(110) };
            // The hold key stands in a ring, which fills while it is held.
            let right = if what == 3 { x - 5.0 } else { x };
            let w = chip(right, 691.0, key, lit);
            if what == 3 {
                let (c, r) = (at(right - w / 2.0, 691.0), 14.0 * s);
                p.circle_stroke(c, r, Stroke::new(2.0 * s, Color32::from_white_alpha(if lit { 110 } else { 50 })));
                if let Some((since, _)) = view.hold {
                    let part = (since.elapsed().as_secs_f32() / HOLD).min(1.0);
                    let n = (part * 48.0).ceil() as usize;
                    let arc = (0..=n).map(|i| {
                        let a = (i as f32 / 48.0).min(part) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                        c + vec2(a.cos(), a.sin()) * r
                    });
                    p.add(Shape::line(arc.collect(), Stroke::new(2.5 * s, Color32::WHITE)));
                }
            }
            let tw = heavy_w(label, 16.0);
            let from = right - w - 7.0 - tw - if what == 3 { 5.0 } else { 0.0 };
            heavy_at(at(from, 691.5), Align2::LEFT_CENTER, label, 16.0, color);
            let over = |(cx, cy): (f32, f32)| (from..x).contains(&cx) && (677.0..705.0).contains(&cy);
            if what == 3 {
                holding = lit && (f_down || (held && pointer.map(local).is_some_and(over)));
            } else if lit && click.is_some_and(over) {
                match (what, chosen) {
                    (0, _) => open = false,
                    (4, _) => pause = true,
                    (2, Some(r)) => act = Some((r.act, How::Step(1))),
                    (_, Some(r)) => act = Some((r.act, How::Default)),
                    _ => {}
                }
            }
            x = from - 14.0;
        }
        if pause {
            view.paused = if view.paused.is_some() { None } else { Some(turn) };
        }
        match (holding, view.hold) {
            (false, _) => view.hold = None,
            (true, None) => view.hold = Some((Instant::now(), false)),
            (true, Some((since, false))) if since.elapsed().as_secs_f32() >= HOLD => {
                view.hold = Some((since, true));
                restore_all = true;
            }
            _ => {}
        }
    });

    if let Some(tab) = tab_to
        && tab != view.tab
    {
        view.tab = tab;
        view.selected = 0;
        view.scroll = 0.0;
        view.drag = None;
    } else if restore_all {
        let acts: Vec<Act> = items.iter().filter_map(|i| if let Item::Row(r) = i { Some(r.act).filter(|a| r.enabled && matches!(a, Act::Profile(..))) } else { None }).collect();
        tracing::info!(tab = %names[view.tab], "ESC menu: every row of the tab back to its default");
        for act in acts {
            change(view, act, How::Default);
        }
    } else if let Some((act, how)) = act {
        change(view, act, how);
    }
    if !open {
        view.drag = None;
        tracing::info!("ESC menu: back from the Settings page");
    }
    open
}

/// The chosen row's bar, as the game's (measured on its Settings list and
/// on its pause menu, the same at any width): white up to a slanted break,
/// a little past the middle at the top and before it at the bottom, then
/// fading out to the right.
pub(super) fn bar(p: &egui::Painter, r: Rect) {
    let x = |t: f32| r.min.x + r.width() * t;
    let mut mesh = egui::Mesh::default();
    for (x, y, alpha) in [(x(0.0), r.min.y, 248), (x(0.545), r.min.y, 248), (x(1.0), r.min.y, 90), (x(0.0), r.max.y, 248), (x(0.455), r.max.y, 248), (x(1.0), r.max.y, 65)] {
        mesh.colored_vertex(pos2(x, y), Color32::from_white_alpha(alpha));
    }
    for [a, b, c] in [[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]] {
        mesh.add_triangle(a, b, c);
    }
    p.add(mesh);
}

/// Does what a row does.
fn change(view: &mut View, act: Act, how: How) {
    match act {
        Act::Profile(tab, line) => {
            let Some(Line::Row(row)) = data().get(tab).and_then(|t| t.lines.get(line)) else { return };
            let (Some(offset), Some(now)) = (row.offset, value(row, &view.asked)) else { return };
            if feed::editable().is_err() {
                return;
            }
            let next = row.changed(now, how);
            if next != now {
                view.asked.retain(|a| a.0 != offset);
                view.asked.push((offset, next, Instant::now()));
                tracing::info!(row = %row.label, from = now, to = next, "ESC menu: a game setting changed");
                feed::request_profile_setting(ProfileEdit { offset, len: row.len(), bits: row.bits(next) });
            }
        }
        // The diagram follows the chosen row: nothing more to do.
        Act::Preview(_) | Act::Nothing => {}
        Act::Own => {
            if matches!(how, How::Step(_)) {
                tracing::info!("ESC menu: a screen of the game's own asked for; the game's pause menu is shown");
                super::super::esc::close(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "T\tCONTROLLER\nS\tAIM\nR\tslider\ta/b\t392\t6\t0\t14\t1\t7\tLook\tHow ~b~fast~b~.\nR\tstepper\ta/c\t432\t14\t1\t4\t1\t1\tCurve\tBase\nO\tStandard\tOne\nO\tLinear\tTwo\nO\tPrecision\t\nO\tAggressive\tFour\nR\ttoggle\ta/d\t81\t0\t0\t1\t1\t0\tMono\tBase\nO\tOff\tIs off\nO\tOn\tIs on\nR\tbutton\t-\t-1\t0\t0\t0\t0\t0\tCalibrate\tOpens.\nbroken line\nT\tACCOUNT\n";

    #[test]
    fn the_rows_file_is_read() {
        let tabs = parse(SAMPLE);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].name, "CONTROLLER");
        assert_eq!(tabs[0].lines.len(), 5);
        assert!(tabs[1].lines.is_empty());
        let Line::Row(slider) = &tabs[0].lines[1] else { panic!("a row") };
        assert_eq!((slider.kind, slider.offset, slider.ty, slider.min, slider.max, slider.default), (Kind::Slider, Some(392), 6, 0.0, 14.0, 7.0));
        let Line::Row(stepper) = &tabs[0].lines[2] else { panic!("a row") };
        assert_eq!(stepper.options.len(), 4);
        assert_eq!(stepper.options[1], ("Linear".to_owned(), "Two".to_owned()));
        let Line::Row(button) = &tabs[0].lines[4] else { panic!("a row") };
        assert_eq!((button.kind, button.offset), (Kind::Button, None));
    }

    #[test]
    fn values_change_within_their_limits_and_keep_their_type() {
        let tabs = parse(SAMPLE);
        let row = |i: usize| match &tabs[0].lines[i] {
            Line::Row(r) => r.clone(),
            _ => panic!("a row"),
        };
        let (slider, stepper, toggle) = (row(1), row(2), row(3));
        assert_eq!(slider.changed(14.0, How::Step(1)), 14.0);
        assert_eq!(slider.changed(7.0, How::Step(-1)), 6.0);
        assert_eq!(slider.changed(7.0, How::Set(0.5)), 7.0);
        assert_eq!(slider.changed(7.0, How::Set(1.0)), 14.0);
        assert_eq!(slider.changed(3.0, How::Default), 7.0);
        // At its default nothing changes (RESTORE DEFAULT is then unlit).
        assert_eq!(slider.changed(7.0, How::Default), 7.0);
        assert_eq!(toggle.changed(1.0, How::Default), 0.0);
        // A stepper from 1 to 4 wraps both ways.
        assert_eq!(stepper.changed(4.0, How::Step(1)), 1.0);
        assert_eq!(stepper.changed(1.0, How::Step(-1)), 4.0);
        assert_eq!(toggle.changed(0.0, How::Step(1)), 1.0);
        assert_eq!(toggle.changed(1.0, How::Step(-1)), 0.0);
        // Bits as the settings object holds them, and back.
        assert_eq!((slider.len(), toggle.len()), (4, 1));
        assert_eq!(slider.from_bits(u64::from(slider.bits(9.0))), 9.0);
        let float = Row { ty: 7, step: 0.5, max: 10.0, ..slider.clone() };
        assert_eq!(float.bits(7.5), 7.5f32.to_bits());
        assert_eq!(float.from_bits(u64::from(7.5f32.to_bits())), 7.5);
        assert_eq!(float.changed(7.0, How::Step(1)), 7.5);
        assert_eq!(number(7.0), "7");
        assert_eq!(number(7.5), "7.5");
        // What the menu shows: the option's own description where it has one.
        let shown = game_row(0, 2, &stepper, &[(432, 2.0, Instant::now())], &Ok(()));
        assert_eq!(shown.widget, Widget::Stepper { name: "Linear".to_owned(), pos: 1, len: 4 });
        assert_eq!(shown.about, "Two");
        let shown = game_row(0, 2, &stepper, &[(432, 3.0, Instant::now())], &Ok(()));
        assert_eq!(shown.about, "Base");
        let refused = game_row(0, 3, &toggle, &[], &Err("Read-only.".to_owned()));
        assert!(!refused.enabled && refused.note.as_deref() == Some("Read-only."));
    }

    #[test]
    fn the_control_scheme_tab_has_its_contexts_as_rows() {
        let tabs = parse("T\tCONTROL SCHEME\nS\tCONTROL SCHEME\nR\tstepper\ta/s\t368\t6\t0\t2\t1\t0\tControl Scheme\tLayouts.\nO\tDefault\t\nS\tPREVIEW\nP\tOn Foot\nP\tAiming\n");
        assert_eq!(tabs[0].lines[3..], [Line::Preview("On Foot".to_owned()), Line::Preview("Aiming".to_owned())]);
        let items = game_items(&tabs[0], 0, &[], &Ok(()));
        let rows: Vec<&Shown> = items.iter().filter_map(|i| if let Item::Row(r) = i { Some(r) } else { None }).collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].widget, Widget::Stepper { name: "Default".to_owned(), pos: 0, len: 3 });
        assert_eq!((rows[1].label.as_str(), &rows[1].widget, rows[1].act), ("On Foot", &Widget::Radio, Act::Preview(0)));
        assert_eq!(rows[2].act, Act::Preview(1));
        // The game's places: the stepper's middle at 181.5, PREVIEW at 247, the first context at 291.5.
        let (at, _) = layout(&items);
        assert!((TOP + at[1] + ROW / 2.0 - 181.5).abs() < 0.5 && (TOP + at[2] - 247.0).abs() < 0.5 && (TOP + at[3] + ROW / 2.0 - 291.5).abs() < 0.5);
    }

    #[test]
    fn the_games_markup_becomes_runs() {
        assert_eq!(
            markup("Speed of the ~b~camera~b~ with ~INPUTGROUP_LOOK~.~n~~n~~b~On:~b~ fast."),
            vec![
                ("Speed of the ".to_owned(), false),
                ("camera".to_owned(), true),
                (" with ".to_owned(), false),
                ("MOUSE".to_owned(), true),
                (".\n\n".to_owned(), false),
                ("On:".to_owned(), true),
                (" fast.".to_owned(), false)
            ]
        );
        assert_eq!(markup("plain ~ text"), vec![("plain ~ text".to_owned(), false)]);
        assert_eq!(markup("Press ~INPUT_VEH_HORN~."), vec![("Press [veh horn].".to_owned(), false)]);
    }

    #[test]
    fn every_tab_is_in_the_strip_whole() {
        let room = STRIP.1 - STRIP.0;
        // The eleven of today fit at the game's size.
        let (ends, k) = strip(&[105.0, 75.0, 61.0, 47.0, 11.0, 47.0, 36.0, 52.0, 57.0, 62.0, 55.0], room);
        assert_eq!(k, 1.0);
        assert!(ends.last().unwrap().1 <= room);
        // More of them shrink in step: still all inside, none over its neighbour.
        let (ends, k) = strip(&[100.0; 20], room);
        assert!(k < 1.0 && ends.last().unwrap().1 <= room + 0.01);
        assert!(ends.windows(2).all(|w| w[1].0 > w[0].1));
        assert_eq!(strip(&[], room).0.len(), 0);
    }

    #[test]
    fn a_picture_file_is_read_or_refused() {
        assert!(crate::overlay::kba(b"PNG1").is_none());
        // A size no picture of ours has.
        let mut huge = b"KBA1".to_vec();
        huge.extend(100_000u32.to_le_bytes());
        huge.extend(8u32.to_le_bytes());
        assert!(crate::overlay::kba(&huge).is_none());
    }

    #[test]
    fn our_graphics_tab_is_rows_of_the_games_kind() {
        let tab = graphics_tab("DARNER_MENU_RES=1440\nDARNER_MENU_FG_TYPE = fsr4\nOTHER=1\n");
        let rows: Vec<&Row> = tab.lines.iter().filter_map(|l| if let Line::Row(r) = l { Some(r) } else { None }).collect();
        // Sun shadows: in the collection, four values, named, and with no default to restore.
        let shadows = rows.iter().find(|r| r.label == "Sun shadows").unwrap();
        assert_eq!((shadows.offset, shadows.len(), shadows.options.len()), (Some(feed::COLLECTION + 0x50), 4, 4));
        assert_eq!(shadows.changed(2.0, How::Default), 2.0);
        assert_eq!(shadows.changed(3.0, How::Step(1)), 0.0);
        // What the engine runs with is said, and nothing more: no member, and no act.
        let info: Vec<&&Row> = rows.iter().filter(|r| r.kind == Kind::Info).collect();
        assert_eq!(info.iter().map(|r| (r.label.as_str(), r.options[0].0.as_str())).collect::<Vec<_>>(), [("Output", "1440"), ("Frame generation kind", "FSR4")]);
        let shown = game_row(0, 0, info[0], &[], &Ok(()));
        assert!(!shown.enabled && shown.act == Act::Nothing && shown.widget == Widget::Choice { name: "1440".to_owned() });
    }

    #[test]
    fn the_chosen_row_is_scrolled_into_the_list() {
        let row = || Item::Row(Shown { label: String::new(), about: String::new(), note: None, enabled: true, widget: Widget::Plain, act: Act::Nothing });
        let mut items = vec![Item::Section("A".to_owned())];
        items.extend((0..7).map(|_| row()));
        items.push(Item::Section("B".to_owned()));
        items.extend((0..8).map(|_| row()));
        let (at, total) = layout(&items);
        // The game's own places: the first heading's middle at 137, the
        // first row's at 181.5, a later heading 65.5 under the row before it.
        assert!((TOP + at[0] - 137.0).abs() < 0.01);
        assert!((TOP + at[1] + ROW / 2.0 - 181.5).abs() < 0.5);
        assert!((at[8] - (at[7] + ROW / 2.0) - 65.5).abs() < 0.01);
        let shown = SHOWN.1 - TOP;
        // A row further down comes into view with two more under it.
        let s = scroll_to(0.0, at[11], 0.0, total);
        assert!((TOP - s + at[11] + ROW / 2.0 - 445.0).abs() < 0.5);
        // The last row comes into view at the list's end; the first again at its start.
        let s = scroll_to(0.0, at[16], 0.0, total);
        assert!((s - (total - shown)).abs() < 0.01);
        assert_eq!(scroll_to(s, at[1], HEADING, total), 0.0);
        // A row already in view moves nothing.
        assert_eq!(scroll_to(0.0, at[3], 0.0, total), 0.0);
    }
}

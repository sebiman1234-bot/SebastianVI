//! The launcher's window, drawn by us (GDI+ for shapes and pictures, GDI for ClearType
//! text), in the look of the game's own Settings screen: a dusk magenta ground, a strip of
//! slanted tabs, flat rows with a white selection bar, and what the selected row does on
//! the right. The first-run setup ([`super::setup`]) is shown in the same window.
//!
//! Nothing of the game's is in the program. The background is a picture of the user's own
//! (`launcher-art\background.png` in the data folder, which the setup takes from the user's
//! game folder) and the faces are the user's own extracted files (`ui-fonts`); without them
//! a plain gradient and Windows' own faces are used.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, ReleaseCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::SHCreateMemStream;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::choices::{CAPS, Choices, OUTPUTS, PROFILES, extra, profile_label};
use super::mods::{ModList, Part, Row, Status};
use super::setup::{self, Display, Gpu};
use super::{
    BUSY, CANCELLED_CODE, CacheHealth, Job, Progress, TITLE, cancel, fmt_num, here, home, keep, kept, probe_cache, start, wide,
};

/// A job is over: its exit code, and what it was.
pub(super) const DONE: u32 = WM_APP + 1;
/// The setup's own steps (files, shortcut) are over.
const SETUP_FILES: u32 = WM_APP + 2;
const MOUSE_LEAVE: u32 = 0x2a3;
const EXE: i32 = 100;
const EXTRA: i32 = 101;

const WIDTH: i32 = 1152;
const HEIGHT: i32 = 648;
/// The title and the tab strip.
const TOP_H: i32 = 84;
const BOTTOM_Y: i32 = 572;
const BOTTOM_H: i32 = HEIGHT - BOTTOM_Y;
/// The list on the left and what the selected row is about on the right.
const LIST_X: i32 = 22;
const LIST_W: i32 = 608;
const SIDE_X: i32 = 700;
const SIDE_W: i32 = WIDTH - SIDE_X - 28;
/// A page's heading, its first row, and from one row to the next.
const HEAD_Y: i32 = 98;
const ROW_Y: i32 = 132;
const PITCH: i32 = 41;

/// The brand: the window's title and the text of the top bar.
const BRAND: &str = "SebastianVI";

/// Mod loader list: first row, row height and rows shown.
const MOD_Y: i32 = 152;
const MOD_H: i32 = 34;
const MOD_ROWS: usize = 12;

// The colours of the game's Settings screen (as the in-game menu of ours draws them).
// 0xRRGGBB for GDI text; 0xAARRGGBB for GDI+ fills.
const GROUND_LOW: u32 = 0x442c50;
const GROUND_HIGH: u32 = 0x925288;
const FIELD_RGB: u32 = 0x3b2748;
const INK: u32 = 0xf4eff8;
const SUBTEXT: u32 = 0xe2d8ee;
const DIM: u32 = 0xcbb9d4;
const FAINT: u32 = 0xab95b6;
const INK_DARK: u32 = 0x221e2a;
const PINK: u32 = 0xff86b2;
const PINK_HOT: u32 = 0xffaacd;
const TEAL: u32 = 0x86ead2;
const AMBER: u32 = 0xffcf7a;
const RED: u32 = 0xff8d9b;
const CLOSE_HOT: u32 = 0xd9385e;
const HAIRLINE_ARGB: u32 = 0x26ffffff;
const BORDER_ARGB: u32 = 0x3cffffff;
/// Text on the white selection bar that is not the label.
const ON_BAR_DIM: u32 = 0x5a4c66;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Home,
    Graphics,
    Performance,
    Tools,
    Mods,
    About,
    /// The first-run setup's own pages (its picture page is `Graphics`).
    SetupGame,
    SetupRun,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Home, Tab::Graphics, Tab::Performance, Tab::Tools, Tab::Mods, Tab::About];

    fn prev(self) -> Tab {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    fn next(self) -> Tab {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scope {
    Global,
    Tab(Tab),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    // Top bar & window controls
    TabHome,
    TabGraphics,
    TabPerformance,
    TabTools,
    TabMods,
    TabAbout,
    Minimize,
    Close,
    // Home screen
    HomeSummary,
    // Graphics tab
    FsrOutput,
    Fsr,
    Framegen,
    Cap,
    Console,
    Borderless,
    RayTracing,
    WeakPc,
    // Advanced tab
    Defaults,
    // Game & Tools tab
    Browse,
    SkipIntro,
    Shaders,
    WarmAll,
    ToolsLogs,
    RunSetup,
    // Mod loader tab
    PcPreset,
    Filter,
    OpenMods,
    Rescan,
    // About tab
    AboutUs,
    AboutEngine,
    AboutLauncher,
    AboutUpstream,
    AboutAmd,
    AboutLicence,
    // First-run setup
    SetupBrowse,
    TaskProgram,
    TaskData,
    TaskArt,
    TaskShaders,
    TaskShortcut,
    // Bottom launch dock
    StatusArea,
    Play,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tab,
    WinBtn,
    HomePill,
    /// A flat row with `< value >` stepping.
    Step,
    /// A flat row with a pill switch.
    Switch,
    /// A flat row that only says something (the About page).
    Info,
    /// A step of the setup: a row with how it stands; the optional ones are switches before it runs.
    Task,
    Button,
    BottomLink,
}

struct Widget {
    what: What,
    scope: Scope,
    kind: Kind,
    label: &'static str,
    help: &'static str,
    at: [i32; 4],
}

const fn row(what: What, tab: Tab, kind: Kind, label: &'static str, y: i32, help: &'static str) -> Widget {
    Widget { what, scope: Scope::Tab(tab), kind, label, help, at: [LIST_X, y, LIST_W, 40] }
}

const fn button(what: What, scope: Scope, label: &'static str, at: [i32; 4], help: &'static str) -> Widget {
    Widget { what, scope, kind: Kind::Button, label, help, at }
}

const fn tab(what: What, label: &'static str, x: i32, w: i32, help: &'static str) -> Widget {
    Widget { what, scope: Scope::Global, kind: Kind::Tab, label, help, at: [x, 50, w, 24] }
}

const WIDGETS: &[Widget] = &[
    // --- Global top bar ---
    tab(What::TabHome, "HOME", 48, 62, "The launcher's home screen."),
    tab(What::TabGraphics, "GRAPHICS", 114, 92, "Upscaling, frame generation, frame cap, and display options."),
    tab(What::TabPerformance, "ADVANCED", 210, 94, "Defaults and launch overrides. The engine's own fine switches are in F1, in game."),
    tab(What::TabTools, "GAME & TOOLS", 308, 118, "Where the game is, shader preloading, logs, and the setup."),
    tab(What::TabMods, "MOD LOADER", 430, 108, "Mods: enable, order, conflicts. PC keys, drive mode and the FPS overlay."),
    tab(What::TabAbout, "ABOUT", 542, 66, "Who made what: credits and licences."),
    Widget { what: What::Minimize, scope: Scope::Global, kind: Kind::WinBtn, label: "\u{2014}", help: "Minimize the launcher.", at: [1078, 12, 30, 26] },
    Widget { what: What::Close, scope: Scope::Global, kind: Kind::WinBtn, label: "\u{2715}", help: "Save the settings and close the launcher.", at: [1110, 12, 30, 26] },
    // --- Home tab ---
    Widget { what: What::HomeSummary, scope: Scope::Tab(Tab::Home), kind: Kind::HomePill, label: "Profile", help: "Click to change the Graphics settings.", at: [22, 518, 700, 36] },
    // --- Graphics tab (also the setup's picture page) ---
    row(What::FsrOutput, Tab::Graphics, Kind::Step, "Output resolution", ROW_Y, "The size of the picture. 1440p is the default; 4K needs a much stronger graphics card. Shared with the F1 menu in game."),
    row(What::Fsr, Tab::Graphics, Kind::Step, "Upscaler", ROW_Y + PITCH, "FSR 4 (AMD RDNA 4 cards) or DLSS (GeForce RTX cards) in place of the game's own anti-aliasing. Lower profiles free up the graphics card, not the processor."),
    row(What::Framegen, Tab::Graphics, Kind::Switch, "Frame generation (2x)", ROW_Y + 2 * PITCH, "A frame made between each two of the game's: FSR 4's or DLSS's, with the upscaler picked above. Shared with the F1 menu in game."),
    row(What::Cap, Tab::Graphics, Kind::Step, "Frame cap", 302, "The game's frame rate. Can be changed in game (F1), and is kept."),
    row(What::Console, Tab::Graphics, Kind::Step, "Console", 302 + PITCH, "The console the game believes it runs on: it picks its resolution and memory by it."),
    row(What::Borderless, Tab::Graphics, Kind::Switch, "Borderless full screen", 302 + 2 * PITCH, "The picture over the whole screen, without a window frame."),
    row(What::RayTracing, Tab::Graphics, Kind::Switch, "Ray-traced lighting", 302 + 3 * PITCH, "The game's own ray-traced indirect light: better lit interiors, about half the frame rate. Off by default. F1 can also pick the card's hardware rays."),
    row(What::WeakPc, Tab::Graphics, Kind::Switch, "Weak PC preset", 302 + 4 * PITCH, "F1's ULTRA PERFORMANCE preset, for PCs that cannot play otherwise: the cheapest picture (Series S at 960x540), ray tracing off, less video memory, lighting estimates off. It looks a lot worse. It forces Series S, which greys out the FSR 4 rows. Shared with the F1 menu in game."),
    // --- Advanced tab ---
    button(What::Defaults, Scope::Tab(Tab::Performance), "RESTORE DEFAULTS", [LIST_X, 282, LIST_W, 38], "Everything as it is recommended: 1440p, FSR 4 Quality, frame generation 2x, no frame cap, ray tracing off. The game's place and the mods stay."),
    // --- Game & Tools tab ---
    button(What::Browse, Scope::Tab(Tab::Tools), "BROWSE", [518, ROW_Y, 112, 38], "Where the game is. Found by itself if this program is in the game's folder."),
    row(What::SkipIntro, Tab::Tools, Kind::Switch, "Skip starting movies", 222, "Skips the logos and intro movies until the world is first shown. Cutscenes in play always play."),
    button(What::Shaders, Scope::Tab(Tab::Tools), "PRELOAD USED", [LIST_X, 316, 300, 38], "Makes the shaders and pipelines you have met so far before playing, so they do not stutter next time. Not needed: the game makes them as it goes."),
    button(What::WarmAll, Scope::Tab(Tab::Tools), "PRELOAD ALL", [330, 316, 300, 38], "Makes every shader and pipeline ever recorded. Long the first time; goes on where it was stopped."),
    button(What::ToolsLogs, Scope::Tab(Tab::Tools), "OPEN LOGS FOLDER", [LIST_X, 408, 300, 38], "Opens the folder where run logs and launcher output are kept."),
    button(What::RunSetup, Scope::Tab(Tab::Tools), "RUN SETUP AGAIN", [330, 408, 300, 38], "Shows the first-run setup again: the game's place, the program beside it, the graphics files, the background, the shaders and the desktop shortcut. Your settings are kept."),
    // --- Mods tab ---
    button(What::PcPreset, Scope::Tab(Tab::Mods), "PC CONTROLS", [210, HEAD_Y + 2, 112, 24], "Preset: turns on the PC keys and mouse, the PC icons and the PC menus together."),
    button(What::Filter, Scope::Tab(Tab::Mods), "ALL CATEGORIES", [326, HEAD_Y + 2, 132, 24], "Shows one category of mods only; click again for the next, and back to all."),
    button(What::OpenMods, Scope::Tab(Tab::Mods), "OPEN FOLDER", [462, HEAD_Y + 2, 100, 24], "Opens the mods folder of your data folder. One folder for each mod: a mod.json (format 1 patches) or loose replacement files of the same size as the game's."),
    button(What::Rescan, Scope::Tab(Tab::Mods), "RESCAN", [566, HEAD_Y + 2, 64, 24], "Reads the mod folders and checks every mod against the game's files again."),
    // --- About tab ---
    row(What::AboutUs, Tab::About, Kind::Info, "SebastianVI", ROW_Y, "Made by Sebastian.\n\nWhat SebastianVI adds: the Mod Loader with built-in and installable mods; the custom in-game ESC menu with the full Settings; the PC keys and mouse layout; the cheat console; the first-run setup; this launcher's design; Romanian subtitles support; and the stability switches.\n\nSebastianVI runs the title on Windows from your own files. It contains none of the game."),
    row(What::AboutEngine, Tab::About, Kind::Info, "Engine base: Darner", ROW_Y + PITCH, "Darner, by TrustNo1 and its contributors.\ncodefloe.com/TrustNo1/Darner  \u{00b7}  GPL-3\n\nSebastianVI's engine is Darner's: the renderer, the performance work, and FSR 4 with frame generation on AMD cards.\n\nEveryone who wrote it is named in the CREDITS file of the source."),
    row(What::AboutLauncher, Tab::About, Kind::Info, "Launcher and Mod Loader base: ReVIctory", ROW_Y + 2 * PITCH, "ReVIctory, by ReTerryDavis.\ngithub.com/ReTerryDavis/ReVIctory  \u{00b7}  GPL-3\n\nThe launcher and the Mod Loader started from ReVIctory's. Kept from it: the way the choices are saved, the jobs behind PLAY and the preloads, the mod format, the patch composer and the conflict checks. Changed or added by SebastianVI: this design, the pages and their texts, the built-in mods, the first-run setup, and the fit to this engine."),
    row(What::AboutUpstream, Tab::About, Kind::Info, "VIctory and VIctory-Belobug-AMD", ROW_Y + 3 * PITCH, "VIctory, by Marvisak and its contributors: the project all of this grew from.\n\nVIctory-Belobug-AMD, by Belobug: the key system (the PC keys and the drive mode), the file overlay the mods are loaded through, and the AMD renderer work.\ngithub.com/Belobug/VIctory-Belobug-AMD"),
    row(What::AboutAmd, Tab::About, Kind::Info, "AMD FidelityFX SDK", ROW_Y + 4 * PITCH, "FSR 4 upscaling and frame generation are AMD's FidelityFX SDK 2.4.0.\n\nCopyright (C) Advanced Micro Devices, Inc. Used under its MIT licence: AMD's own signed files, unchanged, are written into your data folder with their LICENSE.txt."),
    row(What::AboutLicence, Tab::About, Kind::Info, "Licence", ROW_Y + 5 * PITCH, "SebastianVI is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.\n\nIt is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the LICENSE file of the source for the details."),
    // --- First-run setup ---
    button(What::SetupBrowse, Scope::Tab(Tab::SetupGame), "BROWSE", [518, ROW_Y, 112, 38], "SebastianVI runs the title from your own files. It looks beside itself, at every drive's root and in the usual game folders; BROWSE picks another place. Nothing of the game is changed."),
    row(What::TaskProgram, Tab::SetupRun, Kind::Task, "SebastianVI in the game's folder", ROW_Y, "This program is copied beside the game, so one file is all there is to keep. Where the folder cannot be written, it stays where it is and works from there."),
    row(What::TaskData, Tab::SetupRun, Kind::Task, "Data folder and graphics files", ROW_Y + PITCH, "Your data folder (settings, saves, mods, logs, caches) and AMD's FidelityFX files for FSR 4 and frame generation. Files already there are never written over."),
    row(What::TaskArt, Tab::SetupRun, Kind::Task, "Background from your game files", ROW_Y + 2 * PITCH, "The launcher's background is taken from the splash picture in your own game folder and kept in your data folder. Without it the launcher keeps its plain look."),
    row(What::TaskShaders, Tab::SetupRun, Kind::Task, "Translate shaders and build pipelines", ROW_Y + 3 * PITCH, "Translates every shader and makes every known pipeline before the first start, so the game does not stutter on them. Long the first time. CANCEL keeps what was made, and it goes on from there at the next preload or PLAY."),
    row(What::TaskShortcut, Tab::SetupRun, Kind::Task, "Desktop shortcut", ROW_Y + 4 * PITCH, "A SebastianVI shortcut on your desktop."),
    // --- Global bottom bar ---
    Widget { what: What::StatusArea, scope: Scope::Global, kind: Kind::BottomLink, label: "System status", help: "Click to open Game & Tools or locate the game executable.", at: [LIST_X, 582, 850, 58] },
    button(What::Play, Scope::Global, "PLAY", [896, 586, 234, 48], "Starts the game. This window comes back when it ends."),
];

/// The setup's tasks in the order of their rows.
const TASKS: [What; 5] = [What::TaskProgram, What::TaskData, What::TaskArt, What::TaskShaders, What::TaskShortcut];

/// How a task of the setup stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Task {
    Pending,
    /// An optional one, switched off.
    Off,
    Working,
    Done(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Ready,
    Running,
    Finished,
}

/// The first-run setup while it is shown.
#[derive(Clone, Debug)]
struct Setup {
    display: Display,
    /// The video card's make, which the fresh picture follows too.
    gpu: Gpu,
    /// NVIDIA's files for DLSS are found (else the setup says to fetch them, on an NVIDIA card).
    dlss: bool,
    /// No settings file yet: the picture was picked for the monitor. Else it is the user's own.
    fresh: bool,
    /// How many copies of the game were found.
    found: usize,
    tasks: [Task; 5],
    phase: Phase,
    /// The copy made beside the game, to go on in.
    installed: Option<PathBuf>,
}

/// The user's own background, scaled once to cover the window (0 without one), and its size.
static BACKGROUND: AtomicUsize = AtomicUsize::new(0);
static BACKGROUND_SIZE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// A preload was cancelled: the next PLAY starts the game without one.
static SKIP_PRELOAD: AtomicBool = AtomicBool::new(false);
/// Tests: draw as on a machine without the user's picture and faces.
static PLAIN: AtomicBool = AtomicBool::new(false);

fn decode_bitmap(bytes: &[u8]) -> (usize, u32, u32) {
    // SAFETY: `SHCreateMemStream` copies `bytes` into an in-memory COM IStream;
    // GDI+ decodes the image and takes its own ref if needed, then we release ours.
    unsafe {
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() {
            return (0, 0, 0);
        }
        let mut bmp: *mut GpBitmap = null_mut();
        let ok = GdipCreateBitmapFromStream(stream, &mut bmp) == Ok && !bmp.is_null();
        // Release our IStream reference (COM IUnknown::Release is vtable slot 2).
        let vtbl = *(stream as *const *const *const c_void);
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        release(stream);
        if !ok {
            return (0, 0, 0);
        }
        let (mut w, mut h) = (0u32, 0u32);
        GdipGetImageWidth(bmp.cast(), &mut w);
        GdipGetImageHeight(bmp.cast(), &mut h);
        (bmp as usize, w, h)
    }
}

/// Reads the user's background (again, after the setup has put one there).
fn load_background() {
    if let Some(bytes) = home().ok().and_then(|h| setup::background(&h)).and_then(|p| std::fs::read(p).ok()) {
        set_background(&bytes);
    }
}

/// `bytes` (a PNG or JPEG file's) as the background.
fn set_background(bytes: &[u8]) {
    let (picture, w, h) = decode_bitmap(bytes);
    if picture == 0 || w == 0 || h == 0 {
        return;
    }
    // Scaled once to cover the window, so a repaint does not scale a large picture again.
    let (win_w, win_h) = (px(WIDTH), px(HEIGHT));
    let scale = (win_w as f64 / f64::from(w)).max(win_h as f64 / f64::from(h));
    let (cover_w, cover_h) = ((f64::from(w) * scale).ceil() as i32, (f64::from(h) * scale).ceil() as i32);
    // SAFETY: a bitmap of ours drawn into through its own graphics, which is released; the decoded picture too.
    unsafe {
        let mut scaled: *mut GpBitmap = null_mut();
        let mut graphics = null_mut();
        // 0xE200B: 32 bits with premultiplied alpha.
        if GdipCreateBitmapFromScan0(cover_w, cover_h, 0, 0xE200B, null(), &mut scaled) == Ok
            && GdipGetImageGraphicsContext(scaled.cast(), &mut graphics) == Ok
        {
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            GdipDrawImageRectI(graphics, picture as *mut GpImage, 0, 0, cover_w, cover_h);
            GdipDeleteGraphics(graphics);
            BACKGROUND_SIZE[0].store(cover_w as u32, Ordering::Relaxed);
            BACKGROUND_SIZE[1].store(cover_h as u32, Ordering::Relaxed);
            let old = BACKGROUND.swap(scaled as usize, Ordering::AcqRel);
            if old != 0 {
                GdipDisposeImage(old as *mut GpImage);
            }
        }
        GdipDisposeImage(picture as *mut GpImage);
    }
}

fn background() -> usize {
    if PLAIN.load(Ordering::Relaxed) { 0 } else { BACKGROUND.load(Ordering::Acquire) }
}

/// The faces of the text, by use.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    Body,
    Bold,
    /// The tab strip, buttons and small capitals.
    Tab,
    /// Headings.
    Heavy,
}

/// The game's own faces, where the user's machine has them extracted (`ui-fonts` in the
/// data folder; never in the program), and Windows' faces otherwise.
const GAME_FACES: [&str; 4] = ["gta_art_deco_regular", "gta_art_deco_bold", "gta_art_deco_condensed_bold", "gta_art_deco_condensed_heavy"];
const OWN_FACES: [(&str, i32); 4] = [("Segoe UI", 400), ("Segoe UI", 600), ("Bahnschrift Condensed", 600), ("Bahnschrift Condensed", 700)];

fn face(f: Face) -> (Vec<u16>, i32) {
    static LOADED: OnceLock<[bool; 4]> = OnceLock::new();
    let loaded = LOADED.get_or_init(|| {
        GAME_FACES.map(|name| {
            let Result::Ok(home) = home() else { return false };
            let file = home.join("ui-fonts").join(format!("{name}.ttf"));
            // shortcut: a face is asked for by its file's name, which is the name inside the
            // extracted files; a renamed file would need its name table read.
            // SAFETY: a NUL-terminated path; the face is this process's alone.
            file.is_file() && unsafe { AddFontResourceExW(wide(&file.to_string_lossy()).as_ptr(), FR_PRIVATE, null()) } > 0
        })
    });
    let i = f as usize;
    if loaded[i] && !PLAIN.load(Ordering::Relaxed) { (wide(GAME_FACES[i]), 400) } else { (wide(OWN_FACES[i].0), OWN_FACES[i].1) }
}

struct State {
    choices: Choices,
    tab: Tab,
    hot: Option<usize>,
    /// Last focused/hovered setting on the active page (drives both the white selection bar
    /// and the right-hand inspector).
    selected: Option<usize>,
    status: String,
    cache: CacheHealth,
    progress: Option<Progress>,
    mods: ModList,
    /// The option or preset of the details under the pointer.
    hot_detail: Option<DetailHit>,
    /// The first-run setup, while it is shown.
    setup: Option<Setup>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static DPI: AtomicU32 = AtomicU32::new(96);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f)
}

fn px(v: i32) -> i32 {
    v * DPI.load(Ordering::Relaxed) as i32 / 96
}

fn scale() -> f32 {
    DPI.load(Ordering::Relaxed) as f32 / 96.0
}

fn colour(rgb: u32) -> COLORREF {
    (rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16
}

fn first_inspectable(tab: Tab) -> Option<usize> {
    WIDGETS.iter().position(|w| {
        w.scope == Scope::Tab(tab) && matches!(w.kind, Kind::Step | Kind::Switch | Kind::Info | Kind::Task | Kind::Button)
    })
}

/// The texts a [`Kind::Step`] goes through, and which is shown.
fn values(what: What, c: &Choices) -> (Vec<String>, usize) {
    let fixed = |names: &[&str], at: usize| (names.iter().map(|n| (*n).to_owned()).collect(), at);
    match what {
        What::Fsr => {
            let out = OUTPUTS[c.output.min(OUTPUTS.len() - 1)].1;
            ((0..PROFILES.len()).map(|i| profile_label(i, out)).collect(), c.fsr)
        }
        What::FsrOutput => fixed(&OUTPUTS.map(|(_, _, name)| name), c.output),
        What::Console => fixed(&["Xbox Series X", "Xbox Series S"], usize::from(c.series_s)),
        What::Cap => {
            let near = |v: &str| matches!((v.parse::<f64>(), c.cap.parse::<f64>()), (Result::Ok(a), Result::Ok(b)) if (a - b).abs() < 0.05);
            match CAPS.iter().position(|(v, _)| near(v)) {
                Some(at) => fixed(&CAPS.map(|(_, name)| name), at),
                // One the menu in the game was set to.
                None => {
                    let mut all: Vec<String> = CAPS.iter().map(|(_, n)| (*n).to_owned()).collect();
                    let ms = c.cap.parse::<f64>().unwrap_or(0.0);
                    all.push(format!("{:.0} fps", 1000.0 / ms.max(1.0)));
                    let at = all.len() - 1;
                    (all, at)
                }
            }
        }
        _ => (Vec::new(), 0),
    }
}

fn choose(what: What, at: usize, c: &mut Choices) {
    match what {
        What::Fsr => c.fsr = at.min(PROFILES.len() - 1),
        What::FsrOutput => c.output = at.min(OUTPUTS.len() - 1),
        What::Console => c.series_s = at == 1,
        What::Cap => {
            if let Some((v, _)) = CAPS.get(at) {
                c.cap = (*v).to_owned();
            }
        }
        _ => {}
    }
}

fn switch_of(what: What, c: &mut Choices) -> Option<&mut bool> {
    Some(match what {
        What::Framegen => &mut c.framegen,
        What::Borderless => &mut c.borderless,
        What::RayTracing => &mut c.ray_tracing,
        What::WeakPc => &mut c.weak,
        What::SkipIntro => &mut c.skip_intro,
        _ => return None,
    })
}

/// Whether it can be used: some need the upscaler, some nothing running
/// (except `Play`, which acts as `CANCEL` while a build/warm progress job runs).
fn usable(what: What, c: &Choices, has_progress: bool) -> bool {
    match what {
        What::Fsr | What::FsrOutput => !c.no_pc_fsr(),
        What::Framegen => !c.no_pc_fsr() && c.fsr != 0,
        What::Play => !BUSY.load(Ordering::Acquire) || has_progress,
        What::Shaders | What::WarmAll | What::RunSetup => !BUSY.load(Ordering::Acquire),
        _ => true,
    }
}

fn cache_summary(health: CacheHealth) -> (String, u32) {
    match health {
        CacheHealth::Checking => ("Checking cache...".into(), SUBTEXT),
        CacheHealth::Cold => ("Cache empty: the first start makes shaders as it goes".into(), AMBER),
        CacheHealth::NeedsWork(_) => ("Not preloaded for these settings yet: PLAY preloads first".into(), AMBER),
        CacheHealth::Warm(c) => {
            if c.used_total > 0 {
                (format!("{} shader and {} pipeline files cached", fmt_num(c.shaders_count), fmt_num(c.used_total)), TEAL)
            } else {
                (format!("{} shaders cached, no pipelines yet", fmt_num(c.shaders_count)), TEAL)
            }
        }
    }
}

fn short_profile_summary(c: &Choices) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(["1440P FROM A 1080P SCENE", "1440P", "4K"][c.output.min(2)].into());
    let fsr_on = c.fsr != 0 && !c.no_pc_fsr();
    if !fsr_on {
        parts.push("NATIVE".into());
    } else {
        parts.push(PROFILES[c.fsr.min(PROFILES.len() - 1)].1.to_ascii_uppercase());
    }
    if c.framegen && fsr_on {
        parts.push("FRAME GEN 2X".into());
    }
    let (caps, cap_i) = values(What::Cap, c);
    if let Some(cap) = caps.get(cap_i) {
        parts.push(cap.to_ascii_uppercase());
    }
    if c.ray_tracing {
        parts.push("RAY TRACING".into());
    }
    parts.join("   \u{00b7}   ")
}

/// The shapes and text of one painting pass. Places are in 96-DPI units.
struct Canvas {
    graphics: *mut GpGraphics,
    dc: HDC,
}

impl Canvas {
    fn brush(&self, argb: u32, f: impl FnOnce(*mut GpBrush)) {
        let mut brush = null_mut();
        // SAFETY: a brush of ours, used and released.
        unsafe {
            GdipCreateSolidFill(argb, &mut brush);
            f(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }

    fn pen(&self, width: f32, argb: u32, f: impl FnOnce(*mut GpPen)) {
        let mut pen = null_mut();
        // SAFETY: a pen of ours, used and released.
        unsafe {
            GdipCreatePen1(argb, width * scale(), UnitPixel, &mut pen);
            f(pen);
            GdipDeletePen(pen);
        }
    }

    fn path(&self, at: [i32; 4], radius: i32, f: impl FnOnce(*mut GpPath)) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let r = (px(radius) as f32).min(w / 2.0).min(h / 2.0);
        let mut path = null_mut();
        // SAFETY: a path of ours, closed, used and released.
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut path);
            if r <= 0.5 {
                GdipAddPathRectangle(path, x, y, w, h);
            } else {
                let d = r * 2.0;
                GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
            }
            f(path);
            GdipDeletePath(path);
        }
    }

    fn fill(&self, at: [i32; 4], argb: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        // SAFETY: a live canvas.
        self.brush(argb, |b| unsafe {
            GdipFillRectangle(self.graphics, b, x, y, w, h);
        });
    }

    fn round(&self, at: [i32; 4], radius: i32, argb: u32) {
        // SAFETY: a live canvas and path.
        self.path(at, radius, |path| self.brush(argb, |b| unsafe {
            GdipFillPath(self.graphics, b, path);
        }));
    }

    fn stroke(&self, at: [i32; 4], radius: i32, width: f32, argb: u32) {
        // SAFETY: a live canvas and path.
        self.path(at, radius, |path| self.pen(width, argb, |p| unsafe {
            GdipDrawPath(self.graphics, p, path);
        }));
    }

    fn line(&self, x1: i32, y1: i32, x2: i32, y2: i32, width: f32, argb: u32) {
        // SAFETY: a live canvas.
        self.pen(width, argb, |p| unsafe {
            GdipDrawLine(self.graphics, p, px(x1) as f32, px(y1) as f32, px(x2) as f32, px(y2) as f32);
        });
    }

    /// A rectangle filled from one colour to another: left to right, top to bottom, or from
    /// the bottom left corner to the top right (`from` and `to` as fractions of it).
    fn gradient(&self, at: [i32; 4], from: (f32, f32), to: (f32, f32), first: u32, last: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let (a, b) = (PointF { X: x + from.0 * w - 0.5, Y: y + from.1 * h }, PointF { X: x + to.0 * w + 0.5, Y: y + to.1 * h });
        let mut brush = null_mut();
        // SAFETY: a brush of ours on a live canvas.
        unsafe {
            GdipCreateLineBrush(&a, &b, first, last, WrapModeTileFlipXY, &mut brush);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    fn gradient_h(&self, at: [i32; 4], left: u32, right: u32) {
        self.gradient(at, (0.0, 0.0), (1.0, 0.0), left, right);
    }

    fn gradient_v(&self, at: [i32; 4], top: u32, bottom: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let (a, b) = (PointF { X: x, Y: y - 0.5 }, PointF { X: x, Y: y + h + 0.5 });
        let mut brush = null_mut();
        // SAFETY: a brush of ours on a live canvas.
        unsafe {
            GdipCreateLineBrush(&a, &b, top, bottom, WrapModeTileFlipXY, &mut brush);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    /// The Settings screen's ground: magenta purple, lighter at the top right.
    fn ground(&self, alpha: u32) {
        self.gradient([0, 0, WIDTH, HEIGHT], (0.0, 1.0), (1.0, 0.0), alpha << 24 | GROUND_LOW, alpha << 24 | GROUND_HIGH);
    }

    /// The selection bar of the game's menus: white, fading to the right.
    fn selection_bar(&self, at: [i32; 4]) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let (from, to) = (PointF { X: x - 0.5, Y: y }, PointF { X: x + w + 0.5, Y: y });
        let stops: [u32; 4] = [0xffffffff, 0xfaffffff, 0xb4f0e4f4, 0x86e2cce8];
        let pos: [f32; 4] = [0.0, 0.50, 0.76, 1.0];
        let mut brush = null_mut();
        // SAFETY: valid 4-stop preset blend on a live GDI+ linear gradient brush.
        unsafe {
            GdipCreateLineBrush(&from, &to, stops[0], stops[3], WrapModeTileFlipXY, &mut brush);
            GdipSetLinePresetBlend(brush, stops.as_ptr(), pos.as_ptr(), stops.len() as i32);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    fn circle(&self, cx: i32, cy: i32, r: i32, argb: u32) {
        let (cx, cy, r) = (px(cx) as f32, px(cy) as f32, px(r) as f32);
        // SAFETY: a live canvas.
        self.brush(argb, |b| unsafe {
            GdipFillEllipse(self.graphics, b, cx - r, cy - r, r * 2.0, r * 2.0);
        });
    }

    fn poly(&self, pts: &[(f32, f32)], argb: u32) {
        let s = scale();
        let poly: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x * s, Y: y * s }).collect();
        // SAFETY: the points' own count, on a live canvas.
        self.brush(argb, |b| unsafe {
            GdipFillPolygon(self.graphics, b, poly.as_ptr(), poly.len() as i32, FillModeAlternate);
        });
    }

    /// The slanted plate of the game's tabs and prompts: `at` leaning right by `lean`.
    fn slant(&self, at: [i32; 4], lean: i32, fill: u32, edge: u32) {
        let [x, y, w, h] = at.map(|v| v as f32);
        let l = lean as f32;
        let pts = [(x + l, y), (x + w, y), (x + w - l, y + h), (x, y + h)];
        self.poly(&pts, fill);
        if edge != 0 {
            let s = scale();
            let poly = pts.map(|(x, y)| PointF { X: x * s, Y: y * s });
            // SAFETY: four points on a live canvas.
            self.pen(1.0, edge, |p| unsafe {
                GdipDrawPolygon(self.graphics, p, poly.as_ptr(), 4);
            });
        }
    }

    /// A stepper's arrow: a thin open chevron, as the game draws them.
    fn chevron(&self, cx: i32, cy: i32, left: bool, argb: u32) {
        let s = scale();
        let (cx, cy, d) = (cx as f32 * s, cy as f32 * s, if left { 1.0 } else { -1.0 });
        let pts = [
            PointF { X: cx + d * 2.5 * s, Y: cy - 5.5 * s },
            PointF { X: cx - d * 3.0 * s, Y: cy },
            PointF { X: cx + d * 2.5 * s, Y: cy + 5.5 * s },
        ];
        // SAFETY: three points on a live canvas.
        self.pen(1.5, argb, |p| unsafe {
            GdipDrawLines(self.graphics, p, pts.as_ptr(), 3);
        });
    }

    /// The key of a prompt: a small white plate with the key's name.
    fn key(&self, x: i32, y: i32, name: &str, lit: bool) -> i32 {
        let w = (self.width(Face::Tab, name, 12) + 10).max(20);
        self.round([x, y, w, 18], 3, if lit { 0xffffffff } else { 0x6effffff });
        self.put(Face::Tab, name, [x, y, w, 18], 12, INK_DARK, LINE | DT_CENTER);
        w
    }

    /// The user's own background, covering the window.
    fn picture(&self, bitmap: usize) {
        let (w, h) = (BACKGROUND_SIZE[0].load(Ordering::Relaxed) as i32, BACKGROUND_SIZE[1].load(Ordering::Relaxed) as i32);
        // SAFETY: a bitmap kept for the process's life, on a live canvas.
        unsafe {
            GdipDrawImageRectI(self.graphics, bitmap as *mut GpImage, (px(WIDTH) - w) / 2, (px(HEIGHT) - h) / 2, w, h);
        }
    }

    fn font(&self, f: Face, size: i32) -> HFONT {
        let (name, weight) = face(f);
        // ClearType for text; plain smoothing for the large name, whose edges ClearType colours.
        let quality = if size >= 40 { 4 } else { 5 };
        // SAFETY: a NUL-terminated face name.
        unsafe { CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, quality, 0, name.as_ptr()) }
    }

    fn put(&self, f: Face, text: &str, at: [i32; 4], size: i32, rgb: u32, format: DRAW_TEXT_FORMAT) {
        let [x, y, w, h] = at.map(px);
        let mut rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let mut line = wide(text);
        line.pop();
        // SAFETY: a font of ours, restored and deleted; `line` has `line.len()` UTF-16 units.
        unsafe {
            let font = self.font(f, size);
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, colour(rgb));
            DrawTextW(self.dc, line.as_mut_ptr(), line.len() as i32, &mut rect, format | DT_NOPREFIX);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }

    /// How wide `text` is, in 96-DPI units.
    fn width(&self, f: Face, text: &str, size: i32) -> i32 {
        let mut line = wide(text);
        line.pop();
        let mut extent = SIZE::default();
        // SAFETY: a font of ours, restored and deleted; `line` has `line.len()` UTF-16 units.
        unsafe {
            let font = self.font(f, size);
            let old = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, line.as_ptr(), line.len() as i32, &mut extent);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
        extent.cx * 96 / DPI.load(Ordering::Relaxed) as i32
    }

    /// Body text; from weight 600 on, the bold face.
    fn text(&self, text: &str, at: [i32; 4], size: i32, weight: i32, rgb: u32, format: DRAW_TEXT_FORMAT) {
        self.put(if weight >= 600 { Face::Bold } else { Face::Body }, text, at, size, rgb, format);
    }

    /// A heading, in capitals.
    fn head(&self, text: &str, at: [i32; 4], size: i32, rgb: u32, format: DRAW_TEXT_FORMAT) {
        self.put(Face::Heavy, &text.to_uppercase(), at, size, rgb, format);
    }

    /// Small capitals: tabs, buttons, notes.
    fn caps(&self, text: &str, at: [i32; 4], size: i32, rgb: u32, format: DRAW_TEXT_FORMAT) {
        self.put(Face::Tab, &text.to_uppercase(), at, size, rgb, format);
    }
}

const LINE: DRAW_TEXT_FORMAT = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;

fn arrow() -> *mut c_void {
    // SAFETY: a stock cursor.
    unsafe { LoadCursorW(null_mut(), IDC_ARROW) }
}

fn tab_of(what: What) -> Option<Tab> {
    match what {
        What::TabHome => Some(Tab::Home),
        What::TabGraphics => Some(Tab::Graphics),
        What::TabPerformance => Some(Tab::Performance),
        What::TabTools => Some(Tab::Tools),
        What::TabMods => Some(Tab::Mods),
        What::TabAbout => Some(Tab::About),
        _ => None,
    }
}

/// The page's heading, as the game's Settings screen writes its own.
fn heading(c: &Canvas, text: &str, y: i32) {
    c.head(text, [LIST_X, y, LIST_W, 28], 21, INK, LINE);
}

fn draw_top_bar(c: &Canvas, s: &State) {
    let title = if s.setup.is_some() { format!("{BRAND} SETUP") } else { BRAND.to_owned() };
    c.head(&title, [LIST_X, 9, 500, 34], 27, INK, LINE);
    let after = LIST_X + c.width(Face::Heavy, &title.to_uppercase(), 27) + 12;
    c.put(Face::Tab, concat!("v", env!("CARGO_PKG_VERSION")), [after, 16, 120, 22], 13, FAINT, LINE);

    if let Some(setup) = &s.setup {
        // The setup's pages in place of the tabs: where it is, not somewhere to go.
        let at = match (s.tab, setup.phase) {
            (Tab::SetupGame, _) => 0,
            (Tab::Graphics, _) => 1,
            (_, Phase::Finished) => 3,
            _ => 2,
        };
        let mut x = LIST_X;
        for (i, label) in ["1   GAME", "2   DISPLAY", "3   INSTALL", "4   DONE"].iter().enumerate() {
            let w = c.width(Face::Tab, label, 15) + 30;
            let (fill, edge, fg) = if i == at { (0xffffffff, 0, INK_DARK) } else { (0x22ffffff, BORDER_ARGB, if i < at { INK } else { FAINT }) };
            c.slant([x, 50, w, 24], 7, fill, edge);
            c.put(Face::Tab, label, [x, 50, w, 24], 15, fg, LINE | DT_CENTER);
            x += w + 4;
        }
    } else {
        c.key(LIST_X, 53, "Q", true);
        let mut end = 0;
        for (n, w) in WIDGETS.iter().enumerate().filter(|(_, w)| w.kind == Kind::Tab) {
            let (selected, hot) = (tab_of(w.what) == Some(s.tab), s.hot == Some(n));
            let (fill, edge, fg) = if selected {
                (0xffffffff, 0, INK_DARK)
            } else {
                (if hot { 0x46ffffff } else { 0x22ffffff }, BORDER_ARGB, INK)
            };
            c.slant(w.at, 7, fill, edge);
            c.put(Face::Tab, w.label, w.at, 15, fg, LINE | DT_CENTER);
            end = w.at[0] + w.at[2];
        }
        c.key(end + 6, 53, "E", true);
    }

    for (n, w) in WIDGETS.iter().enumerate().filter(|(_, w)| w.kind == Kind::WinBtn) {
        let hot = s.hot == Some(n);
        if hot {
            c.round(w.at, 3, if w.what == What::Close { 0xe800_0000 | CLOSE_HOT } else { 0x30ffffff });
        }
        c.text(w.label, w.at, 13, 600, if hot { 0xffffff } else { SUBTEXT }, LINE | DT_CENTER);
    }
}

fn draw_home(c: &Canvas, s: &State) {
    if background() != 0 {
        // The user's picture, with the top and the bottom quietened for the text on them.
        c.gradient_v([0, 0, WIDTH, TOP_H], 0xf41c1226, 0xb41c1226);
        c.gradient_v([0, TOP_H, WIDTH, 70], 0xb41c1226, 0x001c1226);
        c.gradient_v([0, BOTTOM_Y - 150, WIDTH, 150], 0x001c1226, 0xe61c1226);
        c.fill([0, BOTTOM_Y, WIDTH, BOTTOM_H], 0xe61c1226);
    } else {
        // No picture of the user's: the name, large.
        let y = TOP_H + (BOTTOM_Y - TOP_H) / 2 - 86;
        c.head(BRAND, [0, y, WIDTH, 120], 112, INK, LINE | DT_CENTER);
        let w = 430;
        c.gradient_h([(WIDTH - w) / 2, y + 126, w / 2, 2], PINK, 0xff00_0000 | PINK);
        c.gradient_h([WIDTH / 2, y + 126, w / 2, 2], 0xff00_0000 | PINK, PINK);
        c.caps("Play the title on Windows from your own files", [0, y + 140, WIDTH, 26], 17, SUBTEXT, LINE | DT_CENTER);
    }

    // What a start gets, on one line above the dock.
    if let Some((n, pill)) = WIDGETS.iter().enumerate().find(|(_, w)| w.what == What::HomeSummary) {
        let hot = s.hot == Some(n);
        let missing_exe = !Path::new(&s.choices.exe).is_file();
        let text = if missing_exe { "CHOOSE THE GAME'S EXECUTABLE TO PLAY   \u{00b7}   CLICK TO BROWSE".to_owned() } else { short_profile_summary(&s.choices) };
        let w = (c.width(Face::Tab, &text, 15) + 44).min(pill.at[2]);
        let at = [pill.at[0], pill.at[1], w, pill.at[3]];
        c.slant(at, 9, if hot { 0xffffffff } else { 0x2effffff }, if hot { 0 } else { BORDER_ARGB });
        c.fill([at[0] + 13, at[1] + 9, 3, at[3] - 18], 0xff00_0000 | if missing_exe { AMBER } else { PINK });
        let fg = if hot { INK_DARK } else if missing_exe { AMBER } else { INK };
        c.put(Face::Tab, &text, [at[0] + 26, at[1], w - 40, at[3]], 15, fg, LINE);
    }
}

/// The right-hand side: the selected row's name, a pink rule, what it does, and its facts.
fn side_title(c: &Canvas, title: &str) {
    c.head(title, [SIDE_X, HEAD_Y, SIDE_W, 28], 21, INK, LINE);
    c.gradient_h([SIDE_X, HEAD_Y + 33, SIDE_W * 6 / 10, 2], 0xff00_0000 | PINK_HOT, 0x96000000 | PINK);
    c.gradient_h([SIDE_X + SIDE_W * 6 / 10, HEAD_Y + 33, SIDE_W * 4 / 10, 2], 0x96000000 | PINK, PINK);
}

fn draw_inspector(c: &Canvas, s: &State, active_idx: Option<usize>) {
    let (x, w) = (SIDE_X, SIDE_W);
    let Some(wgt) = active_idx.and_then(|i| WIDGETS.get(i)) else {
        return;
    };
    side_title(c, wgt.label);

    // What it does. (The About page's texts are long; the rest are a few lines.)
    let long = wgt.kind == Kind::Info;
    c.text(wgt.help, [x, HEAD_Y + 48, w, if long { 400 } else { 130 }], 14, 400, SUBTEXT, DT_WORDBREAK);
    if long {
        return;
    }

    let mut meta: Vec<(&str, String, u32)> = Vec::new();
    match wgt.what {
        What::Fsr | What::FsrOutput | What::Framegen | What::Console | What::Borderless | What::RayTracing | What::WeakPc => {
            if s.choices.no_pc_fsr() && wgt.what != What::WeakPc {
                meta.push(("REQUIRES", "Xbox Series X mode".into(), AMBER));
            } else {
                meta.push(("IN-GAME SYNC", "Shared with the F1 menu".into(), PINK));
            }
        }
        What::Cap => {
            meta.push(("IN-GAME SYNC", "Shared with the F1 menu".into(), PINK));
        }
        What::SkipIntro => {
            meta.push(("SCOPE", "Until the world is first shown".into(), TEAL));
            meta.push(("CUTSCENES", "Preserved".into(), SUBTEXT));
        }
        What::Browse | What::SetupBrowse | What::Shaders | What::WarmAll | What::ToolsLogs | What::RunSetup => {
            let found = Path::new(&s.choices.exe).is_file();
            meta.push(("GAME", if found { "Located".into() } else { "Not selected".into() }, if found { TEAL } else { AMBER }));
            match s.cache {
                CacheHealth::Checking => {
                    meta.push(("SHADERS", "Checking...".into(), SUBTEXT));
                }
                CacheHealth::Cold => {
                    meta.push(("SHADERS", "None cached yet".into(), AMBER));
                }
                CacheHealth::NeedsWork(c) | CacheHealth::Warm(c) => {
                    meta.push(("SHADERS", format!("{} cached", fmt_num(c.shaders_count)), TEAL));
                    meta.push(("PIPELINE FILES", if c.used_total == 0 { "None yet".into() } else { fmt_num(c.used_total) }, if c.used_total == 0 { DIM } else { TEAL }));
                }
            }
        }
        _ => {}
    }
    if let Some(i) = TASKS.iter().position(|t| *t == wgt.what)
        && let Some(setup) = &s.setup
    {
        let (text, col) = task_text(&setup.tasks[i]);
        meta.push(("STATE", text, col));
    }
    if let Some(setup) = &s.setup
        && s.tab == Tab::Graphics
    {
        meta.push(("MONITOR", format!("{} x {} at {} Hz", setup.display.width, setup.display.height, setup.display.hz), INK));
        let card = match setup.gpu {
            Gpu::Rdna4 => "AMD RDNA 4: FSR 4 upscaling and frame generation",
            Gpu::OlderAmd => "AMD: FSR 3 frame generation (FSR 4 needs RDNA 4)",
            Gpu::Nvidia if setup.dlss => "NVIDIA: DLSS upscaling and frame generation",
            Gpu::Nvidia => "NVIDIA: DLSS needs Get-NVIDIA-DLSS.cmd (the game's own picture until then)",
            Gpu::Other => "Not recognised: the standard picture",
        };
        if setup.fresh {
            meta.push(("VIDEO CARD", card.into(), INK));
        }
        meta.push(("PICKED BY", if setup.fresh { "The setup, for this monitor".into() } else { "You: your settings are kept".into() }, if setup.fresh { PINK } else { TEAL }));
    }

    if wgt.kind == Kind::Step {
        let (all, at) = values(wgt.what, &s.choices);
        if let Some(cur) = all.get(at) {
            meta.push(("CURRENT", cur.clone(), INK));
        }
    } else if wgt.kind == Kind::Switch {
        let mut copy = s.choices.clone();
        let on = switch_of(wgt.what, &mut copy).is_some_and(|b| *b);
        meta.push(("STATE", if on { "Enabled".into() } else { "Disabled".into() }, if on { PINK } else { DIM }));
    }

    let mut ry = HEAD_Y + 190;
    if !meta.is_empty() {
        c.line(x, ry, x + w, ry, 1.0, HAIRLINE_ARGB);
    }
    ry += 12;
    for (k, v, col) in meta {
        c.caps(k, [x, ry, 140, 24], 14, DIM, LINE);
        c.text(&v, [x + 140, ry, w - 140, 24], 14, 600, col, LINE | DT_RIGHT);
        ry += 28;
    }

    // A hint at the foot of the inspector, by page.
    let footer_hint = match s.tab {
        Tab::Graphics if s.setup.is_some() => "Change anything you like here; it can all be changed later too.",
        Tab::Graphics => "Click a row to toggle or step. Right-click a stepper to step back.",
        Tab::Performance => "The engine's fine switches are in its F1 menu, in game.",
        Tab::Tools => "Enter starts the game.",
        Tab::Mods => "Click a row to switch it. Applies at the next start.",
        Tab::SetupRun if s.setup.as_ref().is_some_and(|u| u.phase == Phase::Ready) => "The last two steps are optional: click one to switch it off.",
        Tab::SetupRun => "",
        Tab::Home | Tab::About | Tab::SetupGame => "",
    };
    c.text(footer_hint, [x, BOTTOM_Y - 46, w, 34], 13, 400, FAINT, DT_WORDBREAK);
}

fn status_colour(status: Status) -> u32 {
    match status {
        Status::Ok => TEAL,
        Status::Conflict => AMBER,
        Status::Mismatch | Status::MissingFile => RED,
    }
}

/// How a task of the setup reads, and in which colour.
fn task_text(t: &Task) -> (String, u32) {
    match t {
        Task::Pending => ("Pending".into(), DIM),
        Task::Off => ("Skipped".into(), FAINT),
        Task::Working => ("Working...".into(), PINK),
        Task::Done(what) => (what.clone(), TEAL),
        Task::Failed(why) => (why.clone(), RED),
    }
}

/// The mod rows' parts: (first x, width) of the checkbox and the two arrows.
const CHECK_X: [i32; 2] = [32, 22];
const UP_X: [i32; 2] = [570, 24];
const DOWN_X: [i32; 2] = [598, 24];

/// The row of the list (as `ModList::view` lists them) under the pointer and the part of it.
fn mod_hit(m: &ModList, x: i32, y: i32) -> Option<(usize, Part)> {
    if !(LIST_X..LIST_X + LIST_W).contains(&x) || y < MOD_Y || y >= MOD_Y + MOD_H * MOD_ROWS as i32 {
        return None;
    }
    let n = m.scroll + ((y - MOD_Y) / MOD_H) as usize;
    let within = |p: [i32; 2]| (p[0]..p[0] + p[1]).contains(&x);
    let part = if within(CHECK_X) {
        Part::Check
    } else if within(UP_X) {
        Part::Up
    } else if within(DOWN_X) {
        Part::Down
    } else {
        Part::Row
    };
    (n < m.view().len()).then_some((n, part))
}

fn draw_mod_list(c: &Canvas, s: &State) {
    let m = &s.mods;
    let end = LIST_X + LIST_W;
    heading(c, "Mod Loader", HEAD_Y);
    for (label, x, w) in [("ON", 34, 24), ("#", 62, 30), ("MOD", 96, 200), ("VERSION", 372, 64), ("STATUS", 446, 100), ("ORDER", 572, 58)] {
        c.caps(label, [x, MOD_Y - 20, w, 18], 12, FAINT, LINE);
    }
    c.line(LIST_X, MOD_Y - 1, end, MOD_Y - 1, 1.0, HAIRLINE_ARGB);
    let view = m.view();
    for k in 0..MOD_ROWS {
        let Some(row) = view.get(m.scroll + k) else { break };
        let y = MOD_Y + k as i32 * MOD_H;
        let hot = m.hot.is_some_and(|(h, _)| h == m.scroll + k);
        let i = match *row {
            Row::Header { cat, on, total, collapsed } => {
                c.fill([LIST_X, y, LIST_W, MOD_H - 1], if hot { 0x34ffffff } else { 0x1affffff });
                let (cx, cy) = (LIST_X + 21, y + MOD_H / 2);
                if collapsed {
                    c.chevron(cx, cy, false, 0xff00_0000 | PINK);
                } else {
                    // (Open: the chevron points down.)
                    let (fx, fy) = (cx as f32, cy as f32);
                    c.poly(&[(fx - 5.0, fy - 3.0), (fx + 5.0, fy - 3.0), (fx, fy + 4.0)], 0xff00_0000 | PINK);
                }
                c.caps(cat, [62, y, 300, MOD_H], 16, INK, LINE);
                let note = if on == 0 { format!("none on of {total}") } else { format!("{on} of {total} on") };
                c.caps(&note, [366, y, end - 366 - 12, MOD_H], 13, if on == 0 { DIM } else { TEAL }, LINE | DT_RIGHT);
                continue;
            }
            Row::Item(i) => i,
        };
        let md = &m.mods[i];
        let on = m.enabled[i];
        let selected = m.focus && m.sel == Some(i);
        if selected {
            c.selection_bar([LIST_X, y, LIST_W, MOD_H]);
        } else {
            if hot {
                c.fill([LIST_X, y, LIST_W, MOD_H], 0x1cffffff);
            }
            c.line(LIST_X, y + MOD_H, end, y + MOD_H, 1.0, HAIRLINE_ARGB);
        }
        let ink = if selected { INK_DARK } else if on { INK } else { FAINT };
        let dim = if selected { ON_BAR_DIM } else { DIM };
        // Checkbox.
        let b = [CHECK_X[0] + 2, y + 8, 18, 18];
        if on {
            c.round(b, 4, 0xff00_0000 | PINK);
            c.line(b[0] + 4, b[1] + 9, b[0] + 8, b[1] + 13, 2.0, 0xff00_0000 | INK_DARK);
            c.line(b[0] + 8, b[1] + 13, b[0] + 14, b[1] + 5, 2.0, 0xff00_0000 | INK_DARK);
        } else {
            c.round(b, 4, if selected { 0x40221e2a } else { 0x24ffffff });
            c.stroke(b, 4, 1.0, if selected { 0x90221e2a } else { 0x70ffffff });
        }
        if !md.builtin() {
            c.text(&format!("{}", m.load_no(i)), [62, y, 30, MOD_H], 13, 400, dim, LINE);
        }
        c.text(&md.name, [96, y, 270, MOD_H], 15, if selected { 600 } else { 400 }, ink, LINE);
        c.text(if md.builtin() { "built-in" } else { &md.version }, [372, y, 68, MOD_H], 13, 400, dim, LINE);
        // Status: a dot and a word, in the status's colour while the mod is on.
        let status = m.status(i);
        let col = if selected { ON_BAR_DIM } else if on { status_colour(status) } else { FAINT };
        c.circle(451, y + MOD_H / 2, 4, 0xff00_0000 | if on { status_colour(status) } else { col });
        c.caps(status.label(), [462, y, 100, MOD_H], 13, col, LINE);
        // Load order arrows (within the category; the order itself is global).
        if md.builtin() {
            continue;
        }
        for (at, up, part) in [(UP_X, true, Part::Up), (DOWN_X, false, Part::Down)] {
            let usable = m.neighbour(i, up).is_some();
            let over = m.hot == Some((m.scroll + k, part)) && usable;
            if over {
                c.round([at[0], y + 5, at[1], 24], 4, if selected { 0x30221e2a } else { 0x40ffffff });
            }
            let col = if !usable { if selected { 0xb9aac4 } else { 0x8a7496 } } else { ink };
            let (cx, cy) = ((at[0] + at[1] / 2) as f32, (y + MOD_H / 2) as f32);
            let pts = if up { [(cx - 5.0, cy + 3.0), (cx + 5.0, cy + 3.0), (cx, cy - 4.0)] } else { [(cx - 5.0, cy - 3.0), (cx + 5.0, cy - 3.0), (cx, cy + 4.0)] };
            c.poly(&pts, 0xff00_0000 | col);
        }
    }
    if view.len() > MOD_ROWS {
        let track = MOD_H * MOD_ROWS as i32;
        let thumb = track * MOD_ROWS as i32 / view.len() as i32;
        let at = (track - thumb) * m.scroll as i32 / (view.len() - MOD_ROWS) as i32;
        c.round([end + 8, MOD_Y + at, 4, thumb], 2, 0x78ffffff);
    }
}

/// Where the details of mod `i` put its options (steppers) and presets (buttons),
/// and where the rest goes on: one layout for drawing and for clicks.
struct DetailLayout {
    options_label: Option<i32>,
    options: Vec<[i32; 4]>,
    presets_label: Option<i32>,
    presets: Vec<[i32; 4]>,
    next: i32,
}

const DETAIL_X: i32 = SIDE_X;
const DETAIL_W: i32 = SIDE_W;

fn detail_layout(m: &ModList, i: usize) -> DetailLayout {
    let raw = &m.raw[i];
    let mut y = HEAD_Y + 46 + 5 * 24 + 8;
    let mut l = DetailLayout { options_label: None, options: Vec::new(), presets_label: None, presets: Vec::new(), next: y };
    if !raw.options.is_empty() {
        l.options_label = Some(y);
        y += 22;
        for _ in raw.options.iter().take(4) {
            l.options.push([DETAIL_X, y, DETAIL_W, 28]);
            y += 30;
        }
        y += 4;
    }
    if !raw.presets.is_empty() && !raw.options.is_empty() {
        l.presets_label = Some(y);
        y += 22;
        for _ in raw.presets.iter().take(3) {
            l.presets.push([DETAIL_X, y, DETAIL_W, 26]);
            y += 30;
        }
        y += 4;
    }
    l.next = y;
    l
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DetailHit {
    /// Option `n`; whether the left arrow was hit.
    Step(usize, bool),
    Preset(usize),
}

fn detail_hit(m: &ModList, i: usize, x: i32, y: i32) -> Option<DetailHit> {
    let l = detail_layout(m, i);
    let inside = |r: &[i32; 4]| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y);
    if let Some(n) = l.options.iter().position(inside) {
        return Some(DetailHit::Step(n, (DETAIL_X + DETAIL_W - 50..DETAIL_X + DETAIL_W - 26).contains(&x)));
    }
    l.presets.iter().position(inside).map(DetailHit::Preset)
}

fn draw_mod_details(c: &Canvas, s: &State) {
    let (x, w) = (DETAIL_X, DETAIL_W);
    let m = &s.mods;
    let Some(i) = m.sel.filter(|&i| i < m.mods.len()) else { return };
    let md = &m.mods[i];
    side_title(c, &md.name);
    let status = m.status(i);
    let files = md.files();
    let count = md.patches.len();
    let bytes: u64 = files.values().map(|f| f.1).sum();
    let kind = if md.problem.is_some() {
        "Unreadable".to_owned()
    } else if md.patches.is_empty() && md.images.is_empty() {
        format!("{} loose file{}", md.loose.len(), if md.loose.len() == 1 { "" } else { "s" })
    } else {
        format!("{count} patch{} ({})", if count == 1 { "" } else { "es" }, size_text(bytes))
    };
    let version = if md.version.is_empty() { String::new() } else { format!("  \u{00b7}  v{}", md.version) };
    let meta = [
        ("CATEGORY", md.category_name().to_owned(), SUBTEXT),
        ("FOLDER", if md.builtin() { "Built into the launcher".to_owned() } else { format!("{}{version}", md.id) }, SUBTEXT),
        (
            "ENABLED",
            match (m.enabled[i], md.builtin()) {
                (true, false) => format!("Yes, load order #{} of {}", m.load_no(i), m.mods.iter().filter(|x| !x.builtin()).count()),
                (true, true) => "Yes".into(),
                _ => "No".into(),
            },
            if m.enabled[i] { PINK } else { DIM },
        ),
        ("STATUS", status.label().into(), status_colour(status)),
        ("CONTENT", if md.builtin() { "Launcher setting".to_owned() } else { kind }, INK),
    ];
    let mut ry = HEAD_Y + 46;
    for (k, v, col) in meta {
        c.caps(k, [x, ry, 110, 24], 14, DIM, LINE);
        c.text(&v, [x + 110, ry, w - 110, 24], 14, 600, col, LINE | DT_RIGHT);
        ry += 24;
    }
    let layout = detail_layout(m, i);
    let raw = &m.raw[i];
    let picked = m.picked(i);
    if let Some(ly) = layout.options_label {
        c.line(x, ly - 4, x + w, ly - 4, 1.0, HAIRLINE_ARGB);
        c.caps("OPTIONS", [x, ly, w, 20], 14, DIM, LINE);
        for (n, r) in layout.options.iter().enumerate() {
            let o = &raw.options[n];
            let hot = s.hot_detail == Some(DetailHit::Step(n, false)) || s.hot_detail == Some(DetailHit::Step(n, true));
            c.fill(*r, if hot { 0x34ffffff } else { 0x18ffffff });
            c.text(&o.label, [r[0] + 10, r[1], 170, r[3]], 14, 400, INK, LINE);
            let at = picked[n];
            let non_default = o.choices[at].id != o.default;
            c.text(&o.choices[at].label, [r[0] + 180, r[1], r[2] - 180 - 60, r[3]], 14, 600, if non_default { PINK } else { SUBTEXT }, LINE | DT_RIGHT);
            c.chevron(r[0] + r[2] - 38, r[1] + r[3] / 2, true, 0xff00_0000 | INK);
            c.chevron(r[0] + r[2] - 14, r[1] + r[3] / 2, false, 0xff00_0000 | INK);
        }
    }
    if let Some(ly) = layout.presets_label {
        let active = raw.active_preset(&m.chosen[i]);
        let name = match active {
            Some(p) => raw.presets[p].label.clone(),
            None => "Custom".to_owned(),
        };
        c.caps("PRESETS", [x, ly, 100, 20], 14, DIM, LINE);
        c.text(&name, [x + 100, ly, w - 100, 20], 13, 600, if active.is_some() { PINK } else { AMBER }, LINE | DT_RIGHT);
        for (n, r) in layout.presets.iter().enumerate() {
            let on = active == Some(n);
            let hot = s.hot_detail == Some(DetailHit::Preset(n));
            let (fill, fg) = if on || hot { (0xffffffff, INK_DARK) } else { (0x1effffff, INK) };
            c.fill(*r, fill);
            c.text(&raw.presets[n].label, [r[0] + 10, r[1], r[2] - 20, r[3]], 13, 600, fg, LINE);
        }
    }
    ry = layout.next;
    if md.builtin() {
        c.line(x, ry, x + w, ry, 1.0, HAIRLINE_ARGB);
        c.text(super::mods::builtin_help(&md.id), [x, ry + 10, w, 130], 13, 400, SUBTEXT, DT_WORDBREAK);
        c.text("Tick to enable. Applies at the next start.", [x, BOTTOM_Y - 30, w, 20], 13, 400, FAINT, LINE);
        return;
    }
    c.line(x, ry, x + w, ry, 1.0, HAIRLINE_ARGB);
    c.caps(&format!("FILES TOUCHED ({})", files.len()), [x, ry + 4, w, 20], 14, DIM, LINE);
    ry += 26;
    let shown = if layout.options_label.is_some() { 2 } else { 3 };
    for (file, (n, _)) in files.iter().take(shown) {
        let what = if md.patches.is_empty() && md.images.is_empty() { "whole file".to_owned() } else { format!("{n} patch{}", if *n == 1 { "" } else { "es" }) };
        c.text(file, [x, ry, w - 92, 18], 13, 400, SUBTEXT, LINE);
        c.text(&what, [x + w - 92, ry, 92, 18], 13, 400, DIM, LINE | DT_RIGHT);
        ry += 19;
    }
    if files.len() > shown {
        c.text(&format!("+ {} more", files.len() - shown), [x, ry, w, 18], 13, 400, DIM, LINE);
        ry += 19;
    }
    ry += 6;
    c.line(x, ry, x + w, ry, 1.0, HAIRLINE_ARGB);
    let mut notes: Vec<(String, u32)> = m.own[i].1.iter().map(|t| (t.clone(), RED)).collect();
    notes.extend(m.conflicts[i].iter().map(|t| (t.clone(), AMBER)));
    c.caps(if notes.is_empty() { "CONFLICTS" } else { "CONFLICTS & PROBLEMS" }, [x, ry + 4, w, 20], 14, DIM, LINE);
    ry += 26;
    if notes.is_empty() {
        let text = if m.enabled[i] { "None with the enabled mods." } else { "Switched off: not checked against the others." };
        c.text(text, [x, ry, w, 18], 13, 600, if m.enabled[i] { TEAL } else { DIM }, LINE);
    }
    let room = ((BOTTOM_Y - 38 - ry) / 16).max(1) as usize;
    let mut used = 0;
    for (n, (text, col)) in notes.iter().enumerate() {
        // About 56 characters fit a line.
        let lines = text.len().div_ceil(56).max(1);
        if used + lines > room {
            c.text(&format!("+ {} more", notes.len() - n), [x, ry + used as i32 * 16, w, 16], 13, 400, DIM, LINE);
            break;
        }
        c.text(text, [x, ry + used as i32 * 16, w, lines as i32 * 16], 13, 400, *col, DT_WORDBREAK);
        used += lines;
    }
    c.text("Tick to enable. Arrows set the load order.", [x, BOTTOM_Y - 30, w, 20], 13, 400, FAINT, LINE);
}

fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1 << 20)),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

/// A text field's frame (the field itself is a control of Windows over it).
fn field(c: &Canvas, at: [i32; 4]) {
    c.fill(at, 0xff00_0000 | FIELD_RGB);
    c.stroke(at, 0, 1.0, BORDER_ARGB);
}

fn draw_settings_stage(c: &Canvas, s: &State) {
    // Headings, notes and the frames of the text fields, by page.
    match s.tab {
        Tab::Graphics => {
            heading(c, "Upscaling & frame generation", HEAD_Y);
            heading(c, "Display & console", 268);
        }
        Tab::Performance => {
            heading(c, "Engine", HEAD_Y);
            c.text("SebastianVI runs the game with its tested settings. The engine's fine switches (lighting, memory, the stats panel, the controls) are in the F1 menu in game; what is picked there is kept, and the Graphics page here shows the same choices.", [LIST_X, ROW_Y, LIST_W, 90], 14, 400, SUBTEXT, DT_WORDBREAK);
            heading(c, "Presets", 248);
            heading(c, "Launch overrides", 344);
            field(c, [LIST_X, 378, LIST_W, 36]);
            c.text("Engine switches as NAME=value with semicolons between them, applied over all other settings.", [LIST_X, 420, LIST_W, 20], 13, 400, DIM, LINE);
        }
        Tab::Tools => {
            heading(c, "Game executable", HEAD_Y);
            field(c, [LIST_X, ROW_Y, 488, 38]);
            heading(c, "Before playing", 188);
            heading(c, "Shaders & pipeline cache", 282);
            let (summary, scol) = cache_summary(s.cache);
            c.text(&summary, [300, 284, LIST_X + LIST_W - 300, 24], 13, 600, scol, LINE | DT_RIGHT);
            heading(c, "Maintenance", 374);
        }
        Tab::Mods => {
            draw_mod_list(c, s);
        }
        Tab::About => {
            heading(c, "Credits", HEAD_Y);
            c.text(
                "SebastianVI is free software under the GNU General Public License, version 3 or later, and comes with no warranty. The LICENSE and CREDITS files of its source name everyone whose work it stands on.",
                [LIST_X, ROW_Y + 6 * PITCH + 18, LIST_W, 80],
                13,
                400,
                DIM,
                DT_WORDBREAK,
            );
        }
        Tab::SetupGame => {
            heading(c, "Where is the game?", HEAD_Y);
            field(c, [LIST_X, ROW_Y, 488, 38]);
            let found = s.setup.as_ref().map_or(0, |u| u.found);
            let (text, col) = if Path::new(&s.choices.exe).is_file() {
                (
                    match found {
                        0 | 1 => "Found. CONTINUE when this is the game you want to play.".to_owned(),
                        n => format!("Found. ({n} copies are on this PC: BROWSE picks another.)"),
                    },
                    TEAL,
                )
            } else {
                (format!("Not found by itself. BROWSE to {TITLE} in the game's folder."), AMBER)
            };
            c.text(&text, [LIST_X, ROW_Y + 50, LIST_W, 22], 14, 600, col, LINE);
            c.text(
                "SebastianVI runs the title on Windows from your own files: it needs a copy of the game that is yours, and changes nothing in it.",
                [LIST_X, ROW_Y + 84, LIST_W, 60],
                14,
                400,
                SUBTEXT,
                DT_WORDBREAK,
            );
        }
        Tab::SetupRun => {
            let done = s.setup.as_ref().is_some_and(|u| u.phase == Phase::Finished);
            heading(c, if done { "All set" } else { "Install" }, HEAD_Y);
            let note = match s.setup.as_ref().map(|u| u.phase) {
                Some(Phase::Finished) => "FINISH opens the launcher. PLAY is one click from there.",
                Some(Phase::Running) => "Working. The window can be minimized meanwhile.",
                _ => "INSTALL does these in order. Nothing of the game is changed.",
            };
            c.text(note, [LIST_X, ROW_Y + 5 * PITCH + 18, LIST_W, 24], 14, 400, SUBTEXT, LINE);
        }
        Tab::Home => return,
    }

    // Which widget is highlighted (hovered, else the remembered selection).
    let active_idx = s
        .hot
        .filter(|&i| WIDGETS[i].scope == Scope::Tab(s.tab))
        .or_else(|| s.selected.filter(|&i| WIDGETS[i].scope == Scope::Tab(s.tab)))
        .or_else(|| first_inspectable(s.tab));

    let mut choices = s.choices.clone();
    let has_progress = s.progress.is_some();
    for (n, w) in WIDGETS.iter().enumerate() {
        if w.scope != Scope::Tab(s.tab) {
            continue;
        }
        let on = usable(w.what, &s.choices, has_progress);
        let highlighted = active_idx == Some(n);
        let hot = on && s.hot == Some(n);
        let [x, y, wide, h] = w.at;
        let mid = y + h / 2;
        // A row: the selection bar under the selected one, a hairline under the others.
        let row = |c: &Canvas| {
            if highlighted {
                c.selection_bar(w.at);
            } else {
                c.line(x, y + h, x + wide - 16, y + h, 1.0, HAIRLINE_ARGB);
            }
        };
        let ink = if !on {
            if highlighted { ON_BAR_DIM } else { FAINT }
        } else if highlighted {
            INK_DARK
        } else {
            INK
        };

        match w.kind {
            Kind::Step => {
                row(c);
                c.text(w.label, [x + 11, y, 230, h], 15, 400, ink, LINE);
                let (all, at) = values(w.what, &s.choices);
                let value = all.get(at).map_or("", String::as_str);
                c.text(value, [x + 236, y, wide - 236 - 144, h], 15, 400, ink, LINE | DT_RIGHT);
                // "1 / 4", then the two arrows.
                let dim = if highlighted { ON_BAR_DIM } else { DIM };
                c.text(&format!("{}", at + 1), [x + wide - 134, y, 22, h], 15, 400, ink, LINE | DT_RIGHT);
                c.text("/", [x + wide - 108, y, 14, h], 15, 400, dim, LINE | DT_CENTER);
                c.text(&format!("{}", all.len().max(1)), [x + wide - 90, y, 22, h], 15, 400, ink, LINE);
                c.chevron(x + wide - 52, mid, true, 0xff00_0000 | ink);
                c.chevron(x + wide - 26, mid, false, 0xff00_0000 | ink);
            }
            Kind::Switch => {
                row(c);
                let set = switch_of(w.what, &mut choices).is_some_and(|b| *b);
                c.text(w.label, [x + 11, y, wide - 90, h], 15, 400, ink, LINE);
                switch(c, x + wide - 58, mid, set && on, highlighted);
            }
            Kind::Info => {
                row(c);
                c.text(w.label, [x + 11, y, wide - 40, h], 15, 400, ink, LINE);
                c.chevron(x + wide - 26, mid, false, 0xff00_0000 | ink);
            }
            Kind::Task => {
                row(c);
                c.text(w.label, [x + 11, y, 300, h], 15, 400, ink, LINE);
                let Some(setup) = &s.setup else { continue };
                let i = TASKS.iter().position(|t| *t == w.what).unwrap_or(0);
                let task = &setup.tasks[i];
                if setup.phase == Phase::Ready && i >= 3 {
                    switch(c, x + wide - 58, mid, *task != Task::Off, highlighted);
                } else {
                    let (text, col) = task_text(task);
                    let col = if highlighted { if matches!(task, Task::Failed(_)) { 0xb3263c } else { ON_BAR_DIM } } else { col };
                    c.caps(&text, [x + 316, y, wide - 316 - 16, h], 15, col, LINE | DT_RIGHT);
                }
            }
            Kind::Button => {
                let lit = (w.what == What::PcPreset && s.mods.pc_controls_on()) || (w.what == What::Filter && s.mods.filter.is_some());
                let label = match (w.what, s.mods.filter) {
                    (What::Filter, Some(f)) => f.to_uppercase(),
                    _ => w.label.to_owned(),
                };
                let (fill, edge, fg) = if !on {
                    (0x12ffffff, 0x1effffff, FAINT)
                } else if hot {
                    (0xffffffff, 0, INK_DARK)
                } else if lit {
                    (0x30ff86b2, 0xc000_0000 | PINK, PINK_HOT)
                } else {
                    (0x22ffffff, BORDER_ARGB, INK)
                };
                c.slant(w.at, if h >= 30 { 9 } else { 6 }, fill, edge);
                c.put(Face::Tab, &label, w.at, if h >= 30 { 16 } else { 14 }, fg, LINE | DT_CENTER);
            }
            _ => {}
        }
    }

    if s.tab == Tab::Mods && s.mods.focus && s.mods.sel.is_some() {
        draw_mod_details(c, s);
    } else {
        draw_inspector(c, s, active_idx);
    }
}

/// The pill switch of the game's menus, its left edge at `x` and its middle at `mid`.
fn switch(c: &Canvas, x: i32, mid: i32, set: bool, on_bar: bool) {
    let track = [x, mid - 10, 40, 20];
    c.round(track, 10, if set { 0xff00_0000 | PINK } else if on_bar { 0xff968ca0 } else { 0x46ffffff });
    c.circle(if set { x + 30 } else { x + 10 }, mid, 7, if set { 0xffffffff } else { 0xffe8e2ee });
}

fn draw_bottom_bar(c: &Canvas, s: &State) {
    c.fill([0, BOTTOM_Y, WIDTH, BOTTOM_H], 0x3a170f1e);
    c.line(0, BOTTOM_Y, WIDTH, BOTTOM_Y, 1.0, HAIRLINE_ARGB);

    // Left: how things stand (a headline, a few facts, one line of detail), or the job's progress.
    let exe_ok = Path::new(&s.choices.exe).is_file();
    let busy = BUSY.load(Ordering::Acquire);
    let is_error = s.status.starts_with("Ended with") || s.status.starts_with("Not started");
    let (dot_col, state_label, state_col) = if s.setup.is_some() {
        (PINK, "FIRST-RUN SETUP", INK)
    } else if busy {
        (PINK, "WORKING", PINK)
    } else if !exe_ok {
        (AMBER, "GAME MISSING", AMBER)
    } else if is_error {
        (AMBER, "LAST RUN ERROR", AMBER)
    } else {
        (TEAL, "READY TO PLAY", INK)
    };

    if let Some((n, area)) = WIDGETS.iter().enumerate().find(|(_, w)| w.what == What::StatusArea) {
        let [ax, ay, aw, _] = area.at;
        if let Some(p) = &s.progress {
            c.circle(ax + 5, ay + 11, 4, 0xff00_0000 | PINK);
            let heading = if p.steps > 1 { format!("STEP {}/{}   \u{00b7}   {}", p.step, p.steps, p.title) } else { p.title.clone() };
            c.caps(&heading, [ax + 18, ay, aw - 120, 22], 16, INK, LINE);
            let complete = p.total > 0 && p.done >= p.total;
            let pct_text = if p.total > 0 { format!("{}%", (p.done.min(p.total) * 100) / p.total) } else { "WORKING".to_owned() };
            c.caps(&pct_text, [ax + aw - 100, ay, 100, 22], 16, if complete { TEAL } else { PINK }, LINE | DT_RIGHT);

            // The bar: a thin track, filled as far as the job has come.
            let bar = [ax, ay + 28, aw, 6];
            c.round(bar, 3, 0x30ffffff);
            let fill_w = if p.total > 0 { (f64::from(aw) * (p.done.min(p.total) as f64 / p.total as f64)).round() as i32 } else { aw / 5 };
            if fill_w > 0 {
                let fill = [bar[0], bar[1], fill_w.clamp(6, aw), bar[3]];
                c.round(fill, 3, 0xff00_0000 | if complete { TEAL } else { PINK });
            }
            c.text(&p.detail, [ax, ay + 38, aw, 20], 13, 400, SUBTEXT, LINE);
        } else {
            let hot = s.hot == Some(n) && s.setup.is_none();
            if hot {
                c.fill(area.at, 0x12ffffff);
            }
            c.circle(ax + 5, ay + 13, 4, 0xff00_0000 | dot_col);
            c.caps(state_label, [ax + 18, ay + 2, 200, 22], 17, state_col, LINE);

            // A few facts after the headline.
            if s.setup.is_none() {
                let mut cx = ax + 18 + c.width(Face::Tab, state_label, 17) + 22;
                let cache = match s.cache {
                    CacheHealth::Checking => ("CHECKING CACHE", SUBTEXT),
                    CacheHealth::Cold => ("CACHE COLD", AMBER),
                    CacheHealth::NeedsWork(_) => ("PRELOAD NEEDED", AMBER),
                    CacheHealth::Warm(_) => ("CACHE READY", TEAL),
                };
                let mods_on = s.choices.mods_on.len();
                let mods = format!("{mods_on} MOD{}", if mods_on == 1 { "" } else { "S" });
                for (label, col) in [cache, (mods.as_str(), if mods_on > 0 { PINK } else { FAINT })] {
                    c.line(cx - 11, ay + 7, cx - 11, ay + 19, 1.0, BORDER_ARGB);
                    c.caps(label, [cx, ay + 2, 160, 22], 14, col, LINE);
                    cx += c.width(Face::Tab, label, 14) + 22;
                }
            }

            // The line of detail: hover help, a job's or a run's message, or how things stand.
            let has_live_msg = !s.status.is_empty() && s.status != "Ready." && !s.status.starts_with("Choose the game");
            let hovered_help = s
                .hot
                .map(|idx| &WIDGETS[idx])
                .filter(|w| s.setup.is_none() && w.what != What::StatusArea && (w.scope == Scope::Global || s.tab == Tab::Home))
                .map(|w| w.help);

            let (detail, detail_col): (String, u32) = if let Some(setup) = &s.setup {
                let text = match (s.tab, setup.phase) {
                    (Tab::SetupGame, _) => "Step 1 of 3: the game's place. Esc closes the setup.".to_owned(),
                    (Tab::Graphics, _) if setup.fresh && setup.gpu == Gpu::Nvidia && !setup.dlss => "Step 2 of 3: NVIDIA card found: DLSS needs Get-NVIDIA-DLSS.cmd (run it once, then DLSS turns on by itself). Esc goes back.".to_owned(),
                    (Tab::Graphics, _) if setup.fresh => format!("Step 2 of 3: the picture, picked for your {} x {} monitor at {} Hz. Esc goes back.", setup.display.width, setup.display.height, setup.display.hz),
                    (Tab::Graphics, _) => "Step 2 of 3: the picture. Your saved settings were found and are kept. Esc goes back.".to_owned(),
                    (_, Phase::Ready) => "Step 3 of 3: INSTALL puts everything in place. Esc goes back.".to_owned(),
                    (_, Phase::Running) => s.status.clone(),
                    (_, Phase::Finished) => "The setup is over. It can be run again from Game & Tools.".to_owned(),
                };
                (text, SUBTEXT)
            } else if let Some(help) = hovered_help {
                (help.to_owned(), DIM)
            } else if busy {
                (s.status.clone(), PINK)
            } else if is_error {
                (s.status.clone(), AMBER)
            } else if has_live_msg {
                (s.status.clone(), TEAL)
            } else if !exe_ok {
                (format!("Click here to locate {TITLE} and enable launch."), AMBER)
            } else if matches!(s.cache, CacheHealth::Cold | CacheHealth::NeedsWork(_)) {
                cache_summary(s.cache)
            } else {
                let overrides = extra(&s.choices.extra).len();
                let mut parts = vec!["FidelityFX 2.4.0".to_owned(), "In-game F1 sync active".to_owned()];
                if overrides > 0 {
                    parts.push(format!("{overrides} override{}", if overrides == 1 { "" } else { "s" }));
                } else {
                    parts.push("Game found".to_owned());
                }
                (parts.join("   \u{00b7}   "), SUBTEXT)
            };
            c.text(&detail, [ax, ay + 32, aw, 22], 13, 400, detail_col, LINE);
        }
    }

    // Far right: the one large button. PLAY, CANCEL while a job with progress runs, or the setup's next step.
    if let Some((n, w)) = WIDGETS.iter().enumerate().find(|(_, w)| w.what == What::Play) {
        let has_progress = s.progress.is_some();
        let on = hero_usable(s);
        let hot = on && s.hot == Some(n);
        let label = hero_label(s);
        let (fill, edge, fg) = if has_progress {
            if hot { (0xff00_0000 | CLOSE_HOT, 0, INK) } else { (0x30d9385e, 0xd000_0000 | PINK, PINK_HOT) }
        } else if !on {
            (0x1effffff, BORDER_ARGB, FAINT)
        } else if hot {
            (0xff00_0000 | PINK, 0, INK_DARK)
        } else {
            (0xffffffff, 0, INK_DARK)
        };
        c.slant(w.at, 12, fill, edge);
        let size = 30;
        let text_w = c.width(Face::Heavy, label, size);
        let key_w = if on && !has_progress { c.width(Face::Tab, "ENTER", 12) + 10 } else { 0 };
        let x = w.at[0] + (w.at[2] - text_w - if key_w > 0 { key_w + 10 } else { 0 }) / 2;
        c.head(label, [x, w.at[1], text_w + 4, w.at[3]], size, fg, LINE);
        if key_w > 0 {
            let kx = x + text_w + 10;
            c.round([kx, w.at[1] + 15, key_w, 18], 3, 0xff00_0000 | INK_DARK);
            c.put(Face::Tab, "ENTER", [kx, w.at[1] + 15, key_w, 18], 12, 0xffffff, LINE | DT_CENTER);
        }
    }
}

/// What the large button says.
fn hero_label(s: &State) -> &'static str {
    if s.progress.is_some() {
        return "CANCEL";
    }
    match (&s.setup, s.tab) {
        (Some(u), Tab::SetupRun) => match u.phase {
            Phase::Ready => "INSTALL",
            Phase::Running => "WORKING",
            Phase::Finished => "FINISH",
        },
        (Some(_), _) => "CONTINUE",
        (None, _) if BUSY.load(Ordering::Acquire) => "RUNNING",
        (None, _) => "PLAY",
    }
}

fn hero_usable(s: &State) -> bool {
    if s.setup.is_some() && s.tab == Tab::SetupGame {
        return Path::new(&s.choices.exe).is_file();
    }
    usable(What::Play, &s.choices, s.progress.is_some())
}

fn draw(c: &Canvas, s: &State) {
    // The Settings screen's ground; over the user's own picture where there is one.
    c.ground(0xff);
    let picture = background();
    if picture != 0 {
        c.picture(picture);
        if s.tab != Tab::Home {
            c.ground(0xf6);
        }
    }

    match s.tab {
        Tab::Home => draw_home(c, s),
        _ => draw_settings_stage(c, s),
    }

    draw_top_bar(c, s);
    draw_bottom_bar(c, s);

    // A crisp edge around the frameless window.
    c.stroke([0, 0, WIDTH - 1, HEIGHT - 1], 0, 1.0, 0x38ffffff);
}

fn paint(window: HWND) {
    let mut p = PAINTSTRUCT::default();
    // SAFETY: one off-screen painting of our window, blitted once to prevent flicker.
    unsafe {
        let dc = BeginPaint(window, &mut p);
        let (w, h) = (px(WIDTH), px(HEIGHT));
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(memory, bitmap);
        let night = CreateSolidBrush(colour(GROUND_LOW));
        FillRect(memory, &RECT { left: 0, top: 0, right: w, bottom: h }, night);
        DeleteObject(night);
        SetBkMode(memory, TRANSPARENT as i32);
        let mut graphics = null_mut();
        if GdipCreateFromHDC(memory, &mut graphics) == Ok {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            let canvas = Canvas { graphics, dc: memory };
            with(|s| draw(&canvas, s));
            GdipDeleteGraphics(graphics);
        }
        BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &p);
    }
}

fn again(window: HWND) {
    // SAFETY: our window.
    unsafe { InvalidateRect(window, null(), 0) };
}

fn sync_edits(window: HWND, tab: Tab) {
    // SAFETY: child EDIT controls of our window; only shown on the tab that hosts them.
    unsafe {
        let exe = GetDlgItem(window, EXE);
        let extra = GetDlgItem(window, EXTRA);
        if !exe.is_null() {
            ShowWindow(exe, if matches!(tab, Tab::Tools | Tab::SetupGame) { SW_SHOW } else { SW_HIDE });
        }
        if !extra.is_null() {
            ShowWindow(extra, if tab == Tab::Performance { SW_SHOW } else { SW_HIDE });
        }
    }
}

fn switch_tab(window: HWND, tab: Tab) {
    let leaving_perf = with(|s| s.tab == Tab::Performance && tab != Tab::Performance).unwrap_or(false);
    let changed = with(|s| {
        if s.tab == tab {
            return false;
        }
        s.tab = tab;
        s.hot = None;
        s.selected = first_inspectable(tab);
        if tab == Tab::Mods {
            reload_mods(s);
        }
        true
    })
    .unwrap_or(false);
    if changed {
        if leaving_perf {
            let typed = text(window, EXTRA).trim().to_owned();
            let extra_changed = with(|s| {
                if s.choices.extra != typed {
                    s.choices.extra = typed;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if extra_changed {
                refresh_cache(window);
            }
        }
        sync_edits(window, tab);
        // SAFETY: return focus to main window so Q/E/Enter/Esc keep working cleanly.
        unsafe { SetFocus(window) };
        again(window);
    }
}

/// The choices follow the list: its order and what is off (mods not in the
/// folder now keep their place and their switch).
fn sync_mods(s: &mut State) {
    let (order, on) = (s.mods.order(), s.mods.on());
    let gone = |v: &[String]| v.iter().filter(|id| !order.contains(id)).cloned().collect::<Vec<_>>();
    let (gone_order, gone_on) = (gone(&s.choices.mod_order), gone(&s.choices.mods_on));
    s.choices.mod_order = [order, gone_order].concat();
    s.choices.mods_on = [on, gone_on].concat();
    // The picks of mods that are not in the folder now are kept as they were.
    let mut opts = s.choices.mod_opts.clone();
    opts.retain(|k, _| !s.mods.raw.iter().any(|m| k.rsplit_once('.').is_some_and(|(id, _)| id == m.id)));
    opts.extend(s.mods.opts());
    s.choices.mod_opts = opts;
    s.mods.export(&mut s.choices);
}

/// Reads the mod folders again and checks the mods against the game.
fn reload_mods(s: &mut State) {
    let (collapsed, filter) = (std::mem::take(&mut s.mods.collapsed), s.mods.filter);
    s.mods = ModList::load(&s.choices.mod_order, &s.choices.mods_on, &s.choices.mod_opts, &s.choices.exe);
    (s.mods.collapsed, s.mods.filter) = (collapsed, filter);
    s.mods.adopt(&s.choices);
    sync_mods(s);
}

fn text(window: HWND, id: i32) -> String {
    let mut buffer = vec![0u16; 4096];
    // SAFETY: a control of our window, and the buffer's length.
    let n = unsafe { GetWindowTextW(GetDlgItem(window, id), buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..n.max(0) as usize])
}

fn set_text(window: HWND, id: i32, text: &str) {
    // SAFETY: a control of our window, a NUL-terminated text.
    unsafe { SetWindowTextW(GetDlgItem(window, id), wide(text).as_ptr()) };
}

pub(super) fn status(window: HWND, text: &str) {
    with(|s| s.status = text.to_owned());
    again(window);
}

pub(super) fn progress(window: HWND, p: Option<Progress>) {
    with(|s| s.progress = p);
    again(window);
}

pub(super) fn cache_updated(window: HWND, health: CacheHealth) {
    with(|s| s.cache = health);
    again(window);
}

fn refresh_cache(window: HWND) {
    with(|s| s.cache = CacheHealth::Checking);
    again(window);
    probe_cache(window, chosen(window));
}

pub(super) fn say(window: HWND, text: &str) {
    // SAFETY: NUL-terminated texts.
    unsafe { MessageBoxW(window, wide(text).as_ptr(), wide(BRAND).as_ptr(), MB_OK | MB_ICONWARNING) };
}

pub(super) fn hide(window: HWND) {
    // SAFETY: our window.
    unsafe { ShowWindow(window, SW_HIDE) };
}

pub(super) fn done(window: HWND, code: u32, job: Job) {
    // SAFETY: a message to our window (gone: not delivered).
    unsafe { PostMessageW(window, DONE, code as WPARAM, job as LPARAM) };
}

/// What the window shows, with what is typed in.
fn chosen(window: HWND) -> Choices {
    let (exe, extra) = (text(window, EXE), text(window, EXTRA));
    with(|s| {
        s.choices.exe = exe.trim().trim_matches('"').to_owned();
        s.choices.extra = extra.trim().to_owned();
        s.choices.clone()
    })
    .unwrap_or_default()
}

fn show(window: HWND, c: Choices) {
    set_text(window, EXE, &c.exe);
    set_text(window, EXTRA, &c.extra);
    with(|s| {
        s.choices = c;
        reload_mods(s);
    });
    again(window);
}

fn browse(window: HWND) {
    let mut file = vec![0u16; 1024];
    let filter = wide(&format!("The game ({TITLE})\0{TITLE}\0Programs\0*.exe\0"));
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: a filled description whose buffers outlive the call.
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let n = file.iter().position(|&c| c == 0).unwrap_or(0);
        let picked = String::from_utf16_lossy(&file[..n]);
        set_text(window, EXE, &picked);
        with(|s| {
            s.choices.exe = picked;
            if s.status.starts_with("Choose the game") {
                s.status = "Ready.".to_owned();
            }
        });
        again(window);
    }
}

/// The visible widget at `(x, y)` (96-DPI logical coordinates) for `tab`.
fn under(tab: Tab, setup: bool, x: i32, y: i32) -> Option<usize> {
    WIDGETS.iter().position(|w| {
        (w.scope == Scope::Global || w.scope == Scope::Tab(tab))
            // (The setup has no tabs to go to, and its status line is not a link.)
            && !(setup && matches!(w.kind, Kind::Tab | Kind::BottomLink))
            && (w.at[0]..w.at[0] + w.at[2]).contains(&x)
            && (w.at[1]..w.at[1] + w.at[3]).contains(&y)
    })
}

fn pressed(window: HWND, n: usize, x: i32, back: bool) {
    let w = &WIDGETS[n];
    if !with(|s| if w.what == What::Play { hero_usable(s) } else { usable(w.what, &s.choices, s.progress.is_some()) }).unwrap_or(false) {
        return;
    }
    match w.kind {
        Kind::Tab => {
            if let Some(tab) = tab_of(w.what) {
                switch_tab(window, tab);
            }
            return;
        }
        Kind::WinBtn => {
            // SAFETY: our own window.
            unsafe {
                match w.what {
                    What::Minimize => {
                        ShowWindow(window, SW_MINIMIZE);
                    }
                    What::Close => {
                        PostMessageW(window, WM_CLOSE, 0, 0);
                    }
                    _ => {}
                }
            }
            return;
        }
        Kind::HomePill => {
            let missing = with(|s| !Path::new(&s.choices.exe).is_file()).unwrap_or(false);
            if missing {
                browse(window);
            } else {
                switch_tab(window, Tab::Graphics);
            }
            return;
        }
        Kind::BottomLink => {
            if with(|s| s.progress.is_some()).unwrap_or(false) {
                return;
            }
            let missing = with(|s| !Path::new(&s.choices.exe).is_file()).unwrap_or(false);
            if missing {
                browse(window);
            } else {
                switch_tab(window, Tab::Tools);
            }
            return;
        }
        Kind::Step => {
            // Clicking the left arrow (`‹`) steps back; clicking the right arrow (`›`) or value steps forward.
            let left_arrow = x >= w.at[0] + w.at[2] - 66 && x < w.at[0] + w.at[2] - 39;
            let back = back || left_arrow;
            with(|s| {
                s.selected = Some(n);
                let (all, at) = values(w.what, &s.choices);
                let len = all.len().max(1);
                choose(w.what, if back { (at + len - 1) % len } else { (at + 1) % len }, &mut s.choices);
            });
            refresh_cache(window);
        }
        Kind::Switch => {
            with(|s| {
                s.selected = Some(n);
                if let Some(b) = switch_of(w.what, &mut s.choices) {
                    *b = !*b;
                }
            });
            // (Ray tracing and the like change what a preload is made for.)
            refresh_cache(window);
        }
        Kind::Info => {
            with(|s| s.selected = Some(n));
        }
        Kind::Task => {
            // The two last steps are the user's to switch off, until the setup runs.
            with(|s| {
                s.selected = Some(n);
                if let Some(u) = &mut s.setup
                    && u.phase == Phase::Ready
                    && let Some(i) = TASKS.iter().position(|t| *t == w.what).filter(|i| *i >= 3)
                {
                    u.tasks[i] = if u.tasks[i] == Task::Off { Task::Pending } else { Task::Off };
                }
            });
        }
        Kind::Button => act(window, w.what),
    }
    again(window);
}

fn act(window: HWND, what: What) {
    if what == What::Play && with(|s| s.setup.is_some()).unwrap_or(false) {
        return setup_next(window);
    }
    let jobs = match what {
        What::Browse | What::SetupBrowse => return browse(window),
        What::RunSetup => return begin_setup(window),
        What::Defaults => {
            // The picture and the switches; the game's place, the mods and the mouse stay.
            let c = chosen(window);
            let d = Choices::default();
            show(window, Choices { fsr: d.fsr, output: d.output, framegen: d.framegen, cap: d.cap, series_s: d.series_s, weak: d.weak, borderless: d.borderless, ray_tracing: d.ray_tracing, hardware_rt: d.hardware_rt, skip_intro: d.skip_intro, extra: d.extra, ..c });
            refresh_cache(window);
            return;
        }
        What::PcPreset => {
            with(|s| {
                s.mods.enable_pc_controls();
                sync_mods(s);
            });
            again(window);
            return;
        }
        What::Filter => {
            with(|s| {
                let all = s.mods.categories();
                s.mods.filter = match s.mods.filter.and_then(|f| all.iter().position(|c| *c == f)) {
                    None if s.mods.filter.is_none() => all.first().copied(),
                    Some(k) => all.get(k + 1).copied(),
                    None => None,
                };
                s.mods.scroll = 0;
            });
            again(window);
            return;
        }
        What::Rescan => {
            let c = chosen(window);
            with(|s| {
                s.choices = c;
                reload_mods(s);
            });
            again(window);
            return;
        }
        What::OpenMods => {
            if let Result::Ok(home) = home() {
                let _ = std::fs::create_dir_all(home.join("mods"));
                let _ = std::process::Command::new("explorer.exe").arg(home.join("mods")).spawn();
            }
            return;
        }
        What::ToolsLogs => {
            if let Result::Ok(home) = home() {
                let _ = std::fs::create_dir_all(home.join("logs"));
                let _ = std::process::Command::new("explorer.exe").arg(home.join("logs")).spawn();
            }
            return;
        }
        What::Shaders => vec![Job::Shaders],
        What::WarmAll => vec![Job::WarmAll],
        What::Play if with(|s| s.progress.is_some()).unwrap_or(false) => {
            cancel();
            status(window, "Cancelling...");
            return;
        }
        // Pipelines met before but not made yet are made first, so the game does not stutter on them.
        What::Play if !SKIP_PRELOAD.swap(false, Ordering::AcqRel) && super::cache_health(&super::cache_dir(), &super::warm_stamp(&chosen(window))).needs_warm() => vec![Job::Shaders, Job::Play],
        What::Play => vec![Job::Play],
        _ => return,
    };
    let c = chosen(window);
    if !Path::new(&c.exe).is_file() {
        return say(window, &format!("Choose the game's {TITLE} first (or put this program into its folder)."));
    }
    if let Err(e) = keep(&c) {
        say(window, &format!("The settings could not be saved: {e:#}"));
    }
    start(window, jobs, c);
}

/// The first-run setup for `c`: the game found by itself where it can be, and on a fresh
/// install the picture picked for the monitor. A settings file's choices are never touched.
fn new_setup(c: &mut Choices) -> Setup {
    let fresh = !home().is_ok_and(|h| h.join(crate::play::SETTINGS_FILE).is_file());
    let found = setup::find_games(&here());
    if !Path::new(&c.exe).is_file()
        && let Some(first) = found.first()
    {
        c.exe = first.to_string_lossy().into_owned();
    }
    let (display, gpu) = (setup::display(), setup::gpu());
    *c = setup::with_defaults(c.clone(), display, gpu, fresh);
    Setup { display, gpu, dlss: setup::has_dlss(&here()), fresh, found: found.len(), tasks: std::array::from_fn(|_| Task::Pending), phase: Phase::Ready, installed: None }
}

/// Shows the setup again (Game & Tools).
fn begin_setup(window: HWND) {
    let mut c = chosen(window);
    let u = new_setup(&mut c);
    with(|s| s.setup = Some(u));
    show(window, c);
    switch_tab(window, Tab::SetupGame);
}

fn setup_stage() -> Option<(Tab, Phase)> {
    with(|s| s.setup.as_ref().map(|u| (s.tab, u.phase))).flatten()
}

/// The large button, in the setup.
fn setup_next(window: HWND) {
    match setup_stage() {
        Some((Tab::SetupGame, _)) => {
            if Path::new(&chosen(window).exe).is_file() {
                switch_tab(window, Tab::Graphics);
            }
        }
        Some((Tab::Graphics, _)) => switch_tab(window, Tab::SetupRun),
        Some((_, Phase::Ready)) => setup_install(window),
        Some((_, Phase::Running)) => {
            if with(|s| s.progress.is_some()).unwrap_or(false) {
                cancel();
                status(window, "Cancelling...");
            }
        }
        Some((_, Phase::Finished)) => setup_finish(window),
        None => {}
    }
}

/// Escape, in the setup: a page back; out of it at its ends.
fn setup_back(window: HWND) {
    match setup_stage() {
        Some((_, Phase::Running)) | None => {}
        Some((Tab::SetupGame, _)) => {
            // SAFETY: a message to our window.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
        Some((Tab::Graphics, _)) => switch_tab(window, Tab::SetupGame),
        Some((_, Phase::Ready)) => switch_tab(window, Tab::Graphics),
        Some((_, Phase::Finished)) => setup_finish(window),
    }
}

/// INSTALL: the settings are kept, then the files are put in place on a thread of their own
/// (`SETUP_FILES` when they are); the shaders follow as the launcher's own job.
fn setup_install(window: HWND) {
    let c = chosen(window);
    let Some(game_dir) = Path::new(&c.exe).parent().filter(|p| p.is_dir()).map(Path::to_path_buf) else {
        return say(window, &format!("Choose the game's {TITLE} first."));
    };
    if let Err(e) = keep(&c) {
        return say(window, &format!("The settings could not be saved: {e:#}"));
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let want_shortcut = with(|s| {
        s.setup.as_mut().map(|u| {
            u.phase = Phase::Running;
            u.tasks[4] != Task::Off
        })
    })
    .flatten()
    .unwrap_or(false);
    status(window, "Putting the files in place ...");
    let target = window as usize;
    std::thread::spawn(move || {
        let window = target as HWND;
        let task = |i: usize, t: Task| {
            with(|s| {
                if let Some(u) = &mut s.setup {
                    u.tasks[i] = t;
                }
            });
            again(window);
        };
        let failed = |e: anyhow::Error| Task::Failed(format!("{e:#}"));
        let data = home().unwrap_or_default();
        let me = std::env::current_exe().unwrap_or_default();
        task(0, Task::Working);
        let installed = match setup::install_program(&me, &game_dir) {
            Result::Ok(Some(copy)) => {
                task(0, Task::Done("Copied".into()));
                Some(copy)
            }
            Result::Ok(None) => {
                task(0, Task::Done("Already there".into()));
                None
            }
            Err(e) => {
                task(0, failed(e));
                None
            }
        };
        task(1, Task::Working);
        task(
            1,
            match setup::install_data(&data) {
                Result::Ok(0) if !setup::has_fidelityfx(&data) => Task::Failed("AMD's files are not in this build".into()),
                Result::Ok(0) => Task::Done("Ready".into()),
                Result::Ok(n) => Task::Done(format!("{n} files written")),
                Err(e) => failed(e),
            },
        );
        task(2, Task::Working);
        task(
            2,
            match setup::install_art(&data, &game_dir) {
                Result::Ok(true) => Task::Done("Ready".into()),
                Result::Ok(false) => Task::Done("None found: plain look".into()),
                Err(e) => failed(e),
            },
        );
        if want_shortcut {
            task(4, Task::Working);
            // (A scratch home keeps its shortcut to itself.)
            let desktop = std::env::var_os("SEBASTIANVI_SCRATCH_HOME").map(|_| data.join("Desktop"));
            if let Some(d) = &desktop {
                let _ = std::fs::create_dir_all(d);
            }
            let to = installed.clone().unwrap_or(me);
            task(
                4,
                match setup::shortcut(&to, desktop.as_deref()) {
                    Result::Ok(_) => Task::Done("On your desktop".into()),
                    Err(e) => failed(e),
                },
            );
        }
        // The shaders are made by the copy beside the game: pipelines are kept by the program's path.
        *super::PROGRAM.lock().unwrap_or_else(|e| e.into_inner()) = installed.clone();
        with(|s| {
            if let Some(u) = &mut s.setup {
                u.installed = installed;
            }
        });
        BUSY.store(false, Ordering::Release);
        // SAFETY: a message to our window (gone: not delivered).
        unsafe { PostMessageW(window, SETUP_FILES, 0, 0) };
    });
}

/// Every step is over (or was cancelled): the setup will not show by itself again.
fn setup_done(window: HWND) {
    if let Result::Ok(data) = home() {
        let _ = setup::mark_done(&data);
    }
    with(|s| {
        if let Some(u) = &mut s.setup {
            u.phase = Phase::Finished;
        }
    });
    again(window);
}

/// FINISH: the launcher. The copy beside the game goes on where one was made; this one,
/// wherever it was started from, is done then.
fn setup_finish(window: HWND) {
    let installed = with(|s| s.setup.take().and_then(|u| u.installed)).flatten();
    if let Some(copy) = installed
        && std::process::Command::new(&copy).current_dir(copy.parent().unwrap_or(Path::new("."))).spawn().is_ok()
    {
        // SAFETY: a message to our window.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        return;
    }
    switch_tab(window, Tab::Home);
    again(window);
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let place = || {
        let dpi = DPI.load(Ordering::Relaxed) as i32;
        let [x, y] = [l & 0xffff, l >> 16 & 0xffff].map(|v| i32::from(v as u16 as i16) * 96 / dpi);
        (x, y)
    };
    match message {
        WM_PAINT => {
            paint(window);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let (x, y) = place();
            let now = with(|s| under(s.tab, s.setup.is_some(), x, y)).flatten();
            let changed = with(|s| {
                let prev = std::mem::replace(&mut s.hot, now);
                if let Some(i) = now
                    && WIDGETS[i].scope == Scope::Tab(s.tab)
                    && matches!(WIDGETS[i].kind, Kind::Step | Kind::Switch | Kind::Info | Kind::Task | Kind::Button)
                {
                    s.selected = Some(i);
                    s.mods.focus = false;
                }
                let over = if s.tab == Tab::Mods && now.is_none() { mod_hit(&s.mods, x, y) } else { None };
                let detail = if s.tab == Tab::Mods && s.mods.focus { s.mods.sel.and_then(|i| detail_hit(&s.mods, i, x, y)) } else { None };
                (prev != now) | (std::mem::replace(&mut s.mods.hot, over) != over) | (std::mem::replace(&mut s.hot_detail, detail) != detail)
            })
            .unwrap_or(false);
            if changed {
                again(window);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            // SAFETY: a filled description of our window.
            unsafe { TrackMouseEvent(&mut track) };
            0
        }
        WM_MOUSEWHEEL => {
            let notches = (w >> 16) as u16 as i16 as i32 / 120;
            with(|s| {
                if s.tab == Tab::Mods {
                    let last = s.mods.view().len().saturating_sub(MOD_ROWS);
                    s.mods.scroll = (s.mods.scroll as i32 - notches).clamp(0, last as i32) as usize;
                }
            });
            again(window);
            0
        }
        MOUSE_LEAVE => {
            with(|s| {
                s.hot = None;
                s.mods.hot = None;
            });
            again(window);
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN => {
            let (x, y) = place();
            // SAFETY: our window.
            unsafe { SetFocus(window) };
            let hit = with(|s| under(s.tab, s.setup.is_some(), x, y)).flatten();
            let right = message == WM_RBUTTONDOWN;
            let detail = with(|s| (s.tab == Tab::Mods && s.mods.focus).then(|| s.mods.sel.and_then(|i| detail_hit(&s.mods, i, x, y))).flatten()).flatten();
            if let Some(h) = detail {
                with(|s| {
                    let Some(i) = s.mods.sel else { return };
                    match h {
                        DetailHit::Step(o, left) => {
                            let len = s.mods.raw[i].options[o].choices.len();
                            let at = s.mods.picked(i)[o];
                            s.mods.set_choice(i, o, if left || right { (at + len - 1) % len } else { (at + 1) % len });
                        }
                        DetailHit::Preset(p) => {
                            let picks = s.mods.raw[i].with_preset(p);
                            s.mods.pick(i, picks);
                        }
                    }
                    sync_mods(s);
                });
                again(window);
            } else if let Some(n) = hit {
                let back = message == WM_RBUTTONDOWN;
                if !back || WIDGETS[n].kind == Kind::Step {
                    pressed(window, n, x, back);
                }
            } else if let Some((n, part)) = with(|s| (s.tab == Tab::Mods && !right).then(|| mod_hit(&s.mods, x, y)).flatten()).flatten() {
                with(|s| {
                    match s.mods.view()[n] {
                        Row::Header { cat, collapsed, .. } => {
                            if collapsed {
                                s.mods.collapsed.remove(cat);
                            } else {
                                s.mods.collapsed.insert(cat);
                            }
                            s.mods.scroll = s.mods.scroll.min(s.mods.view().len().saturating_sub(MOD_ROWS));
                        }
                        Row::Item(i) => {
                            s.mods.focus = true;
                            s.mods.sel = Some(i);
                            match part {
                                Part::Check => s.mods.toggle(i),
                                Part::Up | Part::Down => {
                                    if let Some(j) = s.mods.shift(i, part == Part::Up)
                                        && let Some(at) = s.mods.view().iter().position(|r| *r == Row::Item(j))
                                    {
                                        s.mods.scroll = s.mods.scroll.clamp((at + 1).saturating_sub(MOD_ROWS), at);
                                    }
                                }
                                Part::Row => {}
                            }
                        }
                    }
                    sync_mods(s);
                });
                again(window);
            } else if message == WM_LBUTTONDOWN && y < TOP_H {
                // Drag the frameless launcher by any empty region of the top bar.
                // SAFETY: standard Win32 title-bar drag initiation for our window.
                unsafe {
                    ReleaseCapture();
                    SendMessageW(window, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                }
            }
            0
        }
        WM_SETCURSOR if (l & 0xffff) as u32 == HTCLIENT => {
            if w as HWND != window {
                // SAFETY: let child EDIT controls keep their I-beam cursor.
                return unsafe { DefWindowProcW(window, message, w, l) };
            }
            // SAFETY: a cursor of ours (or a stock one) for the process's life.
            unsafe { SetCursor(arrow()) };
            1
        }
        WM_CTLCOLOREDIT => {
            static BRUSH: OnceLock<usize> = OnceLock::new();
            // SAFETY: the edit's own device context; a brush for the process's life.
            unsafe {
                SetTextColor(w as HDC, colour(INK));
                SetBkColor(w as HDC, colour(FIELD_RGB));
                *BRUSH.get_or_init(|| CreateSolidBrush(colour(FIELD_RGB)) as usize) as LRESULT
            }
        }
        WM_COMMAND if (w >> 16) as u32 == EN_CHANGE => {
            // Keep bottom bar status live as the user edits the game path.
            let id = (w & 0xffff) as i32;
            if id == EXE {
                let exe = text(window, EXE);
                with(|s| s.choices.exe = exe.trim().trim_matches('"').to_owned());
                again(window);
            }
            0
        }
        WM_KEYDOWN if w == usize::from(VK_RETURN) => {
            if !BUSY.load(Ordering::Acquire) {
                act(window, What::Play);
            }
            0
        }
        WM_KEYDOWN if w == usize::from(VK_ESCAPE) && with(|s| s.setup.is_some()).unwrap_or(false) => {
            setup_back(window);
            0
        }
        WM_KEYDOWN if w == usize::from(VK_ESCAPE) => {
            let on_home = with(|s| s.tab == Tab::Home).unwrap_or(true);
            if on_home {
                // SAFETY: a message to our window.
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            } else {
                switch_tab(window, Tab::Home);
            }
            0
        }
        WM_KEYDOWN if w == usize::from(b'Q') || w == usize::from(b'E') => {
            if let Some(cur) = with(|s| s.setup.is_none().then_some(s.tab)).flatten() {
                switch_tab(window, if w == usize::from(b'Q') { cur.prev() } else { cur.next() });
            }
            0
        }
        SETUP_FILES => {
            load_background();
            let shaders = with(|s| {
                s.setup.as_mut().map(|u| {
                    let wanted = u.tasks[3] != Task::Off;
                    if wanted {
                        u.tasks[3] = Task::Working;
                    }
                    wanted
                })
            })
            .flatten()
            .unwrap_or(false);
            if shaders {
                start(window, vec![Job::WarmAll], chosen(window));
            } else {
                setup_done(window);
            }
            again(window);
            0
        }
        DONE => {
            let (code, play) = (w as u32, l == Job::Play as LPARAM);
            if with(|s| s.setup.as_ref().is_some_and(|u| u.phase == Phase::Running)).unwrap_or(false) {
                let task = match code {
                    0 => Task::Done("Ready".into()),
                    CANCELLED_CODE => Task::Failed("Cancelled: goes on at the next preload".into()),
                    u32::MAX => Task::Failed("Not started".into()),
                    _ => Task::Failed(format!("Ended with {code:#010X}")),
                };
                with(|s| {
                    if let Some(u) = &mut s.setup {
                        u.tasks[3] = task;
                    }
                });
                setup_done(window);
            }
            show(window, kept());
            refresh_cache(window);
            // SAFETY: our window.
            unsafe {
                ShowWindow(window, SW_SHOW);
                SetForegroundWindow(window);
            }
            match code {
                0 => status(window, if play { "The game has ended." } else { "Done." }),
                CANCELLED_CODE => {
                    // A cancelled preload must not stand between the user and the game.
                    SKIP_PRELOAD.store(true, Ordering::Release);
                    status(window, "Cancelled. What was made is kept; PLAY now starts the game without preloading.")
                }
                u32::MAX => status(window, "Not started."),
                _ => status(window, &format!("Ended with {code:#010X}. Check logs: launcher-output.txt and the newest play log.")),
            }
            0
        }
        WM_CLOSE => {
            if BUSY.load(Ordering::Acquire) {
                let msg = if with(|s| s.progress.is_some()).unwrap_or(false) {
                    "A shader or pipeline build is running. Click CANCEL first, or wait for it to finish."
                } else {
                    "Wait until what is running has ended (or close its window)."
                };
                say(window, msg);
                return 0;
            }
            let _ = keep(&chosen(window));
            // SAFETY: our window.
            unsafe { DestroyWindow(window) };
            0
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: as the system called us.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// The two editable fields (shown only on the tab that owns them).
fn edits(window: HWND) {
    for (id, [x, y, w, h], size, hint) in [
        (EXE, [34, 142, 464, 18], 14, TITLE),
        (EXTRA, [34, 387, 584, 18], 14, "NAME=value; OTHER=value"),
    ] {
        // SAFETY: a control in our window, with a font for the process's life.
        unsafe {
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                px(x),
                px(y),
                px(w),
                px(h),
                window,
                id as usize as _,
                GetModuleHandleW(null()),
                null(),
            );
            let font = CreateFontW(-px(size), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            SendMessageW(edit, WM_SETFONT, font as usize, 1);
            SendMessageW(edit, EM_SETCUEBANNER, 1, wide(hint).as_ptr() as isize);
            EnableWindow(edit, 1);
        }
    }
}

/// Shows the launcher until it is closed.
pub(super) fn run() -> Result<()> {
    let mut processes = [0u32; 4];
    let mut token = 0;
    let startup = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    // SAFETY: a buffer of that length. Started from Explorer the console is
    // ours alone, and not needed. GDI+ for the life of the process.
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) == 1 {
            FreeConsole();
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        DPI.store(GetDpiForSystem().max(96), Ordering::Relaxed);
        anyhow::ensure!(GdiplusStartup(&mut token, &startup, null_mut()) == Ok, "GDI+ could not be started");
    }
    load_background();
    let mut first = kept();
    // A first start shows the setup. An install that works already only gets what is missing.
    let data = home().unwrap_or_default();
    let wizard = setup::needed(&data, &here()).then(|| new_setup(&mut first));
    if wizard.is_none() {
        setup::quiet(&data, Path::new(&first.exe).parent().filter(|p| p.is_dir()));
        load_background();
    }
    let page = if wizard.is_some() { Tab::SetupGame } else { Tab::Home };
    let ready = if first.exe.is_empty() { "Choose the game's executable to begin." } else { "Ready." };
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State {
        choices: first.clone(),
        tab: page,
        hot: None,
        selected: first_inspectable(page),
        status: ready.to_owned(),
        cache: CacheHealth::Checking,
        progress: None,
        mods: ModList::default(),
        hot_detail: None,
        setup: wizard,
    });
    let class = wide("SebastianVILauncher");
    // SAFETY: a window class and frameless launcher window; messages are handled on this thread.
    unsafe {
        let instance = GetModuleHandleW(null());
        let description = WNDCLASSW {
            style: CS_DBLCLKS | CS_DROPSHADOW,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        anyhow::ensure!(RegisterClassW(&description) != 0, "the launcher's window class was refused");
        let style = WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN;
        let (w, h) = (px(WIDTH), px(HEIGHT));
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let name = wide(BRAND);
        let window =
            CreateWindowExW(0, class.as_ptr(), name.as_ptr(), style, x, y, w, h, null_mut(), null_mut(), instance, null());
        anyhow::ensure!(!window.is_null(), "the launcher's window could not be made");
        // Windows 11 rounded corners + dark dusk-plum border.
        let corner_round = 2i32; // DWMWCP_ROUND
        let border = colour(0x5c3a66);
        DwmSetWindowAttribute(window, 33, (&raw const corner_round).cast(), 4);
        DwmSetWindowAttribute(window, 34, (&raw const border).cast(), 4);
        edits(window);
        sync_edits(window, page);
        show(window, first);
        refresh_cache(window);
        ShowWindow(window, SW_SHOW);
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            // Return and Escape in a text field go to the window; Q/E stay free for typing.
            if message.message == WM_KEYDOWN
                && message.hwnd != window
                && (message.wParam == usize::from(VK_RETURN) || message.wParam == usize::from(VK_ESCAPE))
            {
                SendMessageW(window, WM_KEYDOWN, message.wParam, message.lParam);
                continue;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Result::Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mods as the loader shows them: one with options and presets (picked so that it reads "Custom"), a conflict, a mismatch.
    fn sample_mods() -> ModList {
        use super::super::mods::{Choice, Mod, Op, OptionDef, Patch, Preset};
        use std::collections::BTreeMap;
        let patch = |file: &str, offset: u64, len: u64| Patch {
            file: file.into(),
            size: 481_544_304,
            offset,
            len,
            before: String::new(),
            op: Op::Data(Vec::new()),
        };
        let choice = |id: &str, label: &str, patches: Vec<Patch>| Choice { id: id.into(), label: label.into(), patches, images: Vec::new() };
        let option = |id: &str, label: &str, default: &str, choices: Vec<Choice>| OptionDef { id: id.into(), label: label.into(), default: default.into(), choices };
        let preset = |id: &str, label: &str, values: &[(&str, &str)]| Preset {
            id: id.into(),
            label: label.into(),
            values: values.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        };
        let raw = vec![
            Mod {
                id: "pc-menus".into(),
                category: "PC Controls".into(),
                name: "PC menus (keyboard and mouse)".into(),
                version: "1.0.0".into(),
                patches: vec![patch("data.rpf", 100_000_000, 8_192)],
                ..Mod::default()
            },
            Mod {
                id: "pc-icons-v3".into(),
                category: "PC Controls".into(),
                name: "PC key and mouse icons (Codex art)".into(),
                version: "3.0.0".into(),
                patches: vec![patch("data.rpf", 293_433_344, 9_645), patch("data.rpf", 26_992_656, 1_343_296)],
                ..Mod::default()
            },
            Mod {
                id: "karma".into(),
                category: "Gameplay".into(),
                name: "Story karma rebalance".into(),
                version: "1.1".into(),
                patches: vec![patch("data.rpf", 26_992_656 + 1_000_000, 4_096)],
                options: vec![
                    option("evil_loss", "Evil actions penalty", "normal", vec![
                        choice("normal", "Normal (game)", vec![]),
                        choice("half", "Half", vec![patch("pack/story000/story000.rpf", 14_360_006_672, 64)]),
                        choice("none", "None", vec![patch("pack/story000/story000.rpf", 14_360_006_672, 64)]),
                    ]),
                    option("good_gain", "Good actions bonus", "normal", vec![
                        choice("normal", "Normal (game)", vec![]),
                        choice("x2", "Double", vec![patch("pack/story000/story000.rpf", 14_360_007_000, 64)]),
                    ]),
                ],
                presets: vec![
                    preset("outlaw", "Outlaw \u{2013} kill freely, still best ending", &[("evil_loss", "none"), ("good_gain", "x2")]),
                    preset("std", "Standard (the game's own)", &[]),
                ],
                ..Mod::default()
            },
            Mod {
                id: "subtitles-ro".into(),
                category: "Subtitles".into(),
                name: "Subtitles (non-supported game)".into(),
                version: "0.1.0".into(),
                patches: vec![patch("pack/story000/story000.rpf", 14_360_006_672, 19_612)],
                ..Mod::default()
            },
            Mod {
                id: "old-hud".into(),
                name: "Old HUD".into(),
                version: "1.2".into(),
                patches: vec![patch("common.rpf", 4096, 512)],
                ..Mod::default()
            },
        ];
        let opts: BTreeMap<String, String> = [("karma.evil_loss".to_owned(), "half".to_owned())].into();
        let raw = [super::super::mods::builtins(), raw].concat();
        let mut l = ModList::from_raw(raw, &["pc-icons-v3".into(), "karma".into(), "subtitles-ro".into()], &opts, "");
        l.enabled[0] = true;
        l.own = vec![
            (Status::Ok, vec![]),
            (Status::Ok, vec![]),
            (Status::Ok, vec![]),
            (Status::Ok, vec![]),
            (Status::Ok, vec![]),
            (Status::Ok, vec![]),
            (Status::Mismatch, vec!["common.rpf differs from the version the mod was made for (offset 4096).".into()]),
        ];
        l.sel = Some(0);
        l.focus = true;
        l.recheck();
        l
    }

    #[test]
    fn nothing_lies_over_anything_else_or_outside() {
        for tab in Tab::ALL.into_iter().chain([Tab::SetupGame, Tab::Graphics, Tab::SetupRun]) {
            let visible: Vec<(usize, &Widget)> = WIDGETS
                .iter()
                .enumerate()
                .filter(|(_, w)| w.scope == Scope::Global || w.scope == Scope::Tab(tab))
                .collect();
            for (pos, &(n, a)) in visible.iter().enumerate() {
                let [x, y, w, h] = a.at;
                assert!(x >= 0 && y >= 0 && x + w <= WIDTH && y + h <= HEIGHT, "{tab:?} {:?}", a.what);
                for &(_, b) in &visible[pos + 1..] {
                    let apart = x + w <= b.at[0]
                        || b.at[0] + b.at[2] <= x
                        || y + h <= b.at[1]
                        || b.at[1] + b.at[3] <= y;
                    assert!(apart, "{tab:?}: {:?} and {:?}", a.what, b.what);
                }
                assert_eq!(under(tab, false, x + w / 2, y + h / 2), Some(n), "{tab:?} {:?}", a.what);
            }
        }
        // The setup has no tabs to go to.
        let home = WIDGETS.iter().find(|w| w.what == What::TabHome).unwrap().at;
        assert_eq!(under(Tab::SetupGame, true, home[0] + 20, home[1] + 5), None);
    }

    #[test]
    fn values_are_gone_through() {
        let mut c = Choices::default();
        for what in [What::Fsr, What::FsrOutput, What::Cap, What::Console] {
            let all = values(what, &c).0.len();
            for at in 0..all {
                choose(what, at, &mut c);
                assert_eq!(values(what, &c).1, at, "{what:?}");
            }
        }
        // One of the menu's own is shown, and left by the next press.
        c.cap = "20.000".into();
        assert_eq!(values(What::Cap, &c).0.last().unwrap(), "50 fps");
    }

    #[test]
    fn the_weak_pc_switch_greys_the_fsr_rows() {
        let mut c = Choices::default();
        assert!(usable(What::Fsr, &c, false) && usable(What::Framegen, &c, false));
        *switch_of(What::WeakPc, &mut c).unwrap() = true;
        assert!(!usable(What::Fsr, &c, false) && !usable(What::Framegen, &c, false) && usable(What::WeakPc, &c, false));
        assert!(!short_profile_summary(&c).contains("FSR"));
        // The last profile (DLSS Ultra Performance) is reachable by the stepper.
        choose(What::Fsr, PROFILES.len() - 1, &mut c);
        assert_eq!(c.fsr, PROFILES.len() - 1);
    }

    /// No other build or engine, and not the game's or its maker's name, is said by the window
    /// outside the About page (whose credits are wanted).
    #[test]
    fn the_window_names_only_itself() {
        let banned = ["revictory", "darner", "victory", "unlocker", "nvidia", "gta", "grand theft", "rockstar"];
        let said = |text: &str| banned.iter().find(|b| text.to_lowercase().contains(*b)).copied();
        for w in WIDGETS.iter().filter(|w| w.scope != Scope::Tab(Tab::About)) {
            assert_eq!(said(w.label), None, "{:?}", w.what);
            assert_eq!(said(w.help), None, "{:?}", w.what);
        }
        for m in super::super::mods::builtins() {
            assert_eq!(said(&m.name), None);
            assert_eq!(said(super::super::mods::builtin_help(&m.id)), None);
        }
        assert_eq!(said(&short_profile_summary(&Choices::default())), None);
    }

    fn state(tab: Tab, choices: &Choices) -> State {
        State {
            choices: choices.clone(),
            tab,
            hot: None,
            selected: first_inspectable(tab),
            status: "Ready.".into(),
            cache: CacheHealth::Warm(crate::launcher::CacheCounts {
                shaders_fresh: true,
                shaders_any: true,
                shaders_count: 15_000,
                used_total: 2_100,
                used_missing: 0,
                known_total: 84_000,
                known_missing: 81_900,
            }),
            progress: None,
            mods: if tab == Tab::Mods { sample_mods() } else { ModList::default() },
            hot_detail: None,
            setup: None,
        }
    }

    /// `s` drawn as the window draws it, into a picture of its own; saved as raw BGRA where
    /// `SEBASTIANVI_LAUNCHER_SHOTS` names a folder.
    fn render(name: &str, s: &State) {
        // SAFETY: a 32-bit DIB section drawn into through our exact `draw()` path.
        unsafe {
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: WIDTH,
                    biHeight: -HEIGHT,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = null_mut();
            let dib = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!dib.is_null() && !bits.is_null());
            let old = SelectObject(dc, dib);
            SetBkMode(dc, TRANSPARENT as i32);
            let mut graphics = null_mut();
            assert_eq!(GdipCreateFromHDC(dc, &mut graphics), Ok);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            let canvas = Canvas { graphics, dc };
            draw(&canvas, s);
            GdipDeleteGraphics(graphics);
            GdiFlush();
            let raw = std::slice::from_raw_parts(bits as *const u8, (WIDTH * HEIGHT * 4) as usize);
            // Something was drawn: the ground is never black.
            assert!(raw.chunks(4).any(|p| p[2] > 0x40), "{name}");
            if let Some(dir) = std::env::var_os("SEBASTIANVI_LAUNCHER_SHOTS").map(std::path::PathBuf::from) {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join(format!("{name}.bgra")), raw);
            }
            SelectObject(dc, old);
            DeleteObject(dib);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
        }
    }

    #[test]
    fn every_page_renders() {
        let mut token = 0;
        let startup = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        // SAFETY: GDI+ for this test's drawing.
        unsafe {
            assert_eq!(GdiplusStartup(&mut token, &startup, null_mut()), Ok);
        }
        // (A picture for the shots, where the test is given one: `SEBASTIANVI_TEST_ART`.)
        match std::env::var_os("SEBASTIANVI_TEST_ART").and_then(|f| std::fs::read(f).ok()) {
            Some(bytes) => set_background(&bytes),
            None => load_background(),
        }
        let sample = Choices { exe: std::env::current_exe().unwrap().to_string_lossy().into_owned(), fsr: 1, framegen: true, cap: "16.667".into(), ..Choices::default() };

        // Every page, with the user's own picture and faces where this machine has them, then plain.
        for plain in [false, true] {
            PLAIN.store(plain, Ordering::Relaxed);
            let tag = if plain { "plain-" } else { "" };
            for tab in Tab::ALL {
                render(&format!("{tag}{tab:?}").to_ascii_lowercase(), &state(tab, &sample));
            }
        }
        PLAIN.store(false, Ordering::Relaxed);

        // A hovered row, a hovered tab and the hovered PLAY.
        let hot = |what: What| WIDGETS.iter().position(|w| w.what == what);
        let mut s = state(Tab::Graphics, &sample);
        (s.hot, s.selected) = (hot(What::Cap), hot(What::Cap));
        render("graphics-row-hover", &s);
        s.hot = hot(What::TabTools);
        render("graphics-tab-hover", &s);
        let mut s = state(Tab::Home, &sample);
        s.hot = hot(What::Play);
        render("home-play-hover", &s);
        // The game not chosen.
        render("home-no-game", &state(Tab::Home, &Choices::default()));
        // The About page's other entries.
        for what in [What::AboutEngine, What::AboutLauncher, What::AboutUpstream, What::AboutAmd, What::AboutLicence] {
            let mut s = state(Tab::About, &sample);
            s.selected = hot(what);
            render(&format!("about-{what:?}").to_ascii_lowercase(), &s);
        }

        // A job's progress with CANCEL.
        let mut s = state(Tab::Tools, &sample);
        s.status = "Preloading every known shader ...".into();
        s.progress = Some(Progress {
            step: 1,
            steps: 1,
            title: "Preloading every known shader".into(),
            done: 1_280,
            total: 2_000,
            detail: "1,280 / 2,000  \u{00b7}  420 cached, 860 compiled  \u{00b7}  14s".into(),
        });
        render("tools-progress", &s);

        // The setup: its pages, a fresh install and a kept one, running and finished.
        let display = Display { width: 2560, height: 1440, hz: 165 };
        let setup = |fresh: bool| Setup { display, gpu: Gpu::Other, dlss: false, fresh, found: 1, tasks: std::array::from_fn(|_| Task::Pending), phase: Phase::Ready, installed: None };
        let page = |tab: Tab, c: &Choices, u: Setup| {
            let mut s = state(tab, c);
            s.setup = Some(u);
            s
        };
        render("setup-1-game", &page(Tab::SetupGame, &sample, setup(true)));
        render("setup-1-game-missing", &page(Tab::SetupGame, &Choices::default(), Setup { found: 0, ..setup(true) }));
        render("setup-2-display-fresh", &page(Tab::Graphics, &sample, setup(true)));
        render("setup-2-display-kept", &page(Tab::Graphics, &sample, setup(false)));
        render("setup-3-install", &page(Tab::SetupRun, &sample, setup(true)));
        let mut running = setup(true);
        running.phase = Phase::Running;
        running.tasks = [Task::Done("Copied".into()), Task::Done("4 files written".into()), Task::Done("Ready".into()), Task::Working, Task::Done("On your desktop".into())];
        let mut s = page(Tab::SetupRun, &sample, running.clone());
        s.selected = hot(What::TaskShaders);
        s.progress = Some(Progress { step: 1, steps: 1, title: "Preloading every known shader".into(), done: 31_400, total: 84_000, detail: "31,400 / 84,000  \u{00b7}  2,100 cached, 29,300 compiled  \u{00b7}  18m 02s".into() });
        render("setup-3-install-running", &s);
        running.phase = Phase::Finished;
        running.tasks[3] = Task::Done("Ready".into());
        render("setup-4-done", &page(Tab::SetupRun, &sample, running.clone()));
        running.tasks[3] = Task::Failed("Cancelled: goes on at the next preload".into());
        running.tasks[4] = Task::Off;
        render("setup-4-done-cancelled", &page(Tab::SetupRun, &sample, running));
    }
}

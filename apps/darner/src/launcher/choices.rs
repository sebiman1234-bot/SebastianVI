//! What the launcher's window chooses, where it is kept, and what a run gets for it.
//!
//! Three files of `%LOCALAPPDATA%\revictory`:
//! - `launcher.txt`, shared with ReVIctory's launcher: the game's place, the mods, the mouse,
//!   the PC keys, the typed switches. Lines this engine has no use for (ReVIctory's renderer
//!   switches, its picture choices) are left as they are ([`Choices::own`]);
//! - `sebastianvi-settings.txt`, the engine's own, which its F1 menu writes too: the picture
//!   (resolution, upscaler, frame generation, frame cap, console, ray tracing, full screen).
//!   So the launcher and F1 show the same choices;
//! - `overlay.txt`: the FPS panel's switch.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choices {
    pub exe: String,
    /// An index of [`PROFILES`]: 0 is the game's own scene at the output's size.
    pub fsr: usize,
    /// An index of [`OUTPUTS`].
    pub output: usize,
    /// Frame generation, 2x: FSR 4's (needs the PC upscaler) or, with `fg_kind`, DLSS's or FSR 3's.
    pub framegen: bool,
    /// `DARNER_MENU_FG_TYPE` when there is no PC upscaler of ours (`fsr == 0`): "dlss" or "fsr"
    /// are frame generation kinds that run without it; empty keeps what the engine's file has.
    pub fg_kind: String,
    /// Milliseconds a frame, as the window steps them ([`CAPS`]); "0.000" is no cap.
    pub cap: String,
    pub series_s: bool,
    /// F1's ULTRA PERFORMANCE preset (`DARNER_MENU_PRESET=ultra`): the start forces Series S
    /// and the cheapest picture, whatever the other rows say.
    pub weak: bool,
    /// Experimental opt-in kept by hand in the engine's file: the PC upscaler on Series S too.
    pub series_s_pc: bool,
    pub borderless: bool,
    pub ray_tracing: bool,
    /// Ray tracing on the card's own cores (set in F1): kept when the switch is not touched.
    pub hardware_rt: bool,
    /// Skip the movies before the world is first shown (`DARNER_SKIP_BINK=1`).
    pub skip_intro: bool,
    /// `NAME=value` settings with `;` between them, over all others.
    pub extra: String,
    /// Mods tab: the PC keys with Vehicle/Boat drive mode.
    pub pc_keys: bool,
    /// Mods tab: start in Vehicle/Boat drive mode.
    pub drive_start: bool,
    /// Mod loader: the mod folders' names in load order (the later wins).
    pub mod_order: Vec<String>,
    /// Mod loader: the mods switched on (a mod found new is off).
    pub mods_on: Vec<String>,
    /// Mod loader: what is picked of the mods' options, `<mod>.<option>` to choice.
    pub mod_opts: BTreeMap<String, String>,
    /// Mouse (steppers of the mod loader tab): index of the sensitivity steps.
    pub mouse_sens: usize,
    /// Aiming down sights.
    pub ads_sens: usize,
    pub invert_y: bool,
    /// Mods tab: the FPS panel shown at start.
    pub fps_hud: bool,
}

/// The PC icons mod that was a switch of its own before the mod loader: on unless that was off.
const MIGRATED: &str = "pc-icons-v3";
/// The shipped mods a fresh install starts with (the others are installed, off).
const DEFAULT_ON: [&str; 2] = ["pc-icons-v3", "pc-menus"];

/// Mouse sensitivity steps: 0.25 to 3.0.
pub(super) const SENS_STEPS: usize = 12;
pub(super) fn sens_value(step: usize) -> f32 {
    (step.min(SENS_STEPS - 1) + 1) as f32 * 0.25
}
fn sens_step(text: &str) -> Option<usize> {
    let v = text.parse::<f32>().ok()?;
    Some(((v / 0.25).round() as usize).clamp(1, SENS_STEPS) - 1)
}

/// The engine's upscaling modes (`DARNER_DLSS_MODE`, which AMD's PC upscaler takes too) and
/// their names; the first is no PC upscaler. From [`DLSS_FROM`] on, NVIDIA's DLSS upscaler
/// in that mode (`DARNER_MENU_FG_TYPE=dlss`, the mode as F1's `DARNER_MENU_DLSS`), for
/// GeForce RTX cards, where FSR 4 does not run.
pub(super) const PROFILES: [(&str, &str); 9] = [
    ("off", "Native (game's own anti-aliasing)"),
    ("quality", "FSR 4 Quality"),
    ("balanced", "FSR 4 Balanced"),
    ("performance", "FSR 4 Performance"),
    ("ultraperformance", "FSR 4 Ultra Performance"),
    ("quality", "DLSS Quality"),
    ("balanced", "DLSS Balanced"),
    ("performance", "DLSS Performance"),
    ("ultraperformance", "DLSS Ultra Performance"),
];
/// The first DLSS profile of [`PROFILES`]; the ones before it (but the first) are FSR 4's.
pub(super) const DLSS_FROM: usize = 5;

/// Whether profile `idx` is one of FSR 4's.
pub(super) fn is_fsr4(idx: usize) -> bool {
    (1..DLSS_FROM).contains(&idx)
}

/// Whether profile `idx` is one of DLSS's.
pub(super) fn is_dlss(idx: usize) -> bool {
    (DLSS_FROM..PROFILES.len()).contains(&idx)
}

/// F1's key for the DLSS mode, which the start reads (`play::settings`).
const DLSS_KEY: &str = "DARNER_MENU_DLSS";
/// The engine's resolutions (`DARNER_MENU_RES`), the height of their picture and their names;
/// the second is the default.
pub(super) const OUTPUTS: [(&str, u32, &str); 3] =
    [("1080to1440", 1440, "1440p from a 1080p scene"), ("1440", 1440, "1440p / 2K (2560x1440)"), ("4k", 2160, "4K (3840x2160)")];

/// The profile `idx` named with the scene height it upscales from to the output height:
/// Quality 2/3, Balanced 1/1.7, Performance 1/2, Ultra Performance 1/3, truncated.
pub(super) fn profile_label(idx: usize, output: u32) -> String {
    // The ratio comes from the mode key, so no index of PROFILES is hardcoded here.
    let from = match PROFILES[idx.min(PROFILES.len() - 1)].0 {
        "quality" => output * 2 / 3,
        "balanced" => output * 10 / 17,
        "performance" => output / 2,
        "ultraperformance" => output / 3,
        _ => return PROFILES[0].1.to_owned(),
    };
    format!("{} ({from}p \u{2192} {output}p)", PROFILES[idx].1)
}
pub(super) const CAPS: [(&str, &str); 4] =
    [("33.333", "30 fps"), ("25.000", "40 fps"), ("16.667", "60 fps"), ("0.000", "Uncapped")];

/// `DARNER_MENU_FPS` for a cap in milliseconds (1000 is the engine's "no cap").
fn fps_of(cap_ms: &str) -> u32 {
    match cap_ms.parse::<f64>() {
        Ok(ms) if ms >= 1.0 => ((1000.0 / ms).round() as u32).clamp(1, 1000),
        _ => 1000,
    }
}

/// A cap in milliseconds for `DARNER_MENU_FPS`.
fn cap_of(fps: u32) -> String {
    if fps >= 1000 { CAPS[3].0.to_owned() } else { format!("{:.3}", 1000.0 / f64::from(fps.max(1))) }
}

/// The user's working settings on this engine: 1440p, FSR 4 Quality with frame generation
/// 2x, no cap, ray tracing off.
impl Default for Choices {
    fn default() -> Self {
        Choices {
            exe: String::new(),
            fsr: 1,
            output: 1,
            framegen: true,
            fg_kind: String::new(),
            cap: CAPS[3].0.into(),
            series_s: false,
            weak: false,
            series_s_pc: false,
            borderless: true,
            ray_tracing: false,
            hardware_rt: false,
            skip_intro: false,
            extra: String::new(),
            pc_keys: true,
            drive_start: false,
            mod_order: Vec::new(),
            mods_on: DEFAULT_ON.map(String::from).to_vec(),
            mod_opts: BTreeMap::new(),
            mouse_sens: 3,
            ads_sens: 2,
            invert_y: false,
            fps_hud: true,
        }
    }
}

/// `key=value` lines (the last of a key stands, as the engine reads its file).
pub(super) fn lines(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

/// `text` with `key` set to `value`, its other lines as they are.
pub(super) fn with_line(text: &str, key: &str, value: &str) -> String {
    let mut out: Vec<&str> =
        text.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim() != key)).collect();
    let line = format!("{key}={value}");
    out.push(&line);
    out.join("\n") + "\n"
}

/// `text` without `key`'s lines.
fn without_line(text: &str, key: &str) -> String {
    text.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim() != key)).map(|l| format!("{l}\n")).collect()
}

/// The launcher's own key in the engine's file for the PC upscaler's mode (a `DARNER_MENU_`
/// name is never a switch of the run, and the F1 menu keeps lines it does not know).
const UPSCALE: &str = "DARNER_MENU_PC_UPSCALE";
/// F1's PRESETS row; only `ultra` is acted on at a start (`play::settings`), the rest only
/// set F1's rows when picked in the menu.
const PRESET: &str = "DARNER_MENU_PRESET";
/// The engine's settings version (`play::SETTINGS_VERSION`): a file without it is taken for
/// an older build's.
const VERSION: (&str, &str) = ("DARNER_MENU_SETTINGS_VERSION", "2");

impl Choices {
    /// Whether the PC upscaler (and its frame generation) is out: the run is Series S, picked or
    /// forced by the ultra preset, unless `DARNER_SERIES_S_PC_FSR=1` is in the engine's file.
    pub(super) fn no_pc_fsr(&self) -> bool {
        (self.series_s || self.weak) && !self.series_s_pc
    }

    /// From the launcher's file, the overlay's and the engine's.
    pub(super) fn read(own: &str, menu: &str, engine: &str) -> Choices {
        let (own, menu, engine) = (lines(own), lines(menu), lines(engine));
        let mut c = Choices::default();
        let on = |key: &str, unset: bool| own.get(key).map_or(unset, |v| v == "1");
        c.exe = own.get("exe").cloned().unwrap_or_default();
        c.extra = own.get("extra").cloned().unwrap_or_default();
        c.skip_intro = on("skip_intro", c.skip_intro);
        c.mod_opts = own.get("mod_opts").map(|t| super::mods::parse_opts(t)).unwrap_or_default();
        c.mouse_sens = own.get("mouse_sens").and_then(|v| sens_step(v)).unwrap_or(c.mouse_sens);
        c.ads_sens = own.get("ads_sens").and_then(|v| sens_step(v)).unwrap_or(c.ads_sens);
        c.invert_y = on("mouse_invert_y", c.invert_y);
        c.pc_keys = on("pc_keys", c.pc_keys);
        c.drive_start = on("drive_start", c.drive_start);
        let list = |k: &str| own.get(k).map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>());
        c.mod_order = list("mod_order").unwrap_or_default();
        c.mods_on = list("mods_on").unwrap_or_else(|| match own.get("pc_icons").map(String::as_str) {
            // The old PC icons switch carries over to its mod; a fresh file gets the shipped set.
            Some("0") => Vec::new(),
            Some(_) => vec![MIGRATED.into()],
            None => DEFAULT_ON.map(String::from).to_vec(),
        });
        c.fps_hud = menu.get("fps_stats").map_or(c.fps_hud, |v| v == "1");
        // The picture: the engine's file, which F1 writes too.
        let get = |k: &str| engine.get(k).map(String::as_str);
        if let Some(at) = get("DARNER_MENU_RES").and_then(|r| OUTPUTS.iter().position(|(k, _, _)| *k == r)) {
            c.output = at;
        }
        if let Some(kind) = get("DARNER_MENU_FG_TYPE") {
            // (Another kind picked in F1, DLSS's or FSR 3: no PC upscaler of ours.)
            c.fsr = if kind == "fsr4" { get(UPSCALE).and_then(|m| PROFILES[..DLSS_FROM].iter().position(|(k, _)| *k == m)).filter(|at| *at != 0).unwrap_or(1) } else { 0 };
            if kind != "fsr4" {
                c.fg_kind = kind.to_owned();
            }
            // DLSS's kind with one of the upscaling modes (from here or F1): that DLSS profile.
            // DLAA, off or no mode saved stay "Native", as before.
            if kind == "dlss"
                && let Some(at) = get(DLSS_KEY).and_then(|m| PROFILES[DLSS_FROM..].iter().position(|(k, _)| *k == m))
            {
                c.fsr = DLSS_FROM + at;
            }
        }
        if let Some(n) = get("DARNER_MENU_FRAMEGEN") {
            c.framegen = n.parse::<u32>().is_ok_and(|n| n >= 1);
        }
        if let Some(fps) = get("DARNER_MENU_FPS").and_then(|f| f.parse::<u32>().ok()).filter(|f| (1..=1000).contains(f)) {
            c.cap = cap_of(fps);
        }
        if let Some(console) = get("DARNER_MENU_CONSOLE") {
            c.series_s = console == "series-s";
        }
        c.weak = get(PRESET) == Some("ultra");
        c.series_s_pc = get("DARNER_SERIES_S_PC_FSR") == Some("1");
        if let Some(rt) = get("DARNER_MENU_RT") {
            (c.ray_tracing, c.hardware_rt) = (rt != "off", rt == "hardware");
        }
        if !engine.is_empty() {
            c.borderless = matches!(get("DARNER_FULLSCREEN"), Some("1" | "stretch"));
        }
        c
    }

    /// The launcher's file: `old` with the lines that are ours set, the others (ReVIctory's
    /// own choices) as they are.
    pub(super) fn own(&self, old: &str) -> String {
        let bit = |b: bool| if b { "1" } else { "0" };
        let (order, on) = (self.mod_order.join(","), self.mods_on.join(","));
        let (opts, sens, ads) = (super::mods::opts_text(&self.mod_opts), format!("{:.2}", sens_value(self.mouse_sens)), format!("{:.2}", sens_value(self.ads_sens)));
        let all = [
            ("exe", self.exe.as_str()),
            ("mod_opts", opts.as_str()),
            ("mouse_sens", sens.as_str()),
            ("ads_sens", ads.as_str()),
            ("mouse_invert_y", bit(self.invert_y)),
            ("mod_order", order.as_str()),
            ("mods_on", on.as_str()),
            ("skip_intro", bit(self.skip_intro)),
            ("pc_keys", bit(self.pc_keys)),
            ("drive_start", bit(self.drive_start)),
            ("extra", self.extra.as_str()),
        ];
        all.iter().fold(old.to_owned(), |text, (k, v)| with_line(&text, k, &v.replace(['\r', '\n'], " ")))
    }

    /// The overlay's file with what both can change.
    pub(super) fn menu(&self, old: &str) -> String {
        // FPS stats: the same switch as F3 in the game.
        with_line(old, "fps_stats", if self.fps_hud { "1" } else { "0" })
    }

    /// The engine's file (`old`, which F1 may have written) with the picture chosen here;
    /// its other lines stay.
    pub(super) fn engine(&self, old: &str) -> String {
        // Only a row changed here (or missing) is written: F1's values the window cannot show
        // (frame generation 3x/4x, a frame rate between its caps, stretch) were written over
        // whenever the window closed after a game, F1's SAVE AND RESTART lost.
        let (was, has) = (Choices::read("", "", old), lines(old));
        let write = |key: &str, same: bool| !same || !has.contains_key(key);
        let picture_same = self.fsr == was.fsr && self.fg_kind == was.fg_kind;
        let fsr = self.fsr.min(PROFILES.len() - 1);
        let (pc_fsr, dlss) = (is_fsr4(fsr), is_dlss(fsr));
        let mut text = old.to_owned();
        if write("DARNER_MENU_RES", self.output == was.output) {
            text = with_line(&text, "DARNER_MENU_RES", OUTPUTS[self.output.min(OUTPUTS.len() - 1)].0);
        }
        // FSR 4's kind is what turns the PC upscaler on in this engine, DLSS's (with its mode)
        // DLSS's upscaler. Native, the kind chosen here (`fg_kind`), else another picked in F1
        // (DLSS's, FSR 3's), is left as it is.
        let kept = (!self.fg_kind.is_empty()).then(|| self.fg_kind.clone()).or_else(|| lines(old).get("DARNER_MENU_FG_TYPE").cloned());
        let kind = if dlss { Some("dlss".to_owned()) } else { kept.filter(|k| !pc_fsr && k != "fsr4") };
        if write("DARNER_MENU_FG_TYPE", picture_same) {
            text = with_line(&text, "DARNER_MENU_FG_TYPE", if pc_fsr { "fsr4" } else { kind.as_deref().unwrap_or("auto") });
            if dlss {
                text = with_line(&text, DLSS_KEY, PROFILES[fsr].0);
            } else if lines(old).get(DLSS_KEY).is_some_and(|m| PROFILES[DLSS_FROM..].iter().any(|(k, _)| k == m)) {
                // Away from a DLSS profile: the game's own picture, as "Native" says (F1's DLAA stays).
                text = with_line(&text, DLSS_KEY, "off");
            }
        }
        // DLSS's and FSR 3's frame generation run without the PC upscaler; the engine itself
        // leaves them off where NVIDIA's files (or the DLSS upscaling FSR 3 rides on) are missing.
        let fg_runs = pc_fsr || matches!(kind.as_deref(), Some("dlss" | "fsr"));
        if write(UPSCALE, picture_same) {
            text = with_line(&text, UPSCALE, if pc_fsr { PROFILES[fsr].0 } else { "off" });
        }
        if write("DARNER_MENU_FRAMEGEN", picture_same && self.framegen == was.framegen) {
            text = with_line(&text, "DARNER_MENU_FRAMEGEN", if self.framegen && fg_runs { "2" } else { "0" });
        }
        if write("DARNER_MENU_FPS", self.cap == was.cap) {
            text = with_line(&text, "DARNER_MENU_FPS", &fps_of(&self.cap).to_string());
        }
        if write("DARNER_MENU_CONSOLE", self.series_s == was.series_s) {
            text = with_line(&text, "DARNER_MENU_CONSOLE", if self.series_s { "series-s" } else { "series-x" });
        }
        // Only a change made here is written: F1's own preset (low, medium...) stays otherwise.
        if self.weak != was.weak {
            text = with_line(&text, PRESET, if self.weak { "ultra" } else { "custom" });
        }
        let rt = match (self.ray_tracing, self.hardware_rt) {
            (false, _) => "off",
            (true, true) => "hardware",
            (true, false) => "software",
        };
        if write("DARNER_MENU_RT", (self.ray_tracing, self.hardware_rt) == (was.ray_tracing, was.hardware_rt)) {
            text = with_line(&text, "DARNER_MENU_RT", rt);
        }
        if self.borderless != was.borderless || old.trim().is_empty() {
            text = if self.borderless { with_line(&text, "DARNER_FULLSCREEN", "1") } else { without_line(&text, "DARNER_FULLSCREEN") };
        }
        // Last, as the engine writes it.
        let version = lines(&text).get(VERSION.0).cloned().unwrap_or_else(|| VERSION.1.to_owned());
        with_line(&text, VERSION.0, &version)
    }

    /// The switches a run gets over the engine's file, as `play --set NAME=value` takes them.
    /// (`VICTORY_X` is taken as `DARNER_X`: the mods and the typed line keep their names.)
    pub(super) fn settings(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut set = |k: &str, v: &str| out.insert(k.to_owned(), v.to_owned());
        // The PC upscaler's mode (the engine's own default is quality).
        // (DLSS's profiles: the start takes the mode from `DARNER_MENU_DLSS`, which `engine` writes.)
        if is_fsr4(self.fsr) && !self.no_pc_fsr() {
            set("DARNER_DLSS_MODE", PROFILES[self.fsr].0);
        }
        if self.skip_intro {
            set("DARNER_SKIP_BINK", "1");
        }
        // Mods tab (the patches of the enabled mods are composed at Play: `mods::prepare`).
        set("DARNER_PC_KEYS", if self.pc_keys { "1" } else { "0" });
        // The mouse beside the PC keys is the engine's native one (raw input, no screen edge to
        // hit); its look stick (DARNER_MOUSE_CAPTURE) stops where the cursor does.
        if self.pc_keys {
            set("DARNER_MNK", "1");
        }
        if self.pc_keys && self.drive_start {
            set("DARNER_START_IN_DRIVE", "1");
        }
        set("DARNER_PC_MOUSE_SENS", &format!("{:.2}", sens_value(self.mouse_sens)));
        set("DARNER_ADS_SENS", &format!("{:.2}", sens_value(self.ads_sens)));
        set("DARNER_MOUSE_INVERT_Y", if self.invert_y { "1" } else { "0" });
        set("DARNER_PANEL", if self.fps_hud { "1" } else { "0" });
        out.extend(extra(&self.extra));
        out
    }
}

/// The settings typed in: `VICTORY_` and `DARNER_` names only, the rest is left out.
pub(super) fn extra(text: &str) -> BTreeMap<String, String> {
    text.split([';', '\n'])
        .filter_map(|part| part.split_once('='))
        .map(|(k, v)| (k.trim().to_uppercase(), v.trim().to_owned()))
        .filter(|(k, _)| {
            k.strip_prefix("VICTORY_").or_else(|| k.strip_prefix("DARNER_")).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_labels_follow_the_output() {
        let all = |h| (1..4).map(|i| profile_label(i, h)).collect::<Vec<_>>();
        assert_eq!(profile_label(4, 1440), format!("FSR 4 Ultra Performance (480p {} 1440p)", '\u{2192}'));
        let arrow = '\u{2192}';
        assert_eq!(
            all(1440),
            [format!("FSR 4 Quality (960p {arrow} 1440p)"), format!("FSR 4 Balanced (847p {arrow} 1440p)"), format!("FSR 4 Performance (720p {arrow} 1440p)")]
        );
        assert_eq!(all(2160)[1], format!("FSR 4 Balanced (1270p {arrow} 2160p)"));
        assert_eq!(profile_label(0, 1440), PROFILES[0].1);
    }

    /// The defaults are the user's working Darner start: `--res 1440 --fg-type fsr4
    /// --framegen 2 --fps 1000`, ray tracing off.
    #[test]
    fn the_defaults_are_the_working_start() {
        let text = Choices::default().engine("");
        let e = lines(&text);
        assert_eq!(e["DARNER_MENU_RES"], "1440");
        assert_eq!(e["DARNER_MENU_FG_TYPE"], "fsr4");
        assert_eq!(e["DARNER_MENU_FRAMEGEN"], "2");
        assert_eq!(e["DARNER_MENU_FPS"], "1000");
        assert_eq!(e["DARNER_MENU_RT"], "off");
        assert_eq!(e["DARNER_MENU_CONSOLE"], "series-x");
        assert_eq!(e["DARNER_FULLSCREEN"], "1");
        assert!(text.ends_with("DARNER_MENU_SETTINGS_VERSION=2\n"), "the version line is the last: {text}");
        assert_eq!(Choices::default().settings()["DARNER_DLSS_MODE"], "quality");
        assert_eq!(Choices::read("", "", ""), Choices::default());
    }

    #[test]
    fn the_picture_maps_onto_the_engines_file_and_back() {
        let c = Choices { fsr: 3, output: 2, framegen: false, cap: "16.667".into(), series_s: true, borderless: false, ray_tracing: true, ..Choices::default() };
        let text = c.engine("DARNER_PANEL_SEE=50\nDARNER_FULLSCREEN=1\nDARNER_MENU_RES=1440\n");
        let e = lines(&text);
        assert_eq!((e["DARNER_MENU_RES"].as_str(), e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_PC_UPSCALE"].as_str()), ("4k", "fsr4", "performance"));
        assert_eq!((e["DARNER_MENU_FRAMEGEN"].as_str(), e["DARNER_MENU_FPS"].as_str()), ("0", "60"));
        assert_eq!((e["DARNER_MENU_CONSOLE"].as_str(), e["DARNER_MENU_RT"].as_str()), ("series-s", "software"));
        assert_eq!(e["DARNER_PANEL_SEE"], "50", "F1's other rows stay");
        assert!(!e.contains_key("DARNER_FULLSCREEN"));
        assert_eq!(text.matches("DARNER_MENU_RES=").count(), 1);
        assert_eq!(Choices::read("", "", &text), c);
        // The upscaler off: no FSR 4 kind, so no frame generation of ours either.
        let off = Choices { fsr: 0, framegen: true, ..Choices::default() };
        let e = lines(&off.engine(""));
        assert_eq!((e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_FRAMEGEN"].as_str()), ("auto", "0"));
        assert!(!off.settings().contains_key("DARNER_DLSS_MODE"));
        // What F1 changed is what the window shows next: hardware rays stay hardware.
        let f1 = Choices::read("", "", "DARNER_MENU_RT=hardware\nDARNER_MENU_FPS=30\nDARNER_MENU_FG_TYPE=dlss\nDARNER_MENU_FRAMEGEN=3\n");
        assert_eq!((f1.ray_tracing, f1.hardware_rt, f1.cap.as_str(), f1.fsr), (true, true, "33.333", 0));
        let e = lines(&f1.engine("DARNER_MENU_FG_TYPE=dlss\n"));
        assert_eq!((e["DARNER_MENU_RT"].as_str(), e["DARNER_MENU_FG_TYPE"].as_str()), ("hardware", "dlss"));
    }

    #[test]
    fn fsr_4_ultra_performance_round_trips() {
        let c = Choices { fsr: 4, ..Choices::default() };
        assert_eq!(PROFILES[4], ("ultraperformance", "FSR 4 Ultra Performance"));
        assert!(is_fsr4(4) && !is_dlss(4) && is_dlss(DLSS_FROM));
        let text = c.engine("");
        let e = lines(&text);
        assert_eq!((e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_PC_UPSCALE"].as_str()), ("fsr4", "ultraperformance"));
        assert_eq!(c.settings()["DARNER_DLSS_MODE"], "ultraperformance");
        assert_eq!(Choices::read("", "", &text), c);
        // An older file names the mode, not an index, so it still reads.
        assert_eq!(Choices::read("", "", "DARNER_MENU_FG_TYPE=fsr4\nDARNER_MENU_PC_UPSCALE=ultraperformance\n").fsr, 4);
        assert_eq!(Choices::read("", "", "DARNER_MENU_FG_TYPE=fsr4\nDARNER_MENU_PC_UPSCALE=performance\n").fsr, 3);
    }

    #[test]
    fn the_weak_pc_preset_is_f1s_ultra_preset() {
        let on = Choices { weak: true, ..Choices::default() };
        let text = on.engine("");
        assert_eq!(lines(&text)["DARNER_MENU_PRESET"], "ultra");
        assert!(Choices::read("", "", &text).weak);
        // Ultra forces Series S, so there is no PC upscaler mode of ours...
        assert!(!on.settings().contains_key("DARNER_DLSS_MODE"));
        // ... unless the experimental opt-in is in the engine's file.
        let opt = Choices::read("", "", &format!("{text}DARNER_SERIES_S_PC_FSR=1\n"));
        assert!(opt.series_s_pc && !opt.no_pc_fsr() && Choices { fsr: 1, ..opt }.settings().contains_key("DARNER_DLSS_MODE"));
        assert!(Choices { series_s: true, ..Choices::default() }.no_pc_fsr());
        // Off again writes "custom"; untouched, F1's own preset stays.
        assert_eq!(lines(&Choices::default().engine(&text))["DARNER_MENU_PRESET"], "custom");
        let low = "DARNER_MENU_PRESET=low\n";
        assert_eq!(lines(&Choices::default().engine(low))["DARNER_MENU_PRESET"], "low");
        assert!(!Choices::read("", "", low).weak);
        assert!(!lines(&Choices::default().engine("")).contains_key("DARNER_MENU_PRESET"));
    }

    #[test]
    fn dlss_profiles_come_after_fsr_4s_and_map_onto_f1s_dlss_mode() {
        let arrow = '\u{2192}';
        let labels = (DLSS_FROM..PROFILES.len()).map(|i| profile_label(i, 1440)).collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                format!("DLSS Quality (960p {arrow} 1440p)"),
                format!("DLSS Balanced (847p {arrow} 1440p)"),
                format!("DLSS Performance (720p {arrow} 1440p)"),
                format!("DLSS Ultra Performance (480p {arrow} 1440p)"),
            ]
        );
        for (fsr, mode) in [(5, "quality"), (6, "balanced"), (7, "performance"), (8, "ultraperformance")] {
            let c = Choices { fsr, fg_kind: "dlss".into(), ..Choices::default() };
            let text = c.engine("DARNER_MENU_FG_TYPE=fsr4\nDARNER_MENU_PC_UPSCALE=balanced\n");
            let e = lines(&text);
            assert_eq!((e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_DLSS"].as_str()), ("dlss", mode));
            assert_eq!((e["DARNER_MENU_PC_UPSCALE"].as_str(), e["DARNER_MENU_FRAMEGEN"].as_str()), ("off", "2"));
            // The start takes DLSS's mode from the file, not as FSR 4's PC upscaler.
            assert!(!c.settings().contains_key("DARNER_DLSS_MODE"));
            assert_eq!(Choices::read("", "", &text), c);
            // Picked with FSR 4's kind kept from before: still DLSS's.
            assert_eq!(lines(&Choices { fg_kind: String::new(), ..c.clone() }.engine(&text))["DARNER_MENU_FG_TYPE"], "dlss");
            // Back to Native: the game's own picture, DLSS's upscaler off.
            let native = Choices { fsr: 0, ..c.clone() }.engine(&text);
            assert_eq!(lines(&native)["DARNER_MENU_DLSS"], "off");
            assert_eq!(Choices::read("", "", &native).fsr, 0);
            // And FSR 4 Quality from there.
            let fsr4 = lines(&Choices { fsr: 1, ..c }.engine(&text));
            assert_eq!((fsr4["DARNER_MENU_FG_TYPE"].as_str(), fsr4["DARNER_MENU_PC_UPSCALE"].as_str()), ("fsr4", "quality"));
        }
        // F1's DLAA is not one of these: Native, and saving from here keeps it.
        let dlaa = "DARNER_MENU_FG_TYPE=dlss\nDARNER_MENU_DLSS=dlaa\n";
        let c = Choices::read("", "", dlaa);
        assert_eq!(c.fsr, 0);
        assert_eq!(lines(&c.engine(dlaa))["DARNER_MENU_DLSS"], "dlaa");
    }

    #[test]
    fn revictorys_lines_of_the_launcher_file_stay() {
        let c = Choices {
            exe: r"C:\a b\game.exe".into(),
            skip_intro: true,
            extra: "VICTORY_A=1; VICTORY_B=2=3".into(),
            pc_keys: false,
            drive_start: true,
            mod_order: vec!["b".into(), "a".into()],
            mods_on: vec!["b".into()],
            mod_opts: [("a.x".to_owned(), "y".to_owned()), ("b.k".to_owned(), "v".to_owned())].into(),
            mouse_sens: 11,
            ads_sens: 0,
            invert_y: true,
            fps_hud: false,
            ..Choices::default()
        };
        let old = "exe=old\nray_tracing=1\nfast=1\nthreads=auto\nprepare=1\nextra=VICTORY_ESC_MENU=1\n";
        let own = c.own(old);
        for kept in ["ray_tracing=1\n", "fast=1\n", "threads=auto\n", "prepare=1\n"] {
            assert!(own.contains(kept), "{kept:?} of ReVIctory's stays: {own}");
        }
        assert_eq!(own.matches("exe=").count(), 1);
        let menu = c.menu("cheats=1\nfsr_profile=quality\n");
        assert!(menu.contains("cheats=1\n") && menu.contains("fsr_profile=quality\n"), "the overlay's other settings stay: {menu}");
        assert_eq!(Choices::read(&own, &menu, &c.engine("")), c);
        // ReVIctory's own ray tracing line is not this engine's.
        assert!(!Choices::read("ray_tracing=1\n", "", "").ray_tracing);
    }

    #[test]
    fn what_a_run_gets() {
        let d = Choices::default().settings();
        assert_eq!((d["DARNER_PC_KEYS"].as_str(), d["DARNER_PANEL"].as_str()), ("1", "1"));
        assert!(!d.contains_key("DARNER_START_IN_DRIVE") && !d.contains_key("DARNER_SKIP_BINK"));
        assert_eq!((d["DARNER_PC_MOUSE_SENS"].as_str(), d["DARNER_ADS_SENS"].as_str(), d["DARNER_MOUSE_INVERT_Y"].as_str()), ("1.00", "0.75", "0"));
        let m = Choices { pc_keys: false, drive_start: true, fps_hud: false, skip_intro: true, ..Choices::default() }.settings();
        assert_eq!((m["DARNER_PC_KEYS"].as_str(), m["DARNER_PANEL"].as_str(), m["DARNER_SKIP_BINK"].as_str()), ("0", "0", "1"));
        assert!(!m.contains_key("DARNER_START_IN_DRIVE"));
        // Series S has no PC upscaler mode of ours.
        assert!(!Choices { series_s: true, ..Choices::default() }.settings().contains_key("DARNER_DLSS_MODE"));
        // What is typed in goes over the rest; only the engine's settings, under either name.
        let typed = Choices { extra: "victory_esc_menu = 1; PATH=x; VICTORY_=2; DARNER_A B=1; darner_panel=0".into(), ..Choices::default() };
        let s = typed.settings();
        assert_eq!((s["VICTORY_ESC_MENU"].as_str(), s["DARNER_PANEL"].as_str()), ("1", "0"));
        assert_eq!(extra(&typed.extra).len(), 2);
        // The old PC icons switch carries over to its mod; other mods start off.
        assert!(Choices::read("pc_icons=0", "", "").mods_on.is_empty());
        assert_eq!(Choices::read("pc_icons=1", "", "").mods_on, ["pc-icons-v3"]);
        assert_eq!(Choices::read("", "", "").mods_on, DEFAULT_ON);
        assert_eq!((Choices::read("mouse_sens=1.0", "", "").mouse_sens, Choices::read("mouse_sens=9", "", "").mouse_sens, Choices::read("mouse_sens=junk", "", "").mouse_sens), (3, 11, 3));
        // Caps to the engine's frames a second and back.
        assert_eq!((fps_of("33.333"), fps_of("25.000"), fps_of("16.667"), fps_of("0.000")), (30, 40, 60, 1000));
        assert_eq!((cap_of(30).as_str(), cap_of(1000).as_str()), ("33.333", "0.000"));
    }
}

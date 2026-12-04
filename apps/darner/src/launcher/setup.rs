//! The first-run setup: finds the game, puts this program beside it, writes the data folder
//! and AMD's FidelityFX files, takes the launcher's background from the user's own game
//! files, picks a picture for the monitor on a fresh install, and makes a desktop shortcut.
//! (Translating the shaders and making the pipelines is the launcher's own `Job::WarmAll`.)
//!
//! Nothing of the game's is in this program: the background and the fonts are read at run
//! time from files on the user's machine.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::TITLE;
use super::choices::Choices;

/// Written into the data folder when a setup has finished (or was not needed).
const MARKER: &str = "sebastianvi-setup.txt";
/// The program's name beside the game.
pub(super) const PROGRAM: &str = "SebastianVI.exe";
/// The game's own splash picture, a plain file of its folder.
const SPLASH: &str = "xbs_splash.png";
/// Where the launcher's background is kept (a picture of the user's own can be put there too).
const ART_DIR: &str = "launcher-art";

/// AMD's FidelityFX SDK 2.4.0 files (MIT licence, unmodified and signed by AMD), with their
/// licence: in the program when the build found them in `apps/darner/redist/fidelityfx-2.4.0`.
#[cfg(fidelityfx_embedded)]
const FIDELITYFX: &[(&str, &[u8])] = &[
    ("LICENSE.txt", include_bytes!("../../redist/fidelityfx-2.4.0/LICENSE.txt")),
    ("amd_fidelityfx_loader_dx12.dll", include_bytes!("../../redist/fidelityfx-2.4.0/amd_fidelityfx_loader_dx12.dll")),
    ("amd_fidelityfx_upscaler_dx12.dll", include_bytes!("../../redist/fidelityfx-2.4.0/amd_fidelityfx_upscaler_dx12.dll")),
    ("amd_fidelityfx_framegeneration_dx12.dll", include_bytes!("../../redist/fidelityfx-2.4.0/amd_fidelityfx_framegeneration_dx12.dll")),
];
#[cfg(not(fidelityfx_embedded))]
const FIDELITYFX: &[(&str, &[u8])] = &[];

/// Whether the wizard is shown: no setup has finished, and this is not a working install
/// already (settings kept and the game beside us).
pub(super) fn needed(home: &Path, here: &Path) -> bool {
    !home.join(MARKER).is_file() && !(home.join(crate::play::SETTINGS_FILE).is_file() && here.join(TITLE).is_file())
}

pub(super) fn mark_done(home: &Path) -> Result<()> {
    std::fs::create_dir_all(home)?;
    Ok(std::fs::write(home.join(MARKER), "done\n")?)
}

/// The game's executables found in the usual places: beside us, then every drive's root and
/// common game folders, two folders deep.
pub(super) fn find_games(here: &Path) -> Vec<PathBuf> {
    let mut roots = vec![here.to_path_buf()];
    // (A scratch run never finds the real game: only beside itself and beside its scratch home.)
    if let Some(scratch) = std::env::var_os("SEBASTIANVI_SCRATCH_HOME").filter(|v| !v.is_empty()) {
        roots.extend(Path::new(&scratch).parent().map(Path::to_path_buf));
        return find_under(&roots);
    }
    for letter in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        if !drive.is_dir() {
            continue;
        }
        for sub in ["", "Games", "XboxGames", "Program Files", "Program Files (x86)", "Program Files\\ModifiableWindowsApps"] {
            roots.push(drive.join(sub));
        }
    }
    for var in ["USERPROFILE"] {
        if let Some(user) = std::env::var_os(var).map(PathBuf::from) {
            roots.extend(["Desktop", "Downloads", "Documents", "Games"].map(|d| user.join(d)));
        }
    }
    find_under(&roots)
}

/// `TITLE` in `roots` themselves, their folders and those folders' folders.
fn find_under(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut look = |dir: &Path| {
        let exe = dir.join(TITLE);
        if exe.is_file() && !found.contains(&exe) {
            found.push(exe);
        }
    };
    let folders = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
    };
    for root in roots {
        look(root);
        for one in folders(root) {
            look(&one);
            // (A drive's root has many folders: only the game folders are gone into deeper.)
            if root.parent().is_some() {
                folders(&one).iter().for_each(|two| look(two));
            }
        }
    }
    found
}

/// The main monitor's picture: width, height, refresh rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Display {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

pub(super) fn display() -> Display {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    // SAFETY: a zeroed description with its size set, filled by Windows for the main monitor.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    // SAFETY: as above.
    if unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } == 0 {
        return Display { width: 1920, height: 1080, hz: 60 };
    }
    Display { width: mode.dmPelsWidth, height: mode.dmPelsHeight, hz: mode.dmDisplayFrequency.max(1) }
}

/// The picture for a monitor on a fresh install: (output, upscaler profile, frame generation)
/// as indexes of `choices::OUTPUTS` and `choices::PROFILES`.
/// 4K takes FSR 4 Performance (a 1080p scene); 1440p takes Quality; smaller monitors take the
/// 1080p scene. Frame generation only where the monitor can show its frames (100 Hz and up).
pub(super) fn defaults_for(d: Display) -> (usize, usize, bool) {
    let (output, fsr) = match d.height {
        h if h >= 2160 => (2, 3),
        h if h >= 1440 => (1, 1),
        _ => (0, 1),
    };
    (output, fsr, d.hz >= 100)
}

/// The video card's make, for the upscaler and frame generation it can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gpu {
    /// AMD RDNA 4: FSR 4 (upscaler and frame generation).
    Rdna4,
    /// Any other AMD card: no FSR 4, so FSR 3 frame generation.
    OlderAmd,
    /// NVIDIA: DLSS (upscaler and frame generation), from NVIDIA's own files.
    Nvidia,
    /// Anything else, or not found: today's defaults.
    Other,
}

/// RDNA 4's PCI device ids (RX 9070 XT, 9070, 9060 family): as `darner-gpu`'s `RDNA4`, which
/// this program does not link.
const RDNA4: [u32; 3] = [0x7550, 0x7551, 0x7590];

/// The make of a card by its PCI vendor and device ids.
pub(super) fn gpu_of(vendor: u32, device: u32) -> Gpu {
    match vendor {
        0x1002 if RDNA4.contains(&device) => Gpu::Rdna4,
        0x1002 => Gpu::OlderAmd,
        0x10DE => Gpu::Nvidia,
        _ => Gpu::Other,
    }
}

/// The main video card: the DXGI adapter with the most dedicated memory (a laptop's iGPU and
/// Microsoft's software adapter come last). `Gpu::Other` when DXGI does not answer.
pub(super) fn gpu() -> Gpu {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: plain DXGI queries; the factory and adapters are released on drop.
    let best = unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Gpu::Other };
        (0..).map_while(|i| factory.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok()).max_by_key(|d| d.DedicatedVideoMemory)
    };
    best.map_or(Gpu::Other, |d| gpu_of(d.VendorId, d.DeviceId))
}

/// What a card changes of the monitor's picture on a fresh install: the PC upscaler profile
/// (0: none of ours) and the frame generation kind. RDNA 4 keeps FSR 4 (profile and kind as
/// `defaults_for` and `Choices::default` have them: `None`). FSR 4 does not run on other
/// cards, so they take no upscaler of ours: older AMD FSR 3 frame generation, NVIDIA the
/// launcher's DLSS Quality profile and DLSS frame generation.
fn gpu_picture(gpu: Gpu) -> Option<(usize, &'static str)> {
    match gpu {
        Gpu::OlderAmd => Some((0, "fsr")),
        Gpu::Nvidia => Some((super::choices::DLSS_FROM, "dlss")),
        Gpu::Rdna4 | Gpu::Other => None,
    }
}

/// `c` for a setup: on a fresh install (no settings file of the engine's) the picture is the
/// monitor's defaults and the card's; with a settings file NOTHING of the picture is touched.
pub(super) fn with_defaults(mut c: Choices, d: Display, gpu: Gpu, fresh: bool) -> Choices {
    if fresh {
        (c.output, c.fsr, c.framegen) = defaults_for(d);
        if let Some((fsr, kind)) = gpu_picture(gpu) {
            (c.fsr, c.fg_kind) = (fsr, kind.to_owned());
        }
        // FSR 3 frame generation only runs on the DLSS upscaling path (NVIDIA files), so an
        // older AMD card would show it on without it running: off until the user turns it on.
        if matches!(gpu, Gpu::OlderAmd) {
            c.framegen = false;
        }
        c.borderless = true;
    }
    c
}

/// Whether NVIDIA's files for DLSS are found (`Get-NVIDIA-DLSS.cmd` fetches them; this program
/// never downloads). Without them the engine starts with the game's own picture.
pub(super) fn has_dlss(here: &Path) -> bool {
    crate::play::has_nvidia_files(here)
}

/// This program beside the game: `Ok(None)` when it is there already, else the copy made
/// (one already there is kept as `SebastianVI.exe.bak-setup`).
pub(super) fn install_program(me: &Path, game_dir: &Path) -> Result<Option<PathBuf>> {
    let target = game_dir.join(PROGRAM);
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if same(me, &target) {
        return Ok(None);
    }
    if target.is_file() {
        std::fs::copy(&target, game_dir.join(format!("{PROGRAM}.bak-setup"))).context("the program already there could not be backed up")?;
    }
    std::fs::copy(me, &target).with_context(|| format!("{} could not be written", target.display()))?;
    Ok(Some(target))
}

/// The data folder with its sub-folders, and AMD's files where they are missing (a copy
/// already there is never written over). Says how many files were written.
pub(super) fn install_data(home: &Path) -> Result<usize> {
    for dir in ["", "logs", "mods", ART_DIR] {
        std::fs::create_dir_all(home.join(dir))?;
    }
    let dir = home.join("fidelityfx-2.4.0");
    let mut written = 0;
    for (name, bytes) in FIDELITYFX {
        let file = dir.join(name);
        if !file.is_file() {
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&file, bytes).with_context(|| format!("{} could not be written", file.display()))?;
            written += 1;
        }
    }
    Ok(written)
}

/// Whether AMD's files are in the data folder (FSR 4 and frame generation need them).
pub(super) fn has_fidelityfx(home: &Path) -> bool {
    ["amd_fidelityfx_loader_dx12.dll", "amd_fidelityfx_upscaler_dx12.dll", "amd_fidelityfx_framegeneration_dx12.dll"]
        .iter()
        .all(|f| home.join("fidelityfx-2.4.0").join(f).is_file())
}

/// The launcher's background, if the user's machine has one.
pub(super) fn background(home: &Path) -> Option<PathBuf> {
    ["background.png", "background.jpg"].iter().map(|n| home.join(ART_DIR).join(n)).find(|p| p.is_file())
}

/// Takes the background from the game's own splash picture in the user's game folder, once.
/// `Ok(false)`: the game has no such file (the launcher keeps its plain gradient).
pub(super) fn install_art(home: &Path, game_dir: &Path) -> Result<bool> {
    if background(home).is_some() {
        return Ok(true);
    }
    let splash = game_dir.join(SPLASH);
    if !splash.is_file() {
        return Ok(false);
    }
    std::fs::create_dir_all(home.join(ART_DIR))?;
    std::fs::copy(&splash, home.join(ART_DIR).join("background.png"))?;
    Ok(true)
}

/// A shortcut to `target` named SebastianVI on the desktop (`desktop`, or the user's own).
/// shortcut: made by Windows' own script host through PowerShell, not COM calls of ours;
/// upgrade if a machine without PowerShell must be served.
pub(super) fn shortcut(target: &Path, desktop: Option<&Path>) -> Result<PathBuf> {
    use std::os::windows::process::CommandExt;
    let script = "$d = if ($env:SVI_DESKTOP) { $env:SVI_DESKTOP } else { [Environment]::GetFolderPath('Desktop') }; \
                  $l = Join-Path $d 'SebastianVI.lnk'; $s = (New-Object -ComObject WScript.Shell).CreateShortcut($l); \
                  $s.TargetPath = $env:SVI_TARGET; $s.WorkingDirectory = Split-Path $env:SVI_TARGET; $s.IconLocation = $env:SVI_TARGET + ',0'; \
                  $s.Description = 'SebastianVI'; $s.Save(); Write-Output $l";
    // (The paths go in the environment, never into the script's text.)
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]).env("SVI_TARGET", target).creation_flags(super::CREATE_NO_WINDOW);
    match desktop {
        Some(d) => cmd.env("SVI_DESKTOP", d),
        None => cmd.env_remove("SVI_DESKTOP"),
    };
    let out = cmd.output().context("PowerShell could not be started")?;
    let link = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    anyhow::ensure!(out.status.success() && link.is_file(), "the shortcut could not be made: {}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(link)
}

/// What an install that needs no wizard still gets at a start: the folders, AMD's files where
/// missing, the background. Failures are not the user's problem here.
pub(super) fn quiet(home: &Path, game_dir: Option<&Path>) {
    let _ = install_data(home);
    if let Some(dir) = game_dir {
        let _ = install_art(home, dir);
    }
    let _ = mark_done(home);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_follows_the_monitor_on_a_fresh_install_only() {
        let d = |width, height, hz| Display { width, height, hz };
        assert_eq!(defaults_for(d(3840, 2160, 144)), (2, 3, true));
        assert_eq!(defaults_for(d(2560, 1440, 165)), (1, 1, true));
        assert_eq!(defaults_for(d(3440, 1440, 60)), (1, 1, false));
        assert_eq!(defaults_for(d(1920, 1080, 60)), (0, 1, false));
        // A fresh install takes them.
        let fresh = with_defaults(Choices::default(), d(3840, 2160, 60), Gpu::Other, true);
        assert_eq!((fresh.output, fresh.fsr, fresh.framegen), (2, 3, false));
        // The user's own choices (a settings file exists) are never touched, whatever the monitor.
        let own = Choices { output: 1, fsr: 2, framegen: true, borderless: false, ..Choices::default() };
        for gpu in [Gpu::Rdna4, Gpu::OlderAmd, Gpu::Nvidia, Gpu::Other] {
            assert_eq!(with_defaults(own.clone(), d(3840, 2160, 60), gpu, false), own);
            assert_eq!(with_defaults(own.clone(), d(1280, 720, 30), gpu, false), own);
        }
    }

    #[test]
    fn the_card_picks_the_upscaler_and_frame_generation_on_a_fresh_install() {
        let d = Display { width: 2560, height: 1440, hz: 165 };
        assert_eq!((gpu_of(0x1002, 0x7550), gpu_of(0x1002, 0x7551), gpu_of(0x1002, 0x7590)), (Gpu::Rdna4, Gpu::Rdna4, Gpu::Rdna4));
        assert_eq!((gpu_of(0x1002, 0x744C), gpu_of(0x10DE, 0x2705), gpu_of(0x8086, 0x56A0), gpu_of(0, 0)), (Gpu::OlderAmd, Gpu::Nvidia, Gpu::Other, Gpu::Other));
        // RDNA 4 and unknown cards: today's FSR 4 defaults.
        for gpu in [Gpu::Rdna4, Gpu::Other] {
            let c = with_defaults(Choices::default(), d, gpu, true);
            assert_eq!((c.fsr, c.fg_kind.as_str(), c.framegen), (1, "", true));
            let e = super::super::choices::lines(&c.engine(""));
            assert_eq!((e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_PC_UPSCALE"].as_str(), e["DARNER_MENU_FRAMEGEN"].as_str()), ("fsr4", "quality", "2"));
        }
        // Older AMD: no FSR 4 upscaler, FSR 3 frame generation (off: it needs the DLSS path). NVIDIA: DLSS's.
        let dlss = super::super::choices::DLSS_FROM;
        for (gpu, fsr, kind, fg, file) in [(Gpu::OlderAmd, 0, "fsr", false, "0"), (Gpu::Nvidia, dlss, "dlss", true, "2")] {
            let c = with_defaults(Choices::default(), d, gpu, true);
            assert_eq!((c.fsr, c.fg_kind.as_str(), c.framegen), (fsr, kind, fg));
            let e = super::super::choices::lines(&c.engine(""));
            assert_eq!((e["DARNER_MENU_FG_TYPE"].as_str(), e["DARNER_MENU_FRAMEGEN"].as_str()), (kind, file));
            assert!(!c.settings().contains_key("DARNER_DLSS_MODE"));
            // And what the file says reads back as the same picture.
            assert_eq!(Choices::read("", "", &c.engine("")), c);
        }
        // Frame generation stays off on a slow monitor.
        assert!(!with_defaults(Choices::default(), Display { hz: 60, ..d }, Gpu::Nvidia, true).framegen);
    }

    #[test]
    fn the_game_is_found_and_a_whole_install_lands_in_scratch_folders() {
        let scratch = tempfile::tempdir().unwrap();
        let (home, drive, desktop) = (scratch.path().join("data"), scratch.path().join("drive"), scratch.path().join("desk"));
        let game = drive.join("Games").join("The Game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();
        std::fs::write(game.join(TITLE), b"game").unwrap();
        std::fs::write(game.join(SPLASH), b"picture").unwrap();
        let me = scratch.path().join("downloaded.exe");
        std::fs::write(&me, b"program 2").unwrap();

        assert_eq!(find_under(&[drive.clone()]), [game.join(TITLE)]);
        assert!(find_under(&[scratch.path().join("nothing")]).is_empty());
        assert!(needed(&home, scratch.path()));

        // The program: copied; one already there is backed up; itself is left alone.
        assert_eq!(install_program(&me, &game).unwrap(), Some(game.join(PROGRAM)));
        std::fs::write(&me, b"program 3").unwrap();
        install_program(&me, &game).unwrap();
        assert_eq!(std::fs::read(game.join(PROGRAM)).unwrap(), b"program 3");
        assert_eq!(std::fs::read(game.join("SebastianVI.exe.bak-setup")).unwrap(), b"program 2");
        assert_eq!(install_program(&game.join(PROGRAM), &game).unwrap(), None);

        // The data folder; AMD's files only where missing.
        let written = install_data(&home).unwrap();
        assert_eq!(written, FIDELITYFX.len());
        assert!(home.join("mods").is_dir() && home.join("logs").is_dir());
        assert_eq!(has_fidelityfx(&home), !FIDELITYFX.is_empty());
        if let Some((name, _)) = FIDELITYFX.first() {
            std::fs::write(home.join("fidelityfx-2.4.0").join(name), b"the user's own").unwrap();
        }
        assert_eq!(install_data(&home).unwrap(), 0);

        // The background comes from the game's folder, and one already there stays.
        assert!(background(&home).is_none());
        assert!(install_art(&home, &game).unwrap());
        assert_eq!(std::fs::read(background(&home).unwrap()).unwrap(), b"picture");
        std::fs::write(game.join(SPLASH), b"another").unwrap();
        install_art(&home, &game).unwrap();
        assert_eq!(std::fs::read(background(&home).unwrap()).unwrap(), b"picture");
        assert!(!install_art(&scratch.path().join("other"), &drive).unwrap());

        // The shortcut, on a desktop of the test's.
        let link = shortcut(&game.join(PROGRAM), Some(&desktop)).unwrap();
        assert_eq!(link, desktop.join("SebastianVI.lnk"));

        mark_done(&home).unwrap();
        assert!(!needed(&home, scratch.path()));
        // A working install (settings kept, the game beside the program) needs no wizard either.
        let old = scratch.path().join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(crate::play::SETTINGS_FILE), "DARNER_MENU_RES=1440\n").unwrap();
        assert!(needed(&old, scratch.path()) && !needed(&old, &game));
    }
}

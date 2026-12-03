# SebastianVI

An Xbox Series emulator build for AMD Radeon GPUs on Windows. It runs an Xbox Series title
natively on Windows from files you supply yourself, with a redesigned launcher, a Mod Loader,
an in-game settings menu, and AMD FSR 4 upscaling with frame generation.

> **This repository contains no game files, code or assets.** You must own the game and
> supply your own copy of its files. No game files are included, and none are downloaded.
> The project is not affiliated with or endorsed by the game's developer or publisher.

- [Features](#features)
- [Requirements](#requirements)
- [Quick start](#quick-start)
- [The launcher and setup](#the-launcher-and-setup)
- [Mods](#mods)
- [In-game menus (ESC, F1, F2, F3)](#in-game-menus-esc-f1-f2-f3)
- [AMD FSR upscaling and frame generation](#amd-fsr-upscaling-and-frame-generation)
- [Ray tracing](#ray-tracing)
- [Logs and troubleshooting](#logs-and-troubleshooting)
- [Documentation](#documentation)
- [Credits](#credits) · [License](#license)

---

## Features

- **One-program setup.** The first run is a setup wizard. It finds the title's executable,
  copies SebastianVI beside it, writes AMD's FidelityFX files into its data folder, picks
  output and upscaler defaults for your monitor on a fresh install, and can make a desktop
  shortcut. Its Translate step compiles the title's shaders and makes its graphics pipelines;
  that step can be stopped and resumed.
- **Redesigned launcher.** A settings-style window with graphics, performance, tools and
  mods pages. PLAY checks whether shaders and pipelines still need preparing and does that
  first if they do.
- **Mod Loader.** Mods are patch files applied to the title's own files as they are read.
  The title's files are only read, never changed. Built-in mods include the PC Keys & Mouse
  mod (key system by Belobug) and an FPS stats overlay; the rest are listed in
  `apps/darner/src/launcher/mods.rs`.
- **In-game settings menu (ESC).** Opens over the game with the mouse or keyboard. It has
  live settings: changes take effect while you play, and the title's own graphics options are
  changed through the title's own requests.
- **Restyled F1, F2 and F3 panels.** F1 is the settings menu, F2 explains what limits the
  frame rate, and F3 shows the statistics panel. All three share one font and colour theme.
- **AMD FSR 4 upscaling and frame generation** (see [AMD FSR upscaling and frame generation](#amd-fsr-upscaling-and-frame-generation)).
- **Ray tracing option.** Off, software, or hardware (see [Ray tracing](#ray-tracing)).
- **Stability fixes.** A held-frame timeout keeps the window responsive during long pipeline
  builds (`DARNER_HELD_FRAME_MS` in the settings file; lower it if the window stops responding).
- **Pipeline preload.** Shaders and pipelines the title has used are prepared ahead of play,
  so the first session after a new build stutters less.

## Requirements

- Windows 10 or 11, x64, a CPU with AVX2
- An AMD Radeon GPU with Direct3D 12, shader model 6.6 and mesh shaders. Developed on an
  AMD Radeon RX 9070 XT (RDNA 4); other cards are not tested.
- 32 GB of RAM at the very least; 64 GB recommended
- Your own copy of the title's files (the folder that holds its executable)
- To build from source: [Rust](https://rustup.rs/) (the toolchain is pinned in `rust-toolchain.toml`) and the MSVC build tools ("Desktop development with C++")

## Quick start

1. **Get the program.** Use a release build, or build it yourself:

   ```powershell
   cargo build --locked --release -p darner
   ```

   The program is `target\release\SebastianVI.exe`.

2. **Run it.** Without arguments it opens the launcher. On its first run it opens the setup
   wizard, which finds the title's executable in the usual drives and folders. If the wizard
   does not find it, browse to the folder that holds the title's executable.

3. **Translate and warm up.** The setup's "Translate shaders and build pipelines" step (also
   on the launcher's Tools page) compiles the title's shaders and makes its pipelines. This
   takes minutes and can be stopped. Repeat it after a new build or a new GPU driver.

4. **Press PLAY.** If preparing is still needed, PLAY does it first; cancel to start the
   game at once.

Run the program from a normal account window, not as administrator, so the driver keeps its
shader cache in the usual place. Close other programs that use the graphics card heavily
(browsers with many tabs, screen recorders) before playing.

## The launcher and setup

The launcher is a single window. Its tabs hold the graphics choices (output, upscaler, frame
generation, frame cap, ray tracing), the mods, the tools (preload, logs), and an About page with
credits and the license notice. Choices are saved to `sebastianvi-settings.txt` in the data
folder, which the in-game menus also read. The data folder is `%LOCALAPPDATA%\revictory` unless
you set another location in the settings.

## Mods

Mods are folders with a `mod.json` that describe patches to the title's files: a patch
writes given bytes at an offset in a file, and only if the bytes there match what the mod was
made for. A mod that does not match the installed title is reported and not used. The launcher
composes the enabled mods into one patch set before PLAY; the game files stay as they are.

Built-in: PC Keys & Mouse (SebastianVI mod, key system by Belobug) and the FPS stats overlay.
Other mods are added to the mods folder.

## In-game menus (ESC, F1, F2, F3)

- **ESC** opens the SebastianVI menu over the game. It works with the mouse and the keyboard,
  and its settings are live: each change applies while you play.
- **F1** opens the settings panel for the program's own options. Its changes are saved at once.
- **F2** shows an advisor on what limits the frame rate on this PC, given the current settings.
- **F3** shows the statistics panel.

## AMD FSR upscaling and frame generation

The upscaler is AMD's FSR 4. It renders the game's scene at a lower resolution and scales it up
to the output size. Frame generation (FSR 4, 2x) makes one extra frame between each two the game
renders; on a fresh install it is switched on only for monitors of 100 Hz and up.

The AMD FidelityFX DLLs are included in this repository under their MIT licence (see
[Credits](#credits)). The first-run setup writes them into the data folder.

## Ray tracing

Ray tracing has three settings in the launcher and the ESC menu: **off**, **software**, and
**hardware**. Hardware ray tracing costs frame rate. The first session after ray tracing is switched on
builds pipelines the earlier sessions did not need, so it can stutter at first.

## Logs and troubleshooting

- Logs: `%LOCALAPPDATA%\revictory\logs\` (the newest `sebastianvi-play-<date>-<time>-<number>.log`).
- Settings: `%LOCALAPPDATA%\revictory\sebastianvi-settings.txt`.
- Before reporting a problem, include the newest play log and say which settings you used.

## Documentation

Engineering notes are in [`docs/`](docs/). Start with `docs/architecture.md`, `docs/asset-policy.md`
(what is and is not stored in the repository) and `docs/troubleshooting.md`.

## Credits

- **Darner** by **TrustNo1** and its contributors: the engine this program is built on.
- **VIctory** by **Marvisak** and its contributors, and **ReVIctory** by **ReTerryDavis**: the
  launcher, the Mod Loader and the mod format, the overlay and the PC controls.
- **VIctory-Belobug-AMD** by **Belobug**: the key system (PC keys and drive mode) and the file
  overlay the mods are loaded through.
- **Cursor:** `apps/darner/assets/cursor.cur` from VIctory by Belobug.
- **Font:** Liberation Sans Narrow (SIL Open Font License 1.1), `crates/darner-gpu/src/overlay/ui/`;
  the licence text is in `OFL.txt` beside it.
- **AMD FidelityFX SDK 2.4.0**: Copyright (C) Advanced Micro Devices, Inc., MIT licence. AMD's
  signed files, unchanged, in `apps/darner/redist/fidelityfx-2.4.0`.
- **NVIDIA Image Scaling** shaders (`crates/darner-gpu/src/sharpen`): NVIDIA, MIT licence.
- **SebastianVI** author: the additions above, namely the setup wizard, the redesigned launcher,
  the ESC menu, the restyled F1-F3 panels, and the stability and preload changes.

See `CREDITS.md` for the full list of contributors.

## License

SebastianVI is free software under the **GNU General Public License, version 3** (see `LICENSE`).
Keep all existing license and notice files when you copy or change it, including the AMD
(`apps/darner/redist/fidelityfx-2.4.0/LICENSE.txt`) and NVIDIA (`crates/darner-gpu/src/sharpen/LICENSE`)
notices.

## Notes

The texture format tables (`crates/darner-formats/src/bcpack-tables.bin`) and the executable name the
setup looks for (`game_scarlett_master.exe`) come from upstream Darner, as its README documents.

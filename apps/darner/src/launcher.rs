//! The launcher: what `SebastianVI.exe` shows when it is started without
//! arguments (from Explorer, next to the game). ReVIctory's launcher on
//! Darner's engine: it chooses what a run gets ([`choices`]), composes the
//! enabled mods ([`mods`]), can preload shaders, and starts the game; each of
//! these is this same executable with `play` or `preload`.

mod choices;
mod mods;
mod setup;
mod window;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write as _};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result};
use choices::Choices;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
#[cfg(test)]
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess, INFINITE,
    PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};

const TITLE: &str = "game_scarlett_master.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CANCELLED_CODE: u32 = 0xC000_013A;
static BUSY: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);
static ACTIVE_JOB: Mutex<Option<usize>> = Mutex::new(None);
/// The program the jobs are run with, when it is not this one: the copy the setup has put
/// beside the game. (The pipelines a preload makes are kept by the path of the program that
/// made them, `warm::fingerprint`: made by a copy elsewhere, they are not the game's.)
static PROGRAM: Mutex<Option<PathBuf>> = Mutex::new(None);

fn program() -> Result<PathBuf> {
    match PROGRAM.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some(copy) => Ok(copy),
        None => Ok(std::env::current_exe()?),
    }
}

/// What of the choices decides which pipelines a run needs (ray tracing brings shaders of
/// its own, the console and the upscaler other variants): written beside the cache when a
/// preload has finished, so that a change since then is seen ([`cache_health`]).
fn warm_stamp(c: &Choices) -> String {
    format!("rt={} hw={} series_s={} fsr={} output={} framegen={}\n", u8::from(c.ray_tracing), u8::from(c.hardware_rt), u8::from(c.series_s), c.fsr, c.output, u8::from(c.framegen))
}

const STAMP_FILE: &str = "launcher-preload.txt";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CacheCounts {
    shaders_fresh: bool,
    shaders_any: bool,
    shaders_count: usize,
    used_total: usize,
    used_missing: usize,
    known_total: usize,
    known_missing: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheHealth {
    Checking,
    Cold,
    NeedsWork(CacheCounts),
    Warm(CacheCounts),
}

impl CacheHealth {
    fn from_counts(c: CacheCounts) -> Self {
        if !c.shaders_any && c.used_total == 0 && c.known_total == 0 {
            Self::Cold
        } else if !c.shaders_fresh || c.used_missing > 0 {
            Self::NeedsWork(c)
        } else {
            Self::Warm(c)
        }
    }

    fn needs_shaders(self) -> bool {
        match self {
            Self::Cold => true,
            Self::NeedsWork(c) => !c.shaders_fresh,
            Self::Checking | Self::Warm(_) => false,
        }
    }

    fn needs_warm(self) -> bool {
        match self {
            Self::NeedsWork(c) => c.used_missing > 0,
            Self::Checking | Self::Cold | Self::Warm(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Progress {
    step: usize,
    steps: usize,
    title: String,
    done: usize,
    total: usize,
    detail: String,
}

fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        let left = s.len() - i;
        if i > 0 && left.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn fmt_elapsed(secs: u64) -> String {
    if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

#[cfg(test)]
fn parse_cache_status(line: &str) -> Option<CacheHealth> {
    let rest = line.strip_prefix("CACHE_STATUS ")?;
    let mut c = CacheCounts::default();
    for pair in rest.split_whitespace() {
        let Some((k, v)) = pair.split_once('=') else { continue };
        match k {
            "shaders_fresh" => c.shaders_fresh = v == "1",
            "shaders_any" => c.shaders_any = v == "1",
            "shaders_count" => c.shaders_count = v.parse().unwrap_or(0),
            "used_total" => c.used_total = v.parse().unwrap_or(0),
            "used_missing" => c.used_missing = v.parse().unwrap_or(0),
            "known_total" => c.known_total = v.parse().unwrap_or(0),
            "known_missing" => c.known_missing = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    Some(CacheHealth::from_counts(c))
}

fn parse_progress(line: &str, job: Job, step: usize, steps: usize) -> Option<Progress> {
    let parts: Vec<&str> = line.strip_prefix("PROGRESS ")?.split_whitespace().collect();
    match parts.as_slice() {
        ["shaders", files_done, files_total, shaders_done, elapsed] => {
            let files_done: usize = files_done.parse().ok()?;
            let files_total: usize = files_total.parse().ok()?;
            let shaders_done: usize = shaders_done.parse().ok()?;
            let elapsed: u64 = elapsed.parse().ok()?;
            let detail = if files_total == 0 {
                "Scanning game files...".to_owned()
            } else {
                format!(
                    "{} shaders cached  \u{00b7}  {} / {} files  \u{00b7}  {}",
                    fmt_num(shaders_done),
                    fmt_num(files_done),
                    fmt_num(files_total),
                    fmt_elapsed(elapsed)
                )
            };
            Some(Progress {
                step,
                steps,
                title: job.name().to_owned(),
                done: files_done,
                total: files_total,
                detail,
            })
        }
        ["warm", done, total, cached, compiled, elapsed] => {
            let done: usize = done.parse().ok()?;
            let total: usize = total.parse().ok()?;
            let cached: usize = cached.parse().ok()?;
            let compiled: usize = compiled.parse().ok()?;
            let elapsed: u64 = elapsed.parse().ok()?;
            let detail = if total == 0 {
                "All pipelines already up to date".to_owned()
            } else {
                format!(
                    "{} / {}  \u{00b7}  {} cached, {} compiled  \u{00b7}  {}",
                    fmt_num(done),
                    fmt_num(total),
                    fmt_num(cached),
                    fmt_num(compiled),
                    fmt_elapsed(elapsed)
                )
            };
            Some(Progress {
                step,
                steps,
                title: job.name().to_owned(),
                done,
                total,
                detail,
            })
        }
        _ => None,
    }
}

/// Terminates the active headless build/warm job tree (if any).
fn cancel() {
    CANCELLED.store(true, Ordering::Release);
    if let Ok(guard) = ACTIVE_JOB.lock()
        && let Some(raw) = *guard
    {
        // SAFETY: valid Job Object handle owned while the child runs.
        unsafe { TerminateJobObject(raw as HANDLE, CANCELLED_CODE) };
    }
}

/// Looks at the engine's cache for the window's status line.
fn probe_cache(window: HWND, c: Choices) {
    let seq = PROBE_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    let target = window as usize;
    std::thread::spawn(move || {
        let health = cache_health(&cache_dir(), &warm_stamp(&c));
        if PROBE_SEQ.load(Ordering::Acquire) == seq {
            window::cache_updated(target as HWND, health);
        }
    });
}

/// The engine's caches: never ReVIctory's own `cache`.
fn cache_dir() -> PathBuf {
    home().map(|h| h.join(darner_core::config::CACHE_NAME)).unwrap_or_default()
}

/// Cold without translated shaders. With them: warm when the last finished preload was made
/// for these settings (`stamp`), else it needs work, and PLAY preloads first: the pipelines
/// the runs have met are made with the settings as they are now, not while playing.
/// (The engine makes what is missing while the game runs; a preload makes it before. A
/// pipeline no run has met yet is not known to a preload either.)
fn cache_health(cache: &Path, stamp: &str) -> CacheHealth {
    let count = |dir: &str| walkdir::WalkDir::new(cache.join(dir)).into_iter().flatten().filter(|e| e.file_type().is_file()).count();
    let (shaders, pipelines) = (count("shaders"), count("pipelines"));
    CacheHealth::from_counts(CacheCounts {
        shaders_fresh: shaders > 0,
        shaders_any: shaders > 0,
        shaders_count: shaders,
        used_total: pipelines,
        used_missing: usize::from(shaders > 0 && std::fs::read_to_string(cache.join(STAMP_FILE)).ok().as_deref() != Some(stamp)),
        ..CacheCounts::default()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Shaders,
    Warm,
    WarmAll,
    Play,
}

impl Job {
    fn name(self) -> &'static str {
        match self {
            Job::Shaders | Job::Warm => "Preloading the shaders you have used",
            Job::WarmAll => "Preloading every known shader",
            Job::Play => "The game",
        }
    }

    fn arguments(self) -> &'static [&'static str] {
        match self {
            Job::Shaders | Job::Warm => &["preload", "--used"],
            Job::WarmAll => &["preload", "--all"],
            Job::Play => &["play"],
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The folder settings and logs are kept in.
fn home() -> Result<PathBuf> {
    // (A scratch folder for trying the setup: the launcher's own files only. The engine pins
    // its folders itself, so a preload or a game started from here still uses the real ones.)
    if let Some(scratch) = std::env::var_os("SEBASTIANVI_SCRATCH_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(scratch));
    }
    let local = std::env::var_os("LOCALAPPDATA").context("no LOCALAPPDATA")?;
    Ok(PathBuf::from(local).join("revictory"))
}

/// The folder this executable is in.
fn here() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

fn read(name: &str) -> String {
    home().ok().and_then(|h| std::fs::read_to_string(h.join(name)).ok()).unwrap_or_default()
}

/// Environment for a child job: ours without any `VICTORY_*` or `DARNER_*` variable. The
/// engine pins its folders itself and takes its switches from its settings file and `--set`.
fn job_env() -> BTreeMap<String, (String, String)> {
    let mut env = BTreeMap::new();
    for (k, v) in std::env::vars_os() {
        let name = k.to_string_lossy().into_owned();
        let upper = name.to_uppercase();
        if upper.starts_with("VICTORY_") || upper.starts_with("DARNER_") {
            continue;
        }
        env.insert(upper, (name, v.to_string_lossy().into_owned()));
    }
    env
}

/// Quotes one Windows command-line argument per `CommandLineToArgvW` rules.
#[cfg(test)]
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"')) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut slashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => slashes += 1,
            '"' => {
                for _ in 0..(slashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                slashes = 0;
            }
            _ => {
                for _ in 0..slashes {
                    out.push('\\');
                }
                slashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..(slashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds a sorted UTF-16 `KEY=VALUE\0...\0\0` block for `CreateProcessW`
/// with `CREATE_UNICODE_ENVIRONMENT`.
#[cfg(test)]
fn env_block(env: &BTreeMap<String, (String, String)>) -> Vec<u16> {
    let mut out = Vec::new();
    for (k, v) in env.values() {
        out.extend(k.encode_utf16());
        out.push(b'=' as u16);
        out.extend(v.encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

/// Spawns `exe` with `args` in a brand-new visible console window without
/// inheriting the parent's (possibly detached or ConPTY) standard handles,
/// which avoids `ERROR_NOT_SUPPORTED (os error 50)` from `CreateProcessW`.
#[cfg(test)]
fn run_in_new_console(
    exe: &Path,
    args: &[&str],
    env: &BTreeMap<String, (String, String)>,
    cwd: &Path,
) -> std::io::Result<u32> {
    let exe_str = exe.to_string_lossy();
    let app = wide(&exe_str);
    let mut cmdline_str = quote_arg(&exe_str);
    for arg in args {
        cmdline_str.push(' ');
        cmdline_str.push_str(&quote_arg(arg));
    }
    let mut cmdline = wide(&cmdline_str);
    let mut env_buf = env_block(env);
    let cwd_buf = (!cwd.as_os_str().is_empty()).then(|| wide(&cwd.to_string_lossy()));
    let cwd_ptr = cwd_buf.as_ref().map_or(null(), |v| v.as_ptr());

    let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: valid NUL-terminated UTF-16 buffers, `bInheritHandles = 0`, and
    // `dwFlags = 0` so Windows gives the child fresh console stdio handles.
    let ok = unsafe {
        CreateProcessW(
            app.as_ptr(),
            cmdline.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            env_buf.as_mut_ptr().cast(),
            cwd_ptr,
            &startup,
            &mut info,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: valid process and thread handles returned by `CreateProcessW`.
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = u32::MAX;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        Ok(code)
    }
}

/// The arguments of `Job::Play`: the game, the console the launcher starts on (the engine's
/// file, which the launcher has just written, says the rest), and `sets` as `--set`.
fn play_args(game: &Path, sets: &BTreeMap<String, String>) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec!["play".into(), game.into()];
    for (k, v) in sets {
        args.extend(["--set".into(), format!("{k}={v}").into()]);
    }
    args
}

/// Guard that binds a spawned child to a kill-on-close Job Object and exposes
/// it in [`ACTIVE_JOB`] so [`cancel`] kills the entire process tree.
struct JobGuard(HANDLE);

impl JobGuard {
    fn attach(process: HANDLE) -> Option<Self> {
        // SAFETY: standard Win32 Job Object creation and assignment.
        unsafe {
            let h = CreateJobObjectW(null(), null());
            if h.is_null() {
                return None;
            }
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            let _ = AssignProcessToJobObject(h, process);
            if let Ok(mut slot) = ACTIVE_JOB.lock() {
                *slot = Some(h as usize);
            }
            Some(Self(h))
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE_JOB.lock()
            && *slot == Some(self.0 as usize)
        {
            *slot = None;
        }
        // SAFETY: owned handle returned by `CreateJobObjectW`.
        unsafe { CloseHandle(self.0) };
    }
}

/// Runs a headless shader-translation or pipeline-warming child process with
/// piped output, streaming live `PROGRESS` lines into the launcher UI while
/// mirroring normal output into `launcher-output.txt`.
fn run_with_progress(
    job: Job,
    step: usize,
    steps: usize,
    exe: &Path,
    game_dir: &Path,
    env: &BTreeMap<String, (String, String)>,
    here: &Path,
    log_path: &Path,
    append_log: bool,
    window: HWND,
) -> Result<u32> {
    let mut cmd = Command::new(exe);
    let [verb, which] = job.arguments() else { anyhow::bail!("not a preload") };
    cmd.arg(verb).arg(game_dir).arg(which);
    cmd.env_clear();
    for (k, v) in env.values() {
        cmd.env(k, v);
    }
    if !here.as_os_str().is_empty() {
        cmd.current_dir(here);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().with_context(|| format!("{} could not be started", job.name()))?;
    let _job_guard = JobGuard::attach(child.as_raw_handle() as HANDLE);
    if CANCELLED.load(Ordering::Acquire) {
        cancel();
    }

    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append_log)
        .truncate(!append_log)
        .open(log_path)?;
    let log = std::sync::Arc::new(Mutex::new(log_file));
    if let Ok(mut f) = log.lock() {
        let _ = writeln!(f, "=== {} ===", job.name());
    }

    // Drain stderr on a helper thread so the pipe can never deadlock.
    let stderr_handle = child.stderr.take().map(|err| {
        let log = std::sync::Arc::clone(&log);
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Ok(mut f) = log.lock() {
                    let _ = writeln!(f, "{line}");
                }
            }
        })
    });

    window::progress(
        window,
        Some(Progress {
            step,
            steps,
            title: job.name().to_owned(),
            done: 0,
            total: 0,
            detail: "Working: this can take a long while. What it made is kept if you cancel.".to_owned(),
        }),
    );

    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(p) = parse_progress(&line, job, step, steps) {
                window::progress(window, Some(p));
            } else if let Ok(mut f) = log.lock() {
                let _ = writeln!(f, "{line}");
            }
        }
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }
    let code = child.wait()?.code().unwrap_or(-1) as u32;
    Ok(if CANCELLED.load(Ordering::Acquire) { CANCELLED_CODE } else { code })
}

/// Does `jobs` one after the other, up to the first that fails.
fn start(window: HWND, jobs: Vec<Job>, c: Choices) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    CANCELLED.store(false, Ordering::Release);
    let target = window as usize;
    let prep_steps = jobs.iter().filter(|j| **j != Job::Play).count();
    std::thread::spawn(move || {
        let (mut code, mut last) = (0u32, Job::Play);
        let mut prep_idx = 0usize;
        for job in jobs {
            if CANCELLED.load(Ordering::Acquire) {
                code = CANCELLED_CODE;
                break;
            }
            last = job;
            if job != Job::Play {
                prep_idx += 1;
            } else {
                window::progress(target as HWND, None);
            }
            window::status(target as HWND, &format!("{} ...", job.name()));
            match one(job, prep_idx, prep_steps, &c, target as HWND) {
                // A preload that finished was made for these settings.
                Ok(0) if job != Job::Play => {
                    let _ = std::fs::write(cache_dir().join(STAMP_FILE), warm_stamp(&c));
                }
                Ok(0) => {}
                Ok(failed) => {
                    code = failed;
                    break;
                }
                Err(e) => {
                    code = u32::MAX;
                    window::say(target as HWND, &format!("{e:#}"));
                    break;
                }
            }
        }
        window::progress(target as HWND, None);
        BUSY.store(false, Ordering::Release);
        window::done(target as HWND, code, last);
    });
}

fn one(job: Job, step: usize, steps: usize, c: &Choices, window: HWND) -> Result<u32> {
    let game = Path::new(&c.exe);
    let dir = game.parent().filter(|p| p.is_dir()).context("The game's executable was not found.")?;
    let home = home()?;
    std::fs::create_dir_all(home.join("logs"))?;
    let here = here();
    let mut env = job_env();
    let exe = program()?;
    let log_path = home.join("logs").join("launcher-output.txt");
    if job != Job::Play {
        // A preload reads the engine's settings file itself (kept before every job); the
        // launcher's own switches go with it, as a start gets them: some are part of what the
        // translations and pipelines are made for.
        for (k, v) in c.settings() {
            let k = k.strip_prefix("VICTORY_").map_or(k.clone(), |rest| format!("DARNER_{rest}"));
            env.insert(k.clone(), (k, v));
        }
        return run_with_progress(job, step, steps, &exe, dir, &env, &here, &log_path, step > 1, window);
    }
    // The picture chosen here is what the engine reads at its start.
    keep(c)?;
    let mut sets = c.settings();
    // The enabled mods: patches the title puts over its reads, and loose replacement files.
    let composed = mods::prepare(&c.mod_order, &c.mods_on, &c.mod_opts, dir, &|m| window::status(window, m))?;
    for (k, v) in [("DARNER_MOD_PATCHES", composed.patches), ("DARNER_OVERLAY_DIR", composed.overlay_dir), ("DARNER_IMAGE_PATCHES", composed.images)] {
        if let Some(v) = v {
            sets.entry(k.to_owned()).or_insert_with(|| v.to_string_lossy().into_owned());
        }
    }
    // The enabled mods' switches ("env"); the launcher's own settings stand.
    for (k, v) in composed.env {
        sets.entry(k).or_insert(v);
    }
    let mut cmd = Command::new(&exe);
    cmd.args(play_args(game, &sets));
    cmd.env_clear();
    for (k, v) in env.values() {
        cmd.env(k, v);
    }
    if !here.as_os_str().is_empty() {
        cmd.current_dir(&here);
    }
    let out = std::fs::File::create(&log_path)?;
    cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().with_context(|| format!("{} could not be started", job.name()))?;
    window::hide(window);
    Ok(child.wait()?.code().unwrap_or(-1) as u32)
}

/// Keeps what the window shows. (What the game's menu saved meanwhile is read
/// again when a run is over, before the window can be used.)
fn keep(c: &Choices) -> Result<()> {
    let home = home()?;
    std::fs::create_dir_all(&home)?;
    std::fs::write(home.join("launcher.txt"), c.own(&read("launcher.txt")))?;
    std::fs::write(home.join("overlay.txt"), c.menu(&read("overlay.txt")))?;
    std::fs::write(home.join(crate::play::SETTINGS_FILE), c.engine(&read(crate::play::SETTINGS_FILE)))?;
    Ok(())
}

/// What was kept; the game next to us where none was chosen or it is gone.
fn kept() -> Choices {
    let mut c = Choices::read(&read("launcher.txt"), &read("overlay.txt"), &read(crate::play::SETTINGS_FILE));
    let beside = here().join(TITLE);
    if beside.is_file() {
        c.exe = beside.to_string_lossy().into_owned();
    } else if !Path::new(&c.exe).is_file() {
        c.exe = String::new();
    }
    c
}

/// Shows the launcher until it is closed.
/// The mods' patches of the title program (`DARNER_IMAGE_PATCHES`), put over `image`
/// before it is mapped; an error says which does not fit.
pub(crate) fn apply_image_patches(image: &mut darner_loader::PreparedImage) -> Result<()> {
    mods::apply_image_patches(image)
}

pub(crate) fn run() -> Result<()> {
    window::run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_windows_arguments_and_builds_env_block() {
        assert_eq!(quote_arg("warm"), "warm");
        assert_eq!(quote_arg("--used"), "--used");
        assert_eq!(quote_arg(r"C:\My Games\victory.exe"), r#""C:\My Games\victory.exe""#);
        assert_eq!(quote_arg(r#"a "b" c\"#), r#""a \"b\" c\\""#);

        let mut env = BTreeMap::new();
        env.insert("B".into(), ("B".into(), "2".into()));
        env.insert("A".into(), ("a".into(), "1".into()));
        let block = env_block(&env);
        let decoded = String::from_utf16(&block).unwrap();
        assert_eq!(decoded, "a=1\0B=2\0\0");
    }

    #[test]
    fn spawns_child_in_new_console_without_os_error_50() {
        let mut env = BTreeMap::new();
        for (k, v) in std::env::vars_os() {
            let name = k.to_string_lossy().into_owned();
            env.insert(name.to_uppercase(), (name, v.to_string_lossy().into_owned()));
        }
        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        let code = run_in_new_console(Path::new(&comspec), &["/c", "exit", "0"], &env, Path::new(""))
            .expect("CreateProcessW with CREATE_NEW_CONSOLE should not fail with os error 50");
        assert_eq!(code, 0);
    }

    #[test]
    fn the_play_command_carries_the_mods_and_switches() {
        let sets: BTreeMap<String, String> =
            [("DARNER_MOD_PATCHES", r"C:\x y\patches.bin"), ("VICTORY_CONSOLE", "1")].iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let args: Vec<String> = play_args(Path::new(r"C:\g\game.exe"), &sets).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["play", r"C:\g\game.exe", "--set", r"DARNER_MOD_PATCHES=C:\x y\patches.bin", "--set", "VICTORY_CONSOLE=1"]);
        // No switch of Windows' environment reaches the engine.
        assert!(job_env().keys().all(|k| !k.starts_with("VICTORY_") && !k.starts_with("DARNER_")));
    }

    #[test]
    fn the_cache_status_is_read_from_our_own_cache_folder() {
        let dir = tempfile::tempdir().unwrap();
        let c = Choices::default();
        assert_eq!(cache_health(dir.path(), &warm_stamp(&c)), CacheHealth::Cold);
        std::fs::create_dir_all(dir.path().join("shaders").join("01")).unwrap();
        std::fs::write(dir.path().join("shaders").join("01").join("a"), b"x").unwrap();
        // Never preloaded: PLAY preloads first. Preloaded for these settings: warm.
        assert!(cache_health(dir.path(), &warm_stamp(&c)).needs_warm());
        std::fs::write(dir.path().join(STAMP_FILE), warm_stamp(&c)).unwrap();
        assert!(matches!(cache_health(dir.path(), &warm_stamp(&c)), CacheHealth::Warm(c) if c.shaders_count == 1 && c.used_total == 0));
        // Ray tracing switched on since (or the console, the upscaler): its pipelines are made before the game, not in it.
        for changed in [Choices { ray_tracing: true, ..c.clone() }, Choices { ray_tracing: true, hardware_rt: true, ..c.clone() }, Choices { series_s: true, ..c.clone() }, Choices { fsr: 0, ..c.clone() }] {
            assert!(matches!(cache_health(dir.path(), &warm_stamp(&changed)), CacheHealth::NeedsWork(_)));
        }
        assert!(cache_dir().ends_with("cache-sebastianvi"));
    }

    #[test]
    fn parses_cache_status_and_progress_lines() {
        assert_eq!(
            parse_cache_status("CACHE_STATUS shaders_fresh=0 shaders_any=0 shaders_count=0 used_total=0 used_missing=0 known_total=0 known_missing=0 fp=abc"),
            Some(CacheHealth::Cold)
        );
        let stale = parse_cache_status(
            "CACHE_STATUS shaders_fresh=0 shaders_any=1 shaders_count=0 used_total=2100 used_missing=1842 known_total=84000 known_missing=84000 fp=abc",
        )
        .unwrap();
        assert!(matches!(stale, CacheHealth::NeedsWork(_)));
        assert!(stale.needs_shaders() && stale.needs_warm());

        let warm = parse_cache_status(
            "CACHE_STATUS shaders_fresh=1 shaders_any=1 shaders_count=15000 used_total=2100 used_missing=0 known_total=84000 known_missing=81900 fp=abc",
        )
        .unwrap();
        assert!(matches!(warm, CacheHealth::Warm(_)));
        assert!(!warm.needs_shaders() && !warm.needs_warm());

        let p = parse_progress("PROGRESS shaders 18 42 14200 12", Job::Shaders, 1, 2).unwrap();
        assert_eq!((p.step, p.steps, p.done, p.total), (1, 2, 18, 42));
        assert!(p.detail.contains("14,200") && p.detail.contains("18 / 42") && p.detail.contains("12s"));

        let w = parse_progress("PROGRESS warm 1280 2000 420 860 75", Job::Warm, 2, 2).unwrap();
        assert_eq!((w.done, w.total), (1280, 2000));
        assert!(w.detail.contains("1,280 / 2,000") && w.detail.contains("420 cached") && w.detail.contains("1m 15s"));
    }
}

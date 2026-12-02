//! Crash capture (stage 2; spec `telemetry` "Crash report contents"; ADR-0138).
//!
//! A panic hook, chained before the existing one, writes `crashes/<secs>-<n>.json` in the telemetry folder while
//! crash reports are on. **It never reads the panic message or payload.** A report holds the version, the system
//! fields, a thread role, the panic's source location (rewritten by a strict allowlist to a path inside the build
//! tree, otherwise left out) and at most 64 stack frames: a frame inside PhotoSquirrel's own program is a signed
//! offset from one fixed function ([`anchor`]), any other frame is just `other`. With the symbol file of the same
//! build, `cargo xtask symbolicate` turns the offsets into function names and lines.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::schema::{
    CrashReport, Frame, Location, MAX_FRAMES, Module, Offset, SCHEMA, System, ThreadRole, Version,
};
use crate::store::TelemetryDir;

/// Unsent crash reports are deleted after this many days.
pub const KEEP_DAYS: i64 = 30;
/// At most this many crash reports are sent per day (a crash loop must not flood the collector).
pub const MAX_PER_DAY: u32 = 5;
/// At most this many are kept on disk.
const MAX_STORED: usize = 20;
/// A frame farther than this from the anchor is not in PhotoSquirrel's own program.
const IMAGE_SPAN: i64 = 1 << 28;

static ENABLED: AtomicBool = AtomicBool::new(false);
static COUNTER: AtomicU32 = AtomicU32::new(0);

/// The fixed reference of every offset. Its name is what `cargo xtask symbolicate` looks up in the symbol file.
#[inline(never)]
pub fn anchor() -> usize {
    std::hint::black_box(0)
}

/// The run-time address of [`anchor`].
pub fn anchor_address() -> usize {
    anchor as fn() -> usize as usize
}

/// The symbol that [`anchor`] has in a demangled symbol table.
pub const ANCHOR_SYMBOL: &str = "ps_telemetry::crash::anchor";

/// Turn capturing on or off (crash reports off: nothing is written).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// A thread role from a thread name. Unknown names are `other`.
pub fn thread_role(name: Option<&str>) -> ThreadRole {
    let Some(name) = name else {
        return ThreadRole::Other;
    };
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if name == "main" {
        ThreadRole::Main
    } else if has(&["scan", "source-online"]) {
        ThreadRole::Scan
    } else if has(&["decod", "thumb", "preview", "poster", "shot-quality"]) {
        ThreadRole::Decode
    } else if has(&["export", "cleanup"]) {
        ThreadRole::Export
    } else if has(&["update"]) {
        ThreadRole::Update
    } else if has(&["llm", "-ai", "ai-"]) {
        ThreadRole::Ai
    } else {
        ThreadRole::Other
    }
}

/// The panic location as the build tree sees it, or `None` for any other shape. Allowed: a workspace path
/// (`crates/...`), a registry crate (`name-1.2.3/src/...`, from `.../registry/src/<index>/...`) and the standard
/// library (`rustc/library/...`). A path that names a home folder, a drive or anything else is dropped.
pub fn rewrite_location(file: &str, line: u32, column: u32) -> Option<Location> {
    let file = file.replace('\\', "/");
    let path = if file.starts_with("crates/") || file.starts_with("xtask/") {
        file
    } else if let Some((_, rest)) = file.split_once("/registry/src/") {
        // Skip the index folder (`index.crates.io-<hash>`).
        rest.split_once('/')?.1.to_owned()
    } else {
        let rest = file.strip_prefix("/rustc/")?;
        format!("rustc/{}", rest.split_once('/')?.1)
    };
    Location::new(&format!("{path}:{line}:{column}"))
}

/// A frame's address as an offset from the anchor, or `other` when it is not in PhotoSquirrel's own program.
pub fn classify(ip: usize, anchor: usize) -> Frame {
    let delta = ip as i64 - anchor as i64;
    if delta.abs() < IMAGE_SPAN {
        let sign = if delta < 0 { "-" } else { "" };
        if let Some(offset) = Offset::new(&format!("{sign}0x{:x}", delta.unsigned_abs())) {
            return Frame {
                module: Module::Photosquirrel,
                offset: Some(offset),
            };
        }
    }
    Frame {
        module: Module::Other,
        offset: None,
    }
}

/// The current stack as report frames (at most 64).
pub fn capture_stack() -> Vec<Frame> {
    let anchor = anchor_address();
    let mut frames = Vec::new();
    backtrace::trace(|f| {
        frames.push(classify(f.ip() as usize, anchor));
        frames.len() < MAX_FRAMES
    });
    frames
}

/// Build the report of a panic. The message is never an input.
pub fn build_report(
    system: &System,
    app: &Version,
    thread: Option<&str>,
    location: Option<(&str, u32, u32)>,
    stack: Vec<Frame>,
) -> CrashReport {
    CrashReport {
        schema: SCHEMA,
        app: app.clone(),
        os: system.os.clone(),
        arch: system.arch,
        kind: system.kind,
        thread: thread_role(thread),
        location: location.and_then(|(f, l, c)| rewrite_location(f, l, c)),
        stack,
    }
}

/// Write a crash report into the folder (the oldest are dropped beyond 20).
pub fn store(dir: &TelemetryDir, report: &CrashReport, now: i64) -> io::Result<PathBuf> {
    let folder = dir.crash_dir();
    fs::create_dir_all(&folder)?;
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = folder.join(format!("{now}-{n}.json"));
    fs::write(&path, crate::schema::serialize(report))?;
    let mut all = files(dir);
    while all.len() > MAX_STORED {
        let _ = fs::remove_file(all.remove(0));
    }
    Ok(path)
}

/// The stored crash report files, oldest first.
pub fn files(dir: &TelemetryDir) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(dir.crash_dir())
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    all.sort_by_key(|p| stamp(p));
    all
}

fn stamp(path: &std::path::Path) -> (i64, u64) {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (secs, n) = stem.split_once('-').unwrap_or((&stem, "0"));
    (secs.parse().unwrap_or(0), n.parse().unwrap_or(0))
}

/// A stored crash report and the exact text that would be sent.
#[derive(Debug, Clone)]
pub struct Stored {
    pub path: PathBuf,
    pub text: String,
}

/// The stored reports that read back as valid, oldest first. Invalid files are deleted.
pub fn stored(dir: &TelemetryDir) -> Vec<Stored> {
    files(dir)
        .into_iter()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok();
            match text.filter(|t| crate::schema::parse_crash(t).is_ok()) {
                Some(text) => Some(Stored { path, text }),
                None => {
                    let _ = fs::remove_file(&path);
                    None
                }
            }
        })
        .collect()
}

/// Delete reports older than 30 days (by the time in their file name).
pub fn expire(dir: &TelemetryDir, now: i64) {
    for path in files(dir) {
        if now - stamp(&path).0 > KEEP_DAYS * 86_400 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Delete every stored crash report (crash reports turned off): only the `*.json` files the app wrote in the crash
/// folder, then the folder itself if that left it empty (`remove_dir` refuses a folder with anything else in it, so
/// nothing the app did not write is ever removed).
pub fn purge(dir: &TelemetryDir) {
    for path in files(dir) {
        let _ = fs::remove_file(path);
    }
    let _ = fs::remove_dir(dir.crash_dir());
}

/// Chain the panic hook: while [`enabled`], a panic writes a crash report; the previous hook still runs.
/// The message is never read.
pub fn install_hook(dir: TelemetryDir, system: System, app: Version) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if enabled() {
            let thread = std::thread::current();
            let location = info
                .location()
                .map(|l| (l.file().to_owned(), l.line(), l.column()));
            let report = build_report(
                &system,
                &app,
                thread.name(),
                location.as_ref().map(|(f, l, c)| (f.as_str(), *l, *c)),
                capture_stack(),
            );
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            if let Err(e) = store(&dir, &report, now) {
                log::warn!("crash report not stored: {e}");
            }
        }
        previous(info);
    }));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn locations_are_rewritten_by_an_allowlist() {
        let l = |f: &str| rewrite_location(f, 12, 3).map(|l| l.as_str().to_owned());
        assert_eq!(
            l("crates/ps-scan/src/walk.rs").as_deref(),
            Some("crates/ps-scan/src/walk.rs:12:3")
        );
        assert_eq!(
            l("/home/anna/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/serde-1.0.200/src/de.rs")
                .as_deref(),
            Some("serde-1.0.200/src/de.rs:12:3")
        );
        assert_eq!(
            l("/rustc/0123456789abcdef/library/core/src/option.rs").as_deref(),
            Some("rustc/library/core/src/option.rs:12:3")
        );
        assert_eq!(
            l("crates\\ps-scan\\src\\walk.rs").as_deref(),
            Some("crates/ps-scan/src/walk.rs:12:3")
        );
        assert_eq!(l("/home/anna/Photos/holiday.rs"), None);
        assert_eq!(l("C:\\Users\\anna\\x.rs"), None);
    }

    #[test]
    fn frames_near_the_anchor_are_offsets_and_the_rest_is_other() {
        let a = 0x5555_0000_usize;
        let f = classify(a + 0x1a2b, a);
        assert_eq!(f.module, Module::Photosquirrel);
        assert_eq!(f.offset.unwrap().as_str(), "0x1a2b");
        assert_eq!(classify(a - 0x40, a).offset.unwrap().as_str(), "-0x40");
        let far = classify(0x7fff_0000_0000, a);
        assert_eq!((far.module, far.offset), (Module::Other, None));
    }

    #[test]
    fn thread_names_map_to_roles() {
        assert_eq!(thread_role(Some("main")), ThreadRole::Main);
        assert_eq!(thread_role(Some("ps-scan-walk-2")), ThreadRole::Scan);
        assert_eq!(thread_role(Some("ps-updates")), ThreadRole::Update);
        assert_eq!(thread_role(Some("anna-laptop")), ThreadRole::Other);
        assert_eq!(thread_role(None), ThreadRole::Other);
    }

    #[test]
    fn a_stack_is_captured_and_bounded() {
        let stack = capture_stack();
        assert!(!stack.is_empty() && stack.len() <= MAX_FRAMES);
        assert!(
            stack.iter().any(|f| f.module == Module::Photosquirrel),
            "the test binary's own frames are near the anchor"
        );
    }
}

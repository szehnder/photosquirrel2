//! The telemetry folder: the queue, the sent log and the small state file (spec `telemetry`; design D5).
//!
//! Beside the update folder, never in the settings file or the catalog. Written atomically (a temporary file,
//! then a rename). **Nothing is created until something is stored**, and only while health reports are on: the
//! callers never reach this module while they are off or undecided. These are the app's own files, not the user's.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::schema::Event;

/// Moves the telemetry folder (developer builds and tests only; a release build ignores it).
pub const DIR_ENV: &str = "PHOTOSQUIRREL_TELEMETRY_DIR";
/// At most this many queued events; older ones are dropped unsent.
pub const MAX_QUEUED: usize = 200;
/// Events older than this many days are dropped unsent.
pub const MAX_AGE_DAYS: i64 = 30;
/// The last reports sent that are kept for "See exactly what is sent".
pub const SENT_KEPT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryDir {
    root: PathBuf,
}

impl TelemetryDir {
    /// The telemetry folder of this user; `None` without a home directory. `PHOTOSQUIRREL_TELEMETRY_DIR` moves it
    /// in developer builds only, so a release build never works in a folder an environment variable names.
    pub fn for_user(release_build: bool) -> Option<Self> {
        Self::resolve(release_build, std::env::var_os(DIR_ENV))
    }

    /// [`TelemetryDir::for_user`] with the variable's value given: a release build ignores it.
    pub fn resolve(release_build: bool, override_dir: Option<std::ffi::OsString>) -> Option<Self> {
        if !release_build && let Some(dir) = override_dir.filter(|d| !d.is_empty()) {
            return Some(Self::at(dir));
        }
        directories::ProjectDirs::from("io.github", "szehnder", "photosquirrel")
            .map(|d| Self::at(d.data_local_dir().join("telemetry")))
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn queue_file(&self) -> PathBuf {
        self.root.join("queue.jsonl")
    }

    pub fn sent_file(&self) -> PathBuf {
        self.root.join("sent.jsonl")
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn crash_dir(&self) -> PathBuf {
        self.root.join("crashes")
    }

    /// Whether anything is stored at all.
    pub fn exists(&self) -> bool {
        self.root.exists()
    }
}

/// What the sender remembers between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// When a send was last attempted (seconds since the epoch). The next one is 24 h later plus the jitter.
    pub last_attempt: Option<i64>,
    /// Seconds added to the next attempt, drawn at the last one (0-3600).
    pub jitter_s: u64,
    /// The UTC day of the last `active_day` event.
    pub last_active_day: Option<String>,
    /// The version that last started with reports on (for installations that cannot update themselves).
    pub last_seen_version: Option<String>,
    /// The install outcomes already seen or recorded (the last 8), so each is recorded once. `None` until the
    /// first start with reports on, which marks what already happened as seen and records nothing about it.
    pub install_keys: Option<Vec<String>>,
    /// A `410` stopped sending while this version ran; a newer version tries again.
    pub stopped_by: Option<String>,
    /// Crash reports sent today (limit five) and the day they were counted.
    pub crash_day: Option<String>,
    pub crashes_sent_today: u32,
}

/// One report that was sent, exactly as sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// The UTC day it was sent.
    pub day: String,
    /// The address it went to.
    pub address: String,
    /// The request body, byte for byte.
    pub body: String,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub fn load_state(dir: &TelemetryDir) -> State {
    fs::read(dir.state_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_state(dir: &TelemetryDir, state: &State) -> io::Result<()> {
    write_atomic(
        &dir.state_file(),
        serde_json::to_string_pretty(state)?.as_bytes(),
    )
}

/// The queued events, oldest first. Unreadable lines are skipped.
pub fn queue(dir: &TelemetryDir) -> Vec<Event> {
    fs::read_to_string(dir.queue_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn write_queue(dir: &TelemetryDir, events: &[Event]) -> io::Result<()> {
    if events.is_empty() {
        return match fs::remove_file(dir.queue_file()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut text = String::new();
    for e in events {
        text.push_str(&crate::schema::serialize(e));
        text.push('\n');
    }
    write_atomic(&dir.queue_file(), text.as_bytes())
}

/// Append `events`, then drop what is older than 30 days (`today` is the UTC day count since the epoch) and
/// everything beyond the newest 200.
pub fn append(dir: &TelemetryDir, events: Vec<Event>, today: i64) -> io::Result<()> {
    let mut all = queue(dir);
    all.extend(events);
    all.retain(|e| today - e.day().epoch_days() <= MAX_AGE_DAYS);
    if all.len() > MAX_QUEUED {
        all.drain(..all.len() - MAX_QUEUED);
    }
    write_queue(dir, &all)
}

/// Drop the oldest events beyond the caps without adding any (a start after a long offline spell).
pub fn prune(dir: &TelemetryDir, today: i64) -> io::Result<()> {
    if !dir.queue_file().exists() {
        return Ok(());
    }
    append(dir, Vec::new(), today)
}

/// Remove `sent` (the first events of the queue) after a successful send.
pub fn remove_sent(dir: &TelemetryDir, count: usize) -> io::Result<()> {
    let mut all = queue(dir);
    all.drain(..count.min(all.len()));
    write_queue(dir, &all)
}

/// Delete the queue (health reports turned off). The sent log stays so the user can still read it.
pub fn purge_queue(dir: &TelemetryDir) -> io::Result<()> {
    write_queue(dir, &[])
}

/// The last reports sent, newest first.
pub fn sent(dir: &TelemetryDir) -> Vec<Sent> {
    let mut all: Vec<Sent> = fs::read_to_string(dir.sent_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    all.reverse();
    all
}

/// Record a report as sent; only the last 10 are kept.
pub fn record_sent(dir: &TelemetryDir, entry: Sent) -> io::Result<()> {
    let mut all = sent(dir);
    all.reverse();
    all.push(entry);
    if all.len() > SENT_KEPT {
        all.drain(..all.len() - SENT_KEPT);
    }
    let mut text = String::new();
    for e in &all {
        text.push_str(&serde_json::to_string(e)?);
        text.push('\n');
    }
    write_atomic(&dir.sent_file(), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Day, UpdateModeId, Version};

    #[test]
    fn the_folder_variable_moves_developer_builds_only() {
        let moved = Some(std::ffi::OsString::from("/somewhere/else"));
        assert_eq!(
            TelemetryDir::resolve(false, moved.clone()).map(|d| d.root().to_path_buf()),
            Some(PathBuf::from("/somewhere/else"))
        );
        // A release build never works in a folder an environment variable names.
        assert_ne!(
            TelemetryDir::resolve(true, moved).map(|d| d.root().to_path_buf()),
            Some(PathBuf::from("/somewhere/else"))
        );
    }

    fn event(day: &str) -> Event {
        Event::ActiveDay {
            day: Day::new(day).unwrap(),
            app: Version::new("0.6.0").unwrap(),
            update_mode: UpdateModeId::Automatic,
        }
    }

    #[test]
    fn nothing_is_created_until_something_is_stored() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = TelemetryDir::at(tmp.path().join("telemetry"));
        assert!(queue(&dir).is_empty());
        assert!(sent(&dir).is_empty());
        purge_queue(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn the_queue_keeps_200_events_and_30_days() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = TelemetryDir::at(tmp.path());
        let today = Day::new("2027-03-02").unwrap().epoch_days();
        let many: Vec<Event> = (0..250).map(|_| event("2027-03-02")).collect();
        append(&dir, many, today).unwrap();
        assert_eq!(queue(&dir).len(), MAX_QUEUED);
        append(&dir, vec![event("2027-01-01")], today).unwrap();
        assert!(queue(&dir).iter().all(|e| e.day().as_str() == "2027-03-02"));
        purge_queue(&dir).unwrap();
        assert!(!dir.queue_file().exists());
    }

    #[test]
    fn only_the_last_ten_sent_reports_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = TelemetryDir::at(tmp.path());
        for i in 0..13 {
            record_sent(
                &dir,
                Sent {
                    day: "2027-03-02".into(),
                    address: "a".into(),
                    body: format!("{i}"),
                },
            )
            .unwrap();
        }
        let all = sent(&dir);
        assert_eq!(all.len(), SENT_KEPT);
        assert_eq!(all[0].body, "12");
    }
}

//! The closed schema of health reports and crash reports (spec `telemetry`; ADR-0130; `docs/telemetry.md`).
//!
//! Every value a report can hold is an enum or a validated newtype here, and [`serialize`] is the only way a
//! report becomes text, so a build cannot emit a field or value outside the documented set. [`parse_report`] and
//! [`parse_crash`] are the strict inverse (unknown fields and values are errors): the contract tests feed them the
//! collector's shared fixtures.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// The schema number of every report.
pub const SCHEMA: u8 = 1;
/// At most this many events in a report.
pub const MAX_EVENTS: usize = 50;
/// At most this many bytes in a report body.
pub const MAX_BYTES: usize = 16 * 1024;
/// At most this many frames in a crash report.
pub const MAX_FRAMES: usize = 64;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SchemaError {
    #[error("not valid report JSON: {0}")]
    Json(String),
    #[error("{0}")]
    Rule(&'static str),
}

/// Declare a closed set of values: an enum that serializes to fixed ids, with `ALL` and `id`.
macro_rules! closed {
    ($(#[$m:meta])* $name:ident { $($var:ident = $id:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $id)] $var),+
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn id(self) -> &'static str {
                match self { $($name::$var => $id),+ }
            }
        }
    };
}

closed!(
    /// The operating system family.
    Family { Linux = "linux", Macos = "macos", Windows = "windows" }
);
closed!(
    /// The CPU architecture.
    Arch { X86_64 = "x86_64", Aarch64 = "aarch64" }
);
closed!(
    /// How PhotoSquirrel was installed (never `developer`: those never report).
    Kind {
        Appimage = "appimage",
        MacApp = "mac_app",
        WindowsSetup = "windows_setup",
        Deb = "deb",
        Archive = "archive",
    }
);
closed!(
    /// Common Linux distributions by their `os-release` ID; everything else is `other`.
    Distribution {
        Ubuntu = "ubuntu",
        Debian = "debian",
        Fedora = "fedora",
        Arch = "arch",
        Manjaro = "manjaro",
        Linuxmint = "linuxmint",
        Pop = "pop",
        OpensuseLeap = "opensuse-leap",
        OpensuseTumbleweed = "opensuse-tumbleweed",
        Elementary = "elementary",
        Rhel = "rhel",
        Rocky = "rocky",
        Almalinux = "almalinux",
        Centos = "centos",
        Nixos = "nixos",
        Endeavouros = "endeavouros",
        Zorin = "zorin",
        Other = "other",
    }
);
closed!(
    /// The update choice, only inside `active_day`.
    UpdateModeId {
        Undecided = "undecided",
        Automatic = "automatic",
        Notify = "notify",
        Off = "off",
    }
);
closed!(CheckResult { UpToDate = "up_to_date", Available = "available", Failed = "failed" });
closed!(DownloadResult { Ok = "ok", Failed = "failed" });
closed!(InstallResult { Ok = "ok", Failed = "failed", RolledBack = "rolled_back" });
closed!(
    /// Why a step failed, as a class: never text.
    Reason {
        Network = "network",
        HttpStatus = "http_status",
        UntrustedRedirect = "untrusted_redirect",
        Signature = "signature",
        HashMismatch = "hash_mismatch",
        NoSpace = "no_space",
        OsRefused = "os_refused",
        VersionCheck = "version_check",
        StartFailed = "start_failed",
        User = "user",
        Io = "io",
        Other = "other",
    }
);
closed!(
    /// The role of the thread that panicked.
    ThreadRole {
        Main = "main",
        Scan = "scan",
        Decode = "decode",
        Export = "export",
        Update = "update",
        Ai = "ai",
        Other = "other",
    }
);
closed!(
    /// The module of a stack frame: PhotoSquirrel's own program, or anything else.
    Module { Photosquirrel = "photosquirrel", Other = "other" }
);

impl Distribution {
    /// The distribution of an `os-release` ID, or `other`.
    pub fn from_os_release_id(id: &str) -> Self {
        Self::ALL
            .iter()
            .copied()
            .find(|d| d.id() == id && *d != Distribution::Other)
            .unwrap_or(Distribution::Other)
    }
}

/// A string newtype checked by `valid` on the way in; it cannot hold anything else.
macro_rules! checked {
    ($(#[$m:meta])* $name:ident, $what:literal, $valid:expr) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(String);
        impl $name {
            pub fn new(text: &str) -> Option<Self> {
                let valid: fn(&str) -> bool = $valid;
                valid(text).then(|| Self(text.to_owned()))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.0)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let text = String::deserialize(d)?;
                Self::new(&text).ok_or_else(|| de::Error::custom(concat!("not a valid ", $what)))
            }
        }
    };
}

fn digits(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn valid_day(s: &str) -> bool {
    let mut p = s.split('-');
    let (Some(y), Some(m), Some(d), None) = (p.next(), p.next(), p.next(), p.next()) else {
        return false;
    };
    digits(y, 4, 4)
        && digits(m, 2, 2)
        && digits(d, 2, 2)
        && match (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) {
            (Ok(y), Ok(m @ 1..=12), Ok(d)) => {
                let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
                let last = match m {
                    2 if leap => 29,
                    2 => 28,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                };
                (1..=last).contains(&d)
            }
            _ => false,
        }
}

fn valid_version(s: &str) -> bool {
    let (core, rc) = match s.split_once("-rc.") {
        Some((core, rc)) => (core, Some(rc)),
        None => (s, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| digits(p, 1, 4))
        && rc.is_none_or(|rc| digits(rc, 1, 3))
}

fn valid_os_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    (1..=2).contains(&parts.len()) && parts.iter().all(|p| digits(p, 1, 3))
}

fn valid_offset(s: &str) -> bool {
    let h = s.strip_prefix('-').unwrap_or(s);
    h.strip_prefix("0x").is_some_and(|hex| {
        (1..=8).contains(&hex.len())
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// A source location the collector accepts: a relative `.rs` path, `:line:column`.
pub fn valid_location(s: &str) -> bool {
    let Some((path_line, col)) = s.rsplit_once(':') else {
        return false;
    };
    let Some((path, line)) = path_line.rsplit_once(':') else {
        return false;
    };
    digits(line, 1, 6)
        && digits(col, 1, 4)
        && (1..=160).contains(&path.len())
        && path.ends_with(".rs")
        && !path.starts_with('/')
        && !path.contains("..")
        && !path.contains("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+/-".contains(&b))
        && location_shape(path)
}

/// The shapes `crash::rewrite_location` produces and the collector accepts: a workspace path (`crates/`, `xtask/`),
/// a registry crate (`name-1.2.3/...`) or the standard library (`rustc/library/...`).
fn location_shape(path: &str) -> bool {
    if path.starts_with("crates/")
        || path.starts_with("xtask/")
        || path.starts_with("rustc/library/")
    {
        return true;
    }
    let Some((krate, rest)) = path.split_once('/') else {
        return false;
    };
    // `name-MAJOR.MINOR.PATCH` with an optional pre-release or build suffix: the version follows the last '-'
    // that is followed by three dot-separated numbers.
    !rest.is_empty()
        && krate.len() <= 120
        && krate.match_indices('-').any(|(i, _)| {
            let version = &krate[i + 1..];
            let numbers = version
                .split(['-', '+'])
                .next()
                .unwrap_or_default()
                .split('.')
                .collect::<Vec<_>>();
            i > 0 && numbers.len() == 3 && numbers.iter().all(|n| digits(n, 1, 4))
        })
}

checked!(
    /// A UTC date, `YYYY-MM-DD`. Never a time.
    Day, "day", valid_day
);
checked!(
    /// A PhotoSquirrel version: `MAJOR.MINOR.PATCH`, optionally `-rc.N`.
    Version, "version", valid_version
);
checked!(
    /// An operating system version: `major` or `major.minor` digits only.
    OsVersion, "operating system version", valid_os_version
);
checked!(
    /// A signed hexadecimal offset from the anchor function, `0x1a2b` or `-0x40`.
    Offset, "offset", valid_offset
);
checked!(
    /// A panic location inside the build tree.
    Location, "location", valid_location
);

impl Day {
    /// The UTC day of `secs` since the epoch.
    pub fn from_epoch(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        // Howard Hinnant's civil-from-days.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        Self(format!("{y:04}-{m:02}-{d:02}"))
    }

    /// Whole days since the epoch of this day (for ageing the queue).
    pub fn epoch_days(&self) -> i64 {
        let n = |r: std::ops::Range<usize>| self.0[r].parse::<i64>().unwrap_or(0);
        let (y, m, d) = (n(0..4), n(5..7), n(8..10));
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
}

/// The operating system fields of a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Os {
    pub family: Family,
    /// Linux only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution: Option<Distribution>,
    /// Absent when unknown or rolling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<OsVersion>,
}

/// One recorded event. The list is closed: a new event needs a new ADR (ADR-0130).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    ActiveDay {
        day: Day,
        app: Version,
        update_mode: UpdateModeId,
    },
    UpdateCheck {
        day: Day,
        app: Version,
        result: CheckResult,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
    },
    UpdateDownload {
        day: Day,
        app: Version,
        target: Version,
        result: DownloadResult,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
    },
    UpdateInstall {
        day: Day,
        app: Version,
        previous: Version,
        target: Version,
        result: InstallResult,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
    },
}

impl Event {
    pub fn day(&self) -> &Day {
        match self {
            Event::ActiveDay { day, .. }
            | Event::UpdateCheck { day, .. }
            | Event::UpdateDownload { day, .. }
            | Event::UpdateInstall { day, .. } => day,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Event::ActiveDay { .. } => "active_day",
            Event::UpdateCheck { .. } => "update_check",
            Event::UpdateDownload { .. } => "update_download",
            Event::UpdateInstall { .. } => "update_install",
        }
    }

    /// The rule the types cannot hold: a reason class goes with a failure and with nothing else.
    pub fn validate(&self) -> Result<(), SchemaError> {
        let (failed, reason) = match self {
            Event::ActiveDay { .. } => return Ok(()),
            Event::UpdateCheck { result, reason, .. } => (*result == CheckResult::Failed, reason),
            Event::UpdateDownload { result, reason, .. } => {
                (*result == DownloadResult::Failed, reason)
            }
            Event::UpdateInstall { result, reason, .. } => (*result != InstallResult::Ok, reason),
        };
        if failed == reason.is_some() {
            Ok(())
        } else {
            Err(SchemaError::Rule(
                "a reason class goes with failed and rolled_back results only",
            ))
        }
    }
}

/// A health report: the one document of one send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: u8,
    pub os: Os,
    pub arch: Arch,
    pub kind: Kind,
    pub events: Vec<Event>,
}

/// The system fields every report carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct System {
    pub os: Os,
    pub arch: Arch,
    pub kind: Kind,
}

impl Report {
    pub fn new(system: &System, events: Vec<Event>) -> Self {
        Self {
            schema: SCHEMA,
            os: system.os.clone(),
            arch: system.arch,
            kind: system.kind,
            events,
        }
    }

    pub fn validate(&self) -> Result<(), SchemaError> {
        check_system(self.schema, &self.os)?;
        if self.events.is_empty() || self.events.len() > MAX_EVENTS {
            return Err(SchemaError::Rule("a report holds 1 to 50 events"));
        }
        self.events.iter().try_for_each(Event::validate)
    }

    /// The collector's day rule: every event day lies between 31 days before `today` and tomorrow
    /// (`today` is a UTC day count since the epoch).
    pub fn validate_window(&self, today: i64) -> Result<(), SchemaError> {
        if self
            .events
            .iter()
            .all(|e| (today - 31..=today + 1).contains(&e.day().epoch_days()))
        {
            Ok(())
        } else {
            Err(SchemaError::Rule(
                "an event day is outside the accepted window",
            ))
        }
    }
}

fn check_system(schema: u8, os: &Os) -> Result<(), SchemaError> {
    if schema != SCHEMA {
        return Err(SchemaError::Rule("unknown schema number"));
    }
    if os.family != Family::Linux && os.distribution.is_some() {
        return Err(SchemaError::Rule("a distribution is Linux only"));
    }
    Ok(())
}

/// One frame of a crash report's stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub module: Module,
    /// Only for `photosquirrel` frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Offset>,
}

/// A crash report (stage 2): never the panic message, memory or an identifier (ADR-0138).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrashReport {
    pub schema: u8,
    pub app: Version,
    pub os: Os,
    pub arch: Arch,
    pub kind: Kind,
    pub thread: ThreadRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    pub stack: Vec<Frame>,
}

impl CrashReport {
    pub fn validate(&self) -> Result<(), SchemaError> {
        check_system(self.schema, &self.os)?;
        if self.stack.len() > MAX_FRAMES {
            return Err(SchemaError::Rule("a stack holds at most 64 frames"));
        }
        let ok = self.stack.iter().all(|f| match f.module {
            Module::Photosquirrel => f.offset.is_some(),
            Module::Other => f.offset.is_none(),
        });
        if ok {
            Ok(())
        } else {
            Err(SchemaError::Rule(
                "photosquirrel frames carry an offset, other frames none",
            ))
        }
    }
}

/// The exact text of a report: compact JSON in the documented field order. The text shown in Settings and the
/// body that is sent are this same string.
pub fn serialize<T: Serialize>(report: &T) -> String {
    serde_json::to_string(report).unwrap_or_default()
}

fn parse<T: for<'de> Deserialize<'de>>(text: &str) -> Result<T, SchemaError> {
    if text.len() > MAX_BYTES {
        return Err(SchemaError::Rule("a report is at most 16 KiB"));
    }
    serde_json::from_str(text).map_err(|e| SchemaError::Json(e.to_string()))
}

/// Strictly read a health report: an unknown field or value is an error (the collector's rules).
pub fn parse_report(text: &str) -> Result<Report, SchemaError> {
    let report: Report = parse(text)?;
    report.validate()?;
    Ok(report)
}

/// Strictly read a crash report.
pub fn parse_crash(text: &str) -> Result<CrashReport, SchemaError> {
    let report: CrashReport = parse(text)?;
    report.validate()?;
    Ok(report)
}

fn ids<T: Copy>(all: &[T], id: fn(T) -> &'static str) -> String {
    all.iter().map(|v| id(*v)).collect::<Vec<_>>().join(" ")
}

/// The schema as the block `docs/telemetry.md` carries, generated from the types above. A test compares the two.
pub fn describe() -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line(format!("schema {SCHEMA}"));
    line("health report: schema os arch kind events".into());
    line("os: family distribution? version?".into());
    line("event active_day: name day app update_mode".into());
    line("event update_check: name day app result reason?".into());
    line("event update_download: name day app target result reason?".into());
    line("event update_install: name day app previous target result reason?".into());
    line("crash report: schema app os arch kind thread location? stack".into());
    line("frame: module offset?".into());
    line(format!("values family: {}", ids(Family::ALL, Family::id)));
    line(format!(
        "values distribution: {}",
        ids(Distribution::ALL, Distribution::id)
    ));
    line(format!("values arch: {}", ids(Arch::ALL, Arch::id)));
    line(format!("values kind: {}", ids(Kind::ALL, Kind::id)));
    line(format!(
        "values update_mode: {}",
        ids(UpdateModeId::ALL, UpdateModeId::id)
    ));
    line(format!(
        "values check_result: {}",
        ids(CheckResult::ALL, CheckResult::id)
    ));
    line(format!(
        "values download_result: {}",
        ids(DownloadResult::ALL, DownloadResult::id)
    ));
    line(format!(
        "values install_result: {}",
        ids(InstallResult::ALL, InstallResult::id)
    ));
    line(format!("values reason: {}", ids(Reason::ALL, Reason::id)));
    line(format!(
        "values thread: {}",
        ids(ThreadRole::ALL, ThreadRole::id)
    ));
    line(format!("values module: {}", ids(Module::ALL, Module::id)));
    line(format!(
        "limits: events {MAX_EVENTS}, bytes {MAX_BYTES}, frames {MAX_FRAMES}"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_round_trip_through_epoch_days() {
        for secs in [0_i64, 86_399, 86_400, 1_800_000_000, 1_900_000_000] {
            let day = Day::from_epoch(secs);
            assert_eq!(day.epoch_days(), secs.div_euclid(86_400), "{day:?}");
        }
        assert_eq!(Day::from_epoch(0).as_str(), "1970-01-01");
        assert_eq!(Day::from_epoch(1_772_409_600).as_str(), "2026-03-02");
    }

    #[test]
    fn versions_and_locations_are_checked() {
        assert!(Version::new("0.5.1").is_some());
        assert!(Version::new("0.5.1-rc.2").is_some());
        assert!(Version::new("1.2").is_none());
        assert!(Version::new("0.5.1-beta").is_none());
        assert!(valid_location("crates/ps-scan/src/walk.rs:212:17"));
        assert!(!valid_location("/home/anna/x.rs:1:1"));
        assert!(!valid_location("crates/../x.rs:1:1"));
        assert!(!valid_location("crates/x.txt:1:1"));
        assert!(valid_offset("0x1a2b") && valid_offset("-0x40") && !valid_offset("1a2b"));
    }
}

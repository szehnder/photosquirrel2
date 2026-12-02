//! The system fields of a report (spec `telemetry` "Report envelope"): OS family, `major.minor` version, the Linux
//! distribution when it is on the built-in list, and the CPU architecture. Nothing else is read.

use crate::schema::{Arch, Distribution, Family, Kind, Os, OsVersion, System};

/// `PHOTOSQUIRREL_TELEMETRY=0` or `DO_NOT_TRACK=1` force every report off for this process.
pub fn forced_off_by(telemetry: Option<&str>, do_not_track: Option<&str>) -> Option<&'static str> {
    if telemetry.map(str::trim) == Some("0") {
        Some("PHOTOSQUIRREL_TELEMETRY")
    } else if do_not_track.map(str::trim) == Some("1") {
        Some("DO_NOT_TRACK")
    } else {
        None
    }
}

/// The variable that forces reports off in this process's environment, if one does.
pub fn forced_off() -> Option<&'static str> {
    forced_off_by(
        std::env::var("PHOTOSQUIRREL_TELEMETRY").ok().as_deref(),
        std::env::var("DO_NOT_TRACK").ok().as_deref(),
    )
}

/// `major.minor` digits of a version text (`24.04.1` becomes `24.04`; `15` stays `15`), or `None`.
pub fn major_minor(text: &str) -> Option<OsVersion> {
    let mut parts = text.trim().split('.');
    let major = parts.next().filter(|p| !p.is_empty())?;
    let joined = match parts.next().filter(|p| !p.is_empty()) {
        Some(minor) => format!("{major}.{minor}"),
        None => major.to_owned(),
    };
    OsVersion::new(&joined)
}

/// The distribution and version of an `os-release` file's text. A distribution off the list is `other` and its
/// version is dropped, so a rare system says nothing; rolling releases have no `VERSION_ID`.
pub fn parse_os_release(text: &str) -> (Distribution, Option<OsVersion>) {
    let value = |key: &str| {
        text.lines().find_map(|l| {
            l.strip_prefix(key)
                .and_then(|r| r.strip_prefix('='))
                .map(|v| v.trim().trim_matches('"').trim_matches('\'').to_owned())
        })
    };
    let distribution = Distribution::from_os_release_id(&value("ID").unwrap_or_default());
    if distribution == Distribution::Other {
        return (distribution, None);
    }
    (
        distribution,
        value("VERSION_ID").and_then(|v| major_minor(&v)),
    )
}

/// `ProductVersion` of macOS's `SystemVersion.plist`.
pub fn parse_system_version_plist(text: &str) -> Option<OsVersion> {
    let at = text.find("<key>ProductVersion</key>")?;
    let rest = &text[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")? + start;
    major_minor(&rest[start..end])
}

/// Windows 10 or 11 from `ver` output (`Microsoft Windows [Version 10.0.22631.3007]`): build 22000 and up is 11.
pub fn parse_windows_ver(text: &str) -> Option<OsVersion> {
    let v = text.split("Version ").nth(1)?.split(']').next()?;
    let mut p = v.split('.');
    let (major, _minor, build) = (p.next()?, p.next()?, p.next()?);
    if major != "10" {
        return None;
    }
    let build: u32 = build.parse().ok()?;
    OsVersion::new(if build >= 22_000 { "11" } else { "10" })
}

fn os() -> Os {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/etc/os-release")
            .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
            .unwrap_or_default();
        let (distribution, version) = parse_os_release(&text);
        Os {
            family: Family::Linux,
            distribution: Some(distribution),
            version,
        }
    }
    #[cfg(target_os = "macos")]
    {
        let text = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
            .unwrap_or_default();
        Os {
            family: Family::Macos,
            distribution: None,
            version: parse_system_version_plist(&text),
        }
    }
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        Os {
            family: Family::Windows,
            distribution: None,
            version: parse_windows_ver(&out),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Os {
            family: Family::Linux,
            distribution: Some(Distribution::Other),
            version: None,
        }
    }
}

/// The CPU architecture of this build.
pub fn arch() -> Arch {
    if cfg!(target_arch = "aarch64") {
        Arch::Aarch64
    } else {
        Arch::X86_64
    }
}

/// The system fields of this machine for an installation of `kind`.
pub fn probe(kind: Kind) -> System {
    System {
        os: os(),
        arch: arch(),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_telemetry_uncommon_distribution_reported_as_other() {
        let (d, v) = parse_os_release("NAME=\"Obscure\"\nID=obscureos\nVERSION_ID=\"3.4.5\"\n");
        assert_eq!(d, Distribution::Other);
        assert!(v.is_none(), "no version string from os-release");
        let (d, v) = parse_os_release("ID=ubuntu\nVERSION_ID=\"24.04\"\nVERSION_CODENAME=noble\n");
        assert_eq!(
            (d, v.unwrap().as_str().to_owned()),
            (Distribution::Ubuntu, "24.04".into())
        );
        let (d, v) = parse_os_release("ID=arch\n");
        assert_eq!(d, Distribution::Arch);
        assert!(v.is_none(), "rolling releases have no version");
    }

    #[test]
    fn version_strings_for_macos_and_windows() {
        let plist = "<dict><key>ProductName</key><string>macOS</string>\
                     <key>ProductVersion</key><string>15.1.1</string></dict>";
        assert_eq!(parse_system_version_plist(plist).unwrap().as_str(), "15.1");
        assert_eq!(
            parse_windows_ver("\r\nMicrosoft Windows [Version 10.0.22631.3007]\r\n")
                .unwrap()
                .as_str(),
            "11"
        );
        assert_eq!(
            parse_windows_ver("Microsoft Windows [Version 10.0.19045.1]")
                .unwrap()
                .as_str(),
            "10"
        );
        assert!(major_minor("").is_none() && major_minor("x.y").is_none());
    }

    #[test]
    fn the_environment_forces_reports_off() {
        assert_eq!(
            forced_off_by(Some("0"), None),
            Some("PHOTOSQUIRREL_TELEMETRY")
        );
        assert_eq!(forced_off_by(None, Some("1")), Some("DO_NOT_TRACK"));
        assert_eq!(forced_off_by(Some("1"), Some("0")), None);
        assert_eq!(forced_off_by(None, None), None);
    }
}

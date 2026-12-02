//! Spec `telemetry`: the closed schema, its public documentation and the contract with the collector's fixtures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use ps_telemetry::schema::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ubuntu_appimage() -> System {
    System {
        os: Os {
            family: Family::Linux,
            distribution: Some(Distribution::Ubuntu),
            version: OsVersion::new("24.04"),
        },
        arch: Arch::X86_64,
        kind: Kind::Appimage,
    }
}

fn sample_events() -> Vec<Event> {
    let day = Day::new("2027-03-02").unwrap();
    let app = Version::new("0.5.1").unwrap();
    vec![
        Event::ActiveDay {
            day: day.clone(),
            app: app.clone(),
            update_mode: UpdateModeId::Automatic,
        },
        Event::UpdateCheck {
            day: day.clone(),
            app: app.clone(),
            result: CheckResult::Failed,
            reason: Some(Reason::Network),
        },
        Event::UpdateDownload {
            day: day.clone(),
            app: app.clone(),
            target: Version::new("0.5.2").unwrap(),
            result: DownloadResult::Ok,
            reason: None,
        },
        Event::UpdateInstall {
            day,
            app,
            previous: Version::new("0.5.1").unwrap(),
            target: Version::new("0.5.2").unwrap(),
            result: InstallResult::RolledBack,
            reason: Some(Reason::StartFailed),
        },
    ]
}

#[test]
fn scenario_telemetry_documented_schema_matches_the_code() {
    let doc = std::fs::read_to_string(root().join("docs/telemetry.md")).unwrap();
    let start = doc.find("```text\nschema 1\n").expect("the schema block") + "```text\n".len();
    let end = start + doc[start..].find("```").unwrap();
    assert_eq!(&doc[start..end], describe());
}

#[test]
fn scenario_telemetry_envelope_holds_only_the_documented_fields() {
    let report = Report::new(&ubuntu_appimage(), sample_events());
    let text = serialize(&report);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["arch", "events", "kind", "os", "schema"],
        "exactly the documented keys"
    );
    assert!(
        text.starts_with("{\"schema\":1,\"os\":"),
        "documented field order"
    );
    assert_eq!(v["os"]["family"], "linux");
    assert_eq!(v["os"]["distribution"], "ubuntu");
    assert_eq!(v["os"]["version"], "24.04");
    assert_eq!(v["arch"], "x86_64");
    assert_eq!(v["kind"], "appimage");
    // And back, strictly.
    assert_eq!(parse_report(&text).unwrap(), report);
}

#[test]
fn scenario_telemetry_extra_field_rejected_by_the_client_schema() {
    let text = serialize(&Report::new(&ubuntu_appimage(), sample_events()));
    let extra = text.replacen("\"schema\":1", "\"schema\":1,\"id\":\"x\"", 1);
    assert!(parse_report(&extra).is_err());
    let value = text.replacen("\"automatic\"", "\"sometimes\"", 1);
    assert!(parse_report(&value).is_err());
    let in_event = text.replacen(
        "\"name\":\"active_day\"",
        "\"name\":\"active_day\",\"locale\":\"de\"",
        1,
    );
    assert!(parse_report(&in_event).is_err());
    assert!(parse_report(&text).is_ok());
}

fn fixtures(kind: &str) -> Vec<(String, String)> {
    let dir = root().join("collector/fixtures").join(kind);
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The collector's fixed "now" in its tests: 2027-03-02.
fn today() -> i64 {
    Day::new("2027-03-02").unwrap().epoch_days()
}

/// The collector's version rule (collector/src/index.ts, `versionOk`; table in collector/releases.json): a final
/// release of the table, or within the margin above the highest one; `-rc.N` with N 1 to 20. The client does not
/// know the table, so the contract test applies the rule here to every version in a fixture.
fn version_plausible(v: &str) -> bool {
    let table: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("collector/releases.json")).unwrap(),
    )
    .unwrap();
    let parse = |t: &str| -> Vec<u64> { t.split('.').map(|n| n.parse().unwrap()).collect() };
    let released: Vec<&str> = table["released"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let margin = table["margin"]["patch"].as_u64().unwrap();
    let (base, rc) = match v.split_once("-rc.") {
        Some((b, n)) => (b, Some(n.parse::<u64>().unwrap())),
        None => (v, None),
    };
    if rc.is_some_and(|n| !(1..=20).contains(&n)) {
        return false;
    }
    if released.contains(&base) {
        return true;
    }
    let b = parse(base);
    let highest = released.iter().map(|r| parse(r)).max().unwrap();
    if b[0] != highest[0] {
        return false;
    }
    if b[1] == highest[1] {
        return b[2] > highest[2] && b[2] <= highest[2] + margin;
    }
    b[1] == highest[1] + 1 && b[2] <= margin
}

/// Every `app`, `previous` and `target` string anywhere in the fixture.
fn versions_in(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                match (k.as_str(), v) {
                    ("app" | "previous" | "target", serde_json::Value::String(s)) => {
                        out.push(s.clone());
                    }
                    _ => versions_in(v, out),
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|i| versions_in(i, out)),
        _ => {}
    }
}

fn accepts(name: &str, text: &str) -> bool {
    let schema_ok = if name.starts_with("report-") {
        parse_report(text).is_ok_and(|r| r.validate_window(today()).is_ok())
    } else {
        parse_crash(text).is_ok()
    };
    if !schema_ok {
        return false;
    }
    let mut versions = Vec::new();
    versions_in(&serde_json::from_str(text).unwrap(), &mut versions);
    versions.iter().all(|v| version_plausible(v))
}

#[test]
fn scenario_telemetry_unknown_field_rejected() {
    // The contract with the collector: both read the same fixtures and agree on every one.
    let valid = fixtures("valid");
    let invalid = fixtures("invalid");
    assert!(valid.len() >= 12 && invalid.len() >= 20);
    for (name, text) in &valid {
        assert!(
            accepts(name, text),
            "the client schema rejects valid fixture {name}"
        );
    }
    for (name, text) in &invalid {
        assert!(
            !accepts(name, text),
            "the client schema accepts invalid fixture {name}"
        );
    }
}

#[test]
fn scenario_telemetry_only_counters_stored() {
    // The collector's tables hold counters and the closed values only: no address, header, time or body column.
    let mut files: Vec<_> = std::fs::read_dir(root().join("collector/migrations"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    let sql: String = files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect();
    let lower: String = sql
        .lines()
        .filter(|l| !l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    for banned in [
        "ip",
        "header",
        "agent",
        "created",
        "arrived",
        "timestamp",
        "body",
        "raw",
        "cookie",
    ] {
        assert!(
            !lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == banned || w.starts_with(&format!("{banned}_"))),
            "the schema has a column named like {banned}"
        );
    }
    assert!(lower.contains("counts") && lower.contains("crashes"));
    // The scenario's behavioural test runs in the collector's own suite (`npm test`).
    let js = std::fs::read_to_string(root().join("collector/test/collector.test.ts")).unwrap();
    assert!(js.contains("scenario_telemetry_only_counters_stored"));
    assert!(js.contains("scenario_telemetry_unknown_field_rejected"));
}

//! `cli` interrupt scenarios (headless-cli task 2.3), in their own test binary so no other scan competes for the
//! cores while the 1 s exit bound is measured. The tests run one at a time; the one asserting the 1 s bound is a
//! timing test, run alone by `cargo xtask timing` (ADR-0076).
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn cli(data: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_photosquirrel-cli"));
    c.env("PHOTOSQUIRREL_DATA_DIR", data)
        .env_remove("PHOTOSQUIRREL_CONFIG_DIR")
        .stdin(Stdio::null());
    c
}

fn ok(data: &Path, args: &[&str]) -> Output {
    let o = cli(data).args(args).output().unwrap();
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap()
}

/// The medium corpus when present (`target/corpus-medium`), else a small one generated here.
fn medium_or_small() -> PathBuf {
    let m = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/corpus-medium");
    if ps_fixtures::Truth::read(&m).is_ok() {
        return m.canonicalize().unwrap();
    }
    ps_fixtures::shared_corpus(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "cli-interrupt-corpus-small-42",
        42,
        ps_fixtures::Preset::Small,
    )
}

/// Configure a poster-frame tool that takes half a second per video (`scanning.poster_frame_tool`), so that a scan
/// of the small corpus is certainly still running when the interrupt arrives: its videos keep it alive for seconds
/// after the photos are done (at most two tool calls run at once, ADR-0120), whatever the machine's speed and
/// however many photos are byte copies that are not decoded (ADR-0144). A cancel kills the tool (ADR-0114).
fn slow_poster_tool(data: &Path) {
    let dir = data.join("tools");
    std::fs::create_dir_all(&dir).unwrap();
    let frame = dir.join("frame.jpg");
    std::fs::write(&frame, ps_fixtures::media::jpeg(640, 360, 9, 85)).unwrap();
    let tool = dir.join("slow-ffmpeg");
    std::fs::write(
        &tool,
        format!(
            "#!/bin/sh\n[ \"$1\" = --warm-up ] && exit 0\nsleep 0.5\ncat '{}'\n",
            frame.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The first start of a new executable can be slow (macOS checks it): not during the scan.
    assert!(
        Command::new(&tool)
            .arg("--warm-up")
            .status()
            .unwrap()
            .success()
    );
    let config = data.join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        format!("[scanning]\nposter_frame_tool = '{}'\n", tool.display()),
    )
    .unwrap();
}

/// Start a scan of the medium corpus (small when absent), interrupt it with SIGINT once files are being
/// processed; returns the data folder, run id, files processed before the interrupt and the time from the interrupt
/// to the exit.
fn interrupted_scan() -> (tempfile::TempDir, i64, u64, Duration) {
    let data = tempfile::tempdir().unwrap();
    slow_poster_tool(data.path());
    let root = medium_or_small();
    for d in ["drive-a", "drive-b", "drive-c"] {
        ok(
            data.path(),
            &["sources", "add", root.join(d).to_str().unwrap()],
        );
    }
    let mut child = cli(data.path())
        .args(["--json", "scan"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    // Wait until files are being processed.
    loop {
        let l = out.next().expect("snapshot line").unwrap();
        let v: Value = serde_json::from_str(&l).unwrap();
        if v["data"]["processed"].as_u64().unwrap_or(0) > 20 {
            break;
        }
    }
    let t = Instant::now();
    let kill = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(kill.success());
    let rest: Vec<String> = out.map(|l| l.unwrap()).collect();
    let status = child.wait().unwrap();
    let took = t.elapsed();
    assert_eq!(status.code(), Some(130));
    let summary: Value = serde_json::from_str(rest.last().unwrap()).unwrap();
    assert_eq!(summary["type"], "summary");
    assert_eq!(summary["data"]["status"], "cancelled");
    let run = summary["data"]["run"].as_i64().unwrap();
    let first = summary["data"]["processed"].as_u64().unwrap();
    let st = json(&ok(data.path(), &["--json", "status"]));
    assert_eq!(st["data"]["runs"][0]["status"], "cancelled");
    (data, run, first, took)
}

#[test]
// A wall-clock bound (exit within 1 s): run alone, after the other tests, by `cargo xtask timing` (ADR-0076).
#[ignore = "timing"]
fn scenario_cli_ctrl_c_cancels_scan() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_data, _run, _first, took) = interrupted_scan();
    println!("exit after the interrupt: {took:?}");
    assert!(took < Duration::from_secs(1), "exited after {took:?}");
}

#[test]
fn scenario_cli_resume_an_interrupted_run() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (data, run, first, _) = interrupted_scan();
    let o = ok(data.path(), &["--json", "scan", "--resume"]);
    let s = String::from_utf8_lossy(&o.stdout);
    let last: Value = serde_json::from_str(s.lines().last().unwrap()).unwrap();
    assert_eq!(last["data"]["status"], "completed");
    assert_eq!(last["data"]["run"].as_i64().unwrap(), run, "same run id");
    let files = last["data"]["stages"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap())
        .sum::<u64>();
    let second = last["data"]["processed"].as_u64().unwrap();
    assert!(
        first > 0 && second < files,
        "finished files are not re-read: {second} of {files}"
    );
}

/// D5: while one process owns the catalog (a scan, here paused so it stays alive), a mutating command in a
/// second process exits 2 with a clear message and changes nothing, read-only commands observe it, and the
/// live run is never marked interrupted.
///
/// The scan starts on battery with pause on battery on (a fake power supply, as in `tests/power.rs`), so it is
/// paused before it reads a file and cannot end before the second process runs: a scan of the small corpus that
/// was paused from outside after its first files was often over first (ADR-0144 made it shorter still).
#[test]
fn second_process_mutation_refused_while_a_scan_owns_the_catalog() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let data = tempfile::tempdir().unwrap();
    let root = medium_or_small();
    for d in ["drive-a", "drive-b"] {
        ok(
            data.path(),
            &["sources", "add", root.join(d).to_str().unwrap()],
        );
    }
    let config = data.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        "[general]\npause_on_battery = true\n",
    )
    .unwrap();
    let supply = tempfile::tempdir().unwrap();
    for (dir, file, text) in [
        ("BAT0", "type", "Battery\n"),
        ("BAT0", "status", "Discharging\n"),
        ("AC", "type", "Mains\n"),
        ("AC", "online", "0\n"),
    ] {
        std::fs::create_dir_all(supply.path().join(dir)).unwrap();
        std::fs::write(supply.path().join(dir).join(file), text).unwrap();
    }
    let mut child = cli(data.path())
        .env("PHOTOSQUIRREL_POWER_SUPPLY_DIR", supply.path())
        .args(["--json", "scan"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    loop {
        let l = out.next().expect("the power pause line").unwrap();
        let v: Value = serde_json::from_str(&l).unwrap();
        if v["type"] == "power" && v["data"]["event"] == "paused_on_battery" {
            break;
        }
    }
    // Keep reading the scan's output so it never blocks on a full pipe.
    let drain = std::thread::spawn(move || out.map(|l| l.unwrap()).collect::<Vec<_>>());
    ok(data.path(), &["scan", "pause"]);

    let o = cli(data.path())
        .args(["sources", "add", root.join("drive-c").to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("another PhotoSquirrel process"), "{err}");

    let st = json(&ok(data.path(), &["--json", "status"]));
    assert_eq!(st["data"]["sources"], 2, "the refused add changed nothing");
    assert_eq!(st["data"]["runs"][0]["status"], "paused");
    ok(data.path(), &["--json", "groups", "list"]);

    ok(data.path(), &["scan", "cancel"]);
    assert!(child.wait().unwrap().success());
    drain.join().unwrap();
    let st = json(&ok(data.path(), &["--json", "status"]));
    assert_eq!(st["data"]["runs"][0]["status"], "cancelled");
    // The owner is gone: mutations work again.
    ok(
        data.path(),
        &["sources", "add", root.join("drive-c").to_str().unwrap()],
    );
}

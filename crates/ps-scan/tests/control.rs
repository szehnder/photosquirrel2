//! `scan-control` scenarios (scanning tasks 5.1-5.5): run records, the single-active-run rule, pause and
//! cancel latency, no partial results, resume, crash recovery and sources lost mid-scan.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};
use std::time::{Duration, Instant};

use common::*;
use ps_model::{MediaKind, RunStatus, SourceId, SourceStatus, Stage};
use ps_scan::{ScanError, ScanOptions, Scanner};

const CHILD_ENV: &str = "PS_SCAN_KILL_CHILD";

fn drive_roots() -> Vec<PathBuf> {
    let c = corpus();
    c.truth.drives.iter().map(|d| c.root.join(d)).collect()
}

/// Add every corpus drive as a source.
fn add_drives(e: &Env) -> Vec<SourceId> {
    drive_roots().iter().map(|r| e.add(r)).collect()
}

/// The final catalog of a scanner, normalised: drive name + path -> comparable record.
fn final_catalog(e: &Env) -> BTreeMap<String, String> {
    let roots: BTreeMap<SourceId, String> = e
        .s()
        .sources()
        .expect("sources")
        .into_iter()
        .map(|s| {
            (
                s.id,
                s.root
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned(),
            )
        })
        .collect();
    let mut out = BTreeMap::new();
    for (id, name) in roots {
        for (p, f) in e.files(id) {
            out.insert(format!("{name}/{p}"), normalized(&f));
        }
    }
    out
}

/// An uninterrupted scan of the corpus, for comparisons.
fn reference() -> &'static BTreeMap<String, String> {
    static R: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let e = env();
        add_drives(&e);
        completed(&e.scan(&[]));
        final_catalog(&e)
    })
}

#[test]
fn scenario_scan_control_completed_run_recorded() {
    let _cores = shared();
    let e = env();
    add_drives(&e);
    let summary = e.scan(&[]);
    completed(&summary);
    let runs = e.s().runs().expect("runs");
    assert_eq!(runs.len(), 1);
    let r = &runs[0];
    assert_eq!(r.status, RunStatus::Completed);
    assert!(r.started_at_ms > 0);
    let ended = r.ended_at_ms.expect("end time");
    assert!(ended >= r.started_at_ms);
    let stored = e.s().summary(r.id).expect("summary").expect("stored");
    assert_eq!(stored, summary);
    assert_eq!(stored.stages.total(), corpus().truth.files.len() as u64);
    assert!(stored.stages.thumbed > 0 && stored.stages.skipped > 0);
    assert!(
        r.stats["stages"]["thumbed"].as_u64().is_some(),
        "per-stage totals in the run row"
    );
}

#[test]
fn scenario_scan_control_second_scan_rejected_while_running() {
    let _cores = shared();
    let e = env_with(ScanOptions {
        read_delay: Some(Duration::from_millis(50)),
        ..ScanOptions::default()
    });
    add_drives(&e);
    let first = e.s().start_scan(&[]).expect("start");
    let err = e.s().start_scan(&[]).expect_err("second start");
    match err {
        ScanError::RunActive(id) => assert_eq!(id, first),
        other => panic!("expected RunActive, got {other:?}"),
    }
    assert!(
        e.s()
            .start_scan(&[])
            .expect_err("again")
            .to_string()
            .contains(&first.to_string()),
        "the refusal names the active run"
    );
    e.s().cancel().expect("cancel");
    e.s().wait();
    assert_eq!(e.s().runs().expect("runs").len(), 1);
}

#[test]
// A wall-clock budget: run alone, after the other tests, by `cargo xtask timing` (part of `cargo xtask ci`; ADR-0076).
#[ignore = "timing"]
fn scenario_scan_control_cancel_within_250_ms() {
    let _cores = exclusive();
    let e = env();
    add_drives(&e);
    e.s().start_scan(&[]).expect("start");
    wait_snapshot(e.s(), Duration::from_secs(120), "analysis under way", |s| {
        s.to_process > 0 && s.processed * 5 >= s.to_process && s.active_workers > 0
    });
    let t = Instant::now();
    e.s().cancel().expect("cancel");
    let summary = e.s().wait().expect("summary");
    let latency = t.elapsed();
    println!("cancel latency: {latency:?}");
    assert!(
        latency <= ps_fixtures::ci_slack(Duration::from_millis(250)),
        "all threads stopped after {latency:?}"
    );
    assert_eq!(summary.status, RunStatus::Cancelled);
    assert_eq!(e.s().snapshot().expect("snapshot").active_workers, 0);
    let run = &e.s().runs().expect("runs")[0];
    assert_eq!(run.status, RunStatus::Cancelled);
    // A cancelled run leaves unfinished files (it really stopped early).
    assert!(summary.processed < summary.sources.iter().map(|s| s.to_process).sum());
}

#[test]
// A wall-clock budget: run alone, after the other tests, by `cargo xtask timing` (part of `cargo xtask ci`; ADR-0076).
#[ignore = "timing"]
fn scenario_scan_control_pause_within_250_ms() {
    let _cores = exclusive();
    let e = env();
    add_drives(&e);
    let run = e.s().start_scan(&[]).expect("start");
    wait_snapshot(e.s(), Duration::from_secs(120), "analysis under way", |s| {
        s.processed > 20 && s.active_workers > 0
    });
    let t = Instant::now();
    e.s().pause().expect("pause");
    wait_snapshot(e.s(), Duration::from_secs(5), "idle threads", |s| {
        s.active_workers == 0
    });
    let latency = t.elapsed();
    println!("pause latency: {latency:?}");
    assert!(
        latency <= ps_fixtures::ci_slack(Duration::from_millis(250)),
        "idle after {latency:?}"
    );
    // No new file starts while paused.
    let opens = e.instr.open_count();
    let processed = e.s().snapshot().expect("snap").processed;
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(e.instr.open_count(), opens, "no file opened while paused");
    let snap = e.s().snapshot().expect("snap");
    assert!(
        snap.processed <= processed + 64,
        "only in-flight results land"
    );
    assert_eq!(snap.status, RunStatus::Paused);
    assert_eq!(
        e.s()
            .catalog()
            .read()
            .run(run)
            .expect("run")
            .expect("rec")
            .status,
        RunStatus::Paused
    );
    e.s().resume().expect("resume");
    completed(&e.s().wait().expect("summary"));
}

/// A 16 MB TIFF of 65536x65536 8-bit grey in 256 uncompressed 4096x4096 tiles that all share one block: exactly
/// the 4 GiB decode-work cap (ADR-0088), so it decodes for seconds on a CPU worker without a read.
fn slow_tiff() -> Vec<u8> {
    let (side, tile, n) = (65_536u32, 4096u32, 256u32);
    let mut t = b"II\x2A\x00\0\0\0\0".to_vec();
    t.extend((0..tile * tile).map(|i| (i % 251) as u8));
    let offsets = t.len() as u32;
    t.extend((0..n).flat_map(|_| 8u32.to_le_bytes()));
    let counts = t.len() as u32;
    t.extend((0..n).flat_map(|_| (tile * tile).to_le_bytes()));
    let ifd = t.len() as u32;
    t[4..8].copy_from_slice(&ifd.to_le_bytes());
    let entries: [(u16, u16, u32, u32); 10] = [
        (0x0100, 4, 1, side),
        (0x0101, 4, 1, side),
        (0x0102, 3, 1, 8),
        (0x0103, 3, 1, 1),
        (0x0106, 3, 1, 1),
        (0x0115, 3, 1, 1),
        (0x0142, 4, 1, tile),
        (0x0143, 4, 1, tile),
        (0x0144, 4, n, offsets),
        (0x0145, 4, n, counts),
    ];
    t.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, typ, count, value) in entries {
        t.extend_from_slice(&tag.to_le_bytes());
        t.extend_from_slice(&typ.to_le_bytes());
        t.extend_from_slice(&count.to_le_bytes());
        t.extend_from_slice(&value.to_le_bytes());
    }
    t.extend_from_slice(&0u32.to_le_bytes());
    t
}

#[test]
// A wall-clock budget: run alone, after the other tests, by `cargo xtask timing` (part of `cargo xtask ci`; ADR-0076).
#[ignore = "timing"]
fn cancel_reaches_a_long_tiff_decode_within_250_ms() {
    let _cores = exclusive();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("scans");
    std::fs::create_dir(&root).expect("mkdir");
    ps_fixtures::scratch::write(root.join("slow.tif"), slow_tiff()).expect("write");
    let e = env();
    let id = e.add(&root);
    e.s().start_scan(&[id]).expect("start");
    // Read and handed to a CPU worker (the job holds its buffer budget), then well into the decode.
    wait_snapshot(e.s(), Duration::from_secs(60), "decode under way", |s| {
        s.buffered_bytes > 0 && s.active_workers > 0
    });
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    e.s().cancel().expect("cancel");
    let summary = e.s().wait().expect("summary");
    let latency = t.elapsed();
    println!("cancel latency during a TIFF decode: {latency:?}");
    assert!(
        latency <= ps_fixtures::ci_slack(Duration::from_millis(250)),
        "stopped after {latency:?}"
    );
    assert_eq!(summary.status, RunStatus::Cancelled);
    let f = &e.files(id)["slow.tif"];
    assert_eq!(
        f.stage,
        Stage::Probed,
        "the cancelled decode left no result"
    );
}

#[test]
// A wall-clock budget: run alone, after the other tests, by `cargo xtask timing` (part of `cargo xtask ci`; ADR-0076).
#[ignore = "timing"]
fn cancel_reaches_a_hung_avif_decode_within_250_ms() {
    let _cores = exclusive();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("avif");
    std::fs::create_dir(&root).expect("mkdir");
    ps_fixtures::scratch::write(
        root.join("photo.avif"),
        include_bytes!("../../ps-media/tests/data/photo.avif"),
    )
    .expect("write");
    // Every AVIF decode hangs (test-only hook) until released: a decode that never returns.
    ps_media::av1::hooks::hang();
    let e = env();
    let id = e.add(&root);
    e.s().start_scan(&[id]).expect("start");
    let t = Instant::now();
    while ps_media::av1::live_decodes().0 == 0 {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "the decode never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    e.s().cancel().expect("cancel");
    let summary = e.s().wait().expect("summary");
    let latency = t.elapsed();
    println!("cancel latency during a hung AVIF decode: {latency:?}");
    // The decode thread is abandoned (still counted), not waited for.
    let (in_flight, abandoned) = ps_media::av1::live_decodes();
    ps_media::av1::hooks::release();
    assert!(
        latency <= ps_fixtures::ci_slack(Duration::from_millis(250)),
        "stopped after {latency:?}"
    );
    assert_eq!(summary.status, RunStatus::Cancelled);
    assert_eq!((in_flight, abandoned), (0, 1));
    let f = &e.files(id)["photo.avif"];
    assert_eq!(
        f.stage,
        Stage::Probed,
        "the cancelled decode left no result"
    );
    let t = Instant::now();
    while ps_media::av1::live_decodes() != (0, 0) && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        ps_media::av1::live_decodes(),
        (0, 0),
        "the released thread ended"
    );
}

/// Candidate-sized files that take long to read: a camera JPEG padded (sparsely) to `size` bytes.
fn big_files(dir: &Path, n: usize, size: u64) {
    std::fs::create_dir_all(dir).expect("mkdir");
    for i in 0..n {
        let jpeg = ps_fixtures::media::jpeg_with_exif(
            1200,
            900,
            i as u64,
            85,
            &ps_fixtures::media::ExifSpec::canon_5d(),
        );
        let p = dir.join(format!("big-{i:03}.jpg"));
        ps_fixtures::scratch::write(&p, &jpeg).expect("write");
        ps_fixtures::scratch::pad(&p, size).expect("pad");
    }
}

#[test]
fn scenario_scan_control_no_partial_results_visible() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("big");
    big_files(&root, 24, 40 * 1024 * 1024);
    let e = env_with(ScanOptions {
        chunk_delay: Some(Duration::from_millis(4)),
        device_class: Some(std::sync::Arc::new(|_: &Path| {
            ps_model::DeviceClass::SolidState
        })),
        ..ScanOptions::default()
    });
    let id = e.add(&root);
    for (round, after) in [60u64, 150, 300, 450].into_iter().enumerate() {
        e.s().start_scan(&[id]).expect("start");
        std::thread::sleep(Duration::from_millis(after));
        let mid_read = e.s().snapshot().expect("snapshot").buffered_bytes;
        let _ = e.s().cancel();
        let s = e.s().wait().expect("summary");
        println!("round {round}: cancelled after {after} ms with {mid_read} bytes buffered; {s:?}");
        for f in e.files(id).values() {
            match f.stage {
                Stage::Analyzed | Stage::Thumbed => {
                    assert!(
                        f.identity.is_some(),
                        "{} analyzed without identity",
                        f.key.path
                    );
                    assert!(
                        e.readers().metadata(f.id).expect("metadata").is_some(),
                        "{} analyzed without metadata",
                        f.key.path
                    );
                    if f.media_kind() == Some(MediaKind::Image) {
                        assert!(f.hashes.is_some(), "{} analyzed without hashes", f.key.path);
                    }
                }
                Stage::Discovered | Stage::Probed => {
                    assert!(f.identity.is_none() && f.hashes.is_none(), "{}", f.key.path);
                }
                Stage::Skipped | Stage::Failed => {}
            }
        }
    }
    // Every round made progress and the files resume to completion.
    let last = e.s().runs().expect("runs").last().expect("run").id;
    e.s().resume_run(last).expect("resume");
    completed(&e.s().wait().expect("summary"));
    assert!(e.files(id).values().all(|f| f.stage == Stage::Thumbed));
}

#[test]
fn scenario_scan_control_resume_skips_finished_files() {
    let _cores = shared();
    let e = env();
    let ids = add_drives(&e);
    let run = e.s().start_scan(&[]).expect("start");
    wait_snapshot(e.s(), Duration::from_secs(120), "40% thumbed", |s| {
        s.to_process > 0 && s.processed * 10 >= s.to_process * 4
    });
    e.s().cancel().expect("cancel");
    assert_eq!(e.s().wait().expect("summary").status, RunStatus::Cancelled);
    let roots: BTreeMap<SourceId, PathBuf> = e
        .s()
        .sources()
        .expect("sources")
        .into_iter()
        .map(|s| (s.id, s.root))
        .collect();
    let mut finished = BTreeSet::new();
    for id in &ids {
        for (p, f) in e.files(*id) {
            if f.stage.is_terminal() {
                finished.insert(roots[id].join(p));
            }
        }
    }
    assert!(!finished.is_empty());
    e.instr.reset();
    assert_eq!(e.s().resume_run(run).expect("resume"), run);
    let summary = e.s().wait().expect("summary");
    completed(&summary);
    for o in e.instr.opens() {
        assert!(
            !finished.contains(&o.path),
            "{} read again",
            o.path.display()
        );
    }
    assert_eq!(
        &final_catalog(&e),
        reference(),
        "same catalog as an uninterrupted scan"
    );
    assert_eq!(
        e.s().runs().expect("runs").len(),
        1,
        "the same run was resumed"
    );
}

#[test]
fn scenario_scan_control_killed_scan_becomes_interrupted() {
    let _cores = shared();
    let exe = std::env::current_exe().expect("exe");
    let corpus_root = corpus().root.clone();
    for (round, extra) in [0u64, 400].into_iter().enumerate() {
        let data = tempfile::tempdir().expect("data");
        let mut child = Proc::new(&exe)
            .args([
                "kill_child",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_ENV, data.path())
            .env("PS_SCAN_KILL_CORPUS", &corpus_root)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn child");
        let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
        loop {
            let line = lines.next().expect("child exited early").expect("line");
            if line.contains("child-ready") {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(extra));
        child.kill().expect("kill"); // SIGKILL
        child.wait().expect("wait");

        let scanner = Scanner::open(data.path(), ScanOptions::default()).expect("reopen");
        let runs = scanner.runs().expect("runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Interrupted, "round {round}");
        assert_eq!(scanner.recovered_runs(), &[runs[0].id]);
        drop(scanner);
        let e = env_at(data.path());
        e.s().resume_run(runs[0].id).expect("resume");
        completed(&e.s().wait().expect("summary"));
        assert_eq!(&final_catalog(&e), reference(), "round {round}");
    }
}

/// The child of the kill test: scans the corpus slowly, reports once a tenth is done, then waits to die. The delay
/// per file, not the decoding, is what keeps the scan alive for the parent's 400 ms: many of the corpus's files are
/// byte copies of each other, which are not decoded (ADR-0144), and 2 ms per file left the scan about that long.
#[test]
#[ignore = "child process of scenario_scan_control_killed_scan_becomes_interrupted"]
fn kill_child() {
    let Some(dir) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    let corpus_root = PathBuf::from(std::env::var_os("PS_SCAN_KILL_CORPUS").expect("corpus"));
    let s = Scanner::open(
        Path::new(&dir),
        ScanOptions {
            read_delay: Some(Duration::from_millis(25)),
            ..ScanOptions::default()
        },
    )
    .expect("open");
    for d in ["drive-a", "drive-b", "drive-c"] {
        s.add_source(&corpus_root.join(d)).expect("add");
    }
    s.start_scan(&[]).expect("start");
    loop {
        let snap = s.snapshot().expect("snapshot");
        if snap.to_process > 0 && snap.processed * 10 >= snap.to_process {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("child-ready");
    std::thread::sleep(Duration::from_secs(600));
}

/// Make `from` vanish mid-scan by moving it to `to`. On Unix the rename succeeds while the scanner has files
/// under it open (like a drive pulled out mid-read); Windows refuses it (`Access is denied`) until no handle
/// under the folder is open, so retry until the scanner is between files.
fn unplug(from: &Path, to: &Path) {
    let t = Instant::now();
    loop {
        match ps_fixtures::scratch::rename(from, to) {
            Ok(()) => return,
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    && t.elapsed() < Duration::from_secs(60) =>
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => panic!("unplug {}: {e}", from.display()),
        }
    }
}

#[test]
fn scenario_scan_control_source_vanishes_mid_scan() {
    let _cores = shared();
    let c = corpus();
    let tmp = tempfile::tempdir().expect("tmp");
    let a = tmp.path().join("drive-a");
    let b = tmp.path().join("drive-c");
    copy_tree(&c.root.join("drive-a"), &a);
    copy_tree(&c.root.join("drive-c"), &b);
    let e = env_with(ScanOptions {
        read_delay: Some(Duration::from_millis(15)),
        // Windows cannot rename a folder while a file under it is open, so the unplug below waits for a
        // moment between files; one reader per lane makes those moments regular (every `read_delay`).
        max_readers: if cfg!(windows) {
            1
        } else {
            ScanOptions::default().max_readers
        },
        ..ScanOptions::default()
    });
    let ia = e.add(&a);
    let ib = e.add(&b);
    let run = e.s().start_scan(&[]).expect("start");
    wait_snapshot(e.s(), Duration::from_secs(120), "drive-c under way", |s| {
        s.sources
            .iter()
            .any(|p| p.source == ib && p.processed >= 10)
    });
    let away = tmp.path().join("unplugged");
    unplug(&b, &away);
    let summary = e.s().wait().expect("summary");
    completed(&summary);
    assert_eq!(summary.incomplete_sources, vec![ib], "{summary:#?}");
    assert!(
        e.files(ia).values().all(|f| f.stage.is_terminal()),
        "drive-a completes"
    );
    let src = e.s().sources().expect("sources");
    assert_eq!(
        src.iter().find(|s| s.id == ib).expect("b").status,
        SourceStatus::Offline
    );
    let fb = e.files(ib);
    assert!(
        fb.values().any(|f| !f.stage.is_terminal()),
        "drive-c is unfinished"
    );
    assert!(
        fb.values().all(|f| f.stage != Stage::Failed),
        "unfinished files keep their last completed stage"
    );
    // Re-linked at its new place, a resume finishes it.
    e.s().relink_source(ib, &away).expect("relink");
    e.s().resume_run(run).expect("resume");
    let s2 = e.s().wait().expect("summary");
    completed(&s2);
    assert!(s2.incomplete_sources.is_empty());
    assert!(e.files(ib).values().all(|f| f.stage.is_terminal()));
    assert_eq!(e.files(ib).len(), truth_under(c, "drive-c").count());
}

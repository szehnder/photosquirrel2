//! Performance budgets (scanning tasks 7.1-7.3; ADR-0026/0036). `cargo xtask bench` runs these in release
//! and reads the `measure <budget>=<value> <unit>` lines. Budget assertions apply to optimized builds only:
//! debug builds report the measurement but do not fail on it. Each test prints the load average, since the
//! reference machine is often shared.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use ps_model::{RunStatus, Stage};
use ps_scan::ScanOptions;

fn budget(name: &str, value: f64, unit: &str, max: f64) {
    println!("measure {name}={value:.3} {unit}");
    println!("load average: {}", load_average());
    if !cfg!(debug_assertions) {
        assert!(
            value <= max,
            "{name}: {value:.3} {unit} exceeds the budget of {max} {unit}"
        );
    }
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|_| "unknown".into())
}

fn env_count(var: &str, release: usize, debug: usize) -> usize {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) {
            debug
        } else {
            release
        })
}

/// A cached folder under the target directory, built once by `make` (`ps_fixtures::shared_dir`).
fn cached(name: &str, make: impl FnOnce(&Path)) -> PathBuf {
    ps_fixtures::shared_dir(&PathBuf::from(env!("CARGO_TARGET_TMPDIR")), name, make)
}

/// Read every file once so the scan measures a warm cache.
fn warm(root: &Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read_dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let _ = std::fs::read(&p);
            }
        }
    }
}

/// 50 distinct 12 MP camera JPEGs, generated once.
fn distinct_12mp() -> PathBuf {
    cached("ps-scan-bench-12mp-distinct", |d| {
        for i in 0..50u64 {
            let jpeg = ps_fixtures::media::jpeg_with_exif(
                4000,
                3000,
                i,
                90,
                &ps_fixtures::media::ExifSpec::canon_5d(),
            );
            ps_fixtures::scratch::write(d.join(format!("d{i:02}.jpg")), &jpeg).expect("write");
        }
    })
}

/// `files` paths under `root`, 100 per folder, hard-linked to the distinct JPEGs in turn.
fn link_tree(distinct: &Path, root: &Path, files: usize) {
    for i in 0..files {
        let dir = root.join(format!("{:02}", i / 100));
        std::fs::create_dir_all(&dir).expect("mkdir");
        ps_fixtures::scratch::hard_link(
            distinct.join(format!("d{:02}.jpg", i % 50)),
            dir.join(format!("IMG_{i:05}.JPG")),
        )
        .expect("link");
    }
}

/// identical-copy-reuse (ADR-0144): the scan of a second source that is a byte copy of one already scanned. The
/// same scan with every file decoded is measured beside it and printed, not budgeted.
#[test]
fn scenario_scanning_identical_backup_scan_within_budget() {
    let _cores = exclusive();
    let files = env_count("PS_SCAN_BACKUP_FILES", 2_000, 200);
    let distinct = distinct_12mp();
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("tmp");
    let original = tmp.path().join("original");
    let backup = tmp.path().join("backup");
    // The original holds each photo once; the backup is `files` byte copies of them under other paths.
    link_tree(&distinct, &original, 50);
    link_tree(&distinct, &backup, files);
    warm(&distinct);
    let run = |reuse: bool| {
        let e = env_with(ScanOptions {
            device_class: Some(std::sync::Arc::new(|_: &Path| {
                ps_model::DeviceClass::SolidState
            })),
            reuse_identical: reuse,
            ..ScanOptions::default()
        });
        let a = e.add(&original);
        completed(&e.scan(&[a]));
        let b = e.add(&backup);
        let t = Instant::now();
        let s = e.scan(&[b]);
        let wall = t.elapsed();
        completed(&s);
        assert_eq!(s.stages.thumbed as usize, files, "{s:?}");
        assert_eq!(s.reused as usize, if reuse { files } else { 0 }, "{s:?}");
        wall
    };
    let decoded = run(false);
    let mut reused: Vec<Duration> = (0..3).map(|_| run(true)).collect();
    println!("identical backup of {files} 12 MP JPEGs, taken over: {reused:?}");
    reused.sort();
    let median = reused[reused.len() / 2];
    let per = |d: Duration| d.as_secs_f64() * 1e3 / files as f64;
    println!(
        "decoded again: {:.2} s = {:.2} ms per file = {:.0} files/s; taken over: {:.2} s = {:.2} ms per file = {:.0} files/s ({:.1}x) on {} CPU workers",
        decoded.as_secs_f64(),
        per(decoded),
        files as f64 / decoded.as_secs_f64(),
        median.as_secs_f64(),
        per(median),
        files as f64 / median.as_secs_f64(),
        decoded.as_secs_f64() / median.as_secs_f64(),
        ps_scan::default_cpu_threads()
    );
    budget("rescan-identical-backup", per(median), "ms", 1.0);
}

#[test]
fn scenario_scanning_analysis_throughput_within_budget() {
    let _cores = exclusive();
    let files = env_count("PS_SCAN_BENCH_FILES", 2_000, 200);
    // 50 distinct 12 MP camera JPEGs, hard-linked to `files` paths: every path is analyzed in full while the
    // page cache holds only the distinct contents.
    let distinct = distinct_12mp();
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("tmp");
    let root = tmp.path().join("12mp");
    link_tree(&distinct, &root, files);
    warm(&distinct);
    let e = env_with(ScanOptions {
        device_class: Some(std::sync::Arc::new(|_: &Path| {
            ps_model::DeviceClass::SolidState
        })),
        // Every path is decoded: this budget is the analysis, not the reuse of ADR-0144.
        reuse_identical: false,
        ..ScanOptions::default()
    });
    let id = e.add(&root);
    let t = Instant::now();
    let summary = e.scan(&[id]);
    let wall = t.elapsed();
    completed(&summary);
    assert_eq!(summary.stages.thumbed as usize, files, "{summary:?}");
    let ms_per_file = wall.as_secs_f64() * 1e3 / files as f64;
    println!(
        "analyzed {files} 12 MP JPEGs in {:.2} s = {:.1} files/s on {} CPU workers",
        wall.as_secs_f64(),
        files as f64 / wall.as_secs_f64(),
        ps_scan::default_cpu_threads()
    );
    budget("scan-analysis-12mp", ms_per_file, "ms", 6.67);
}

#[test]
fn scenario_incremental_rescan_no_change_rescan_under_4_s() {
    let _cores = exclusive();
    let files = env_count("PS_SCAN_RESCAN_FILES", 100_000, 10_000);
    let root = cached(&format!("ps-scan-bench-tree-{files}"), |d| {
        // 100 files per folder, small non-media files (skipped after a probe on the first scan).
        for i in 0..files {
            let dir = d.join(format!("{:03}/{:02}", i / 10_000, (i / 100) % 100));
            if i % 100 == 0 {
                std::fs::create_dir_all(&dir).expect("mkdir");
            }
            ps_fixtures::scratch::write(dir.join(format!("f{i:06}.txt")), format!("file {i}\n"))
                .expect("write");
        }
    });
    let e = env();
    let id = e.add(&root);
    let first = e.scan(&[id]);
    completed(&first);
    assert_eq!(first.stages.total() as usize, files, "{first:?}"); // the marker sits beside the tree
    warm(&root);
    let mut times = Vec::new();
    for _ in 0..3 {
        e.instr.reset();
        let t = Instant::now();
        let s = e.scan(&[id]);
        times.push(t.elapsed());
        completed(&s);
        assert_eq!(s.diff.unchanged as usize, files);
        assert_eq!(e.instr.open_count(), 0, "nothing read");
    }
    println!("no-change rescans of {files} files: {times:?}");
    times.sort();
    let median = times[times.len() / 2];
    // Budget for 100,000 files; smaller (debug) trees are scaled up linearly.
    let scaled = median.as_secs_f64() * 100_000.0 / files as f64;
    budget("rescan-nochange-100k", scaled, "s", 4.0);
}

#[test]
fn scenario_scan_control_control_latency_within_budget() {
    let _cores = exclusive();
    let trials = env_count("PS_SCAN_LATENCY_TRIALS", 20, 20);
    let lat = control_latencies(trials, false);
    println!("control latencies: {lat:?}");
    // On stderr too: `cargo xtask bench` shows a test's stderr and keeps its stdout for the measure lines.
    eprintln!("    control latencies (even trials cancel, odd trials pause): {lat:?}");
    // The Linux runner measured a p95 of 44 to 59 ms where the parent commit measured 21 ms, only with identical
    // copies reused (ADR-0144). The cause was a PNG decode that no pause or cancel reached (ADR-0153): the corpus'
    // second drive holds 2 to 4 megapixel PNGs among byte copies of the first, and with the copies costing nothing
    // the scan spends its time there in those decodes, so a pause at that file count lands in one (docs/performance.md,
    // "Control latency"). The release run on CI Linux still measures the scan with identical files decoded again,
    // as the control, on stderr and outside the budget.
    if cfg!(target_os = "linux") && !cfg!(debug_assertions) && std::env::var_os("CI").is_some() {
        let opts = ScanOptions {
            reuse_identical: false,
            ..ScanOptions::default()
        };
        let lat = control_latencies_with(10, false, &opts);
        eprintln!(
            "    control latencies, identical files decoded again: p95 {:?} of {lat:?}",
            p95_of(lat.clone())
        );
    }
    let p95 = p95_of(lat);
    budget("control-latency-p95", p95.as_secs_f64() * 1e3, "ms", 250.0);
}

/// The same cancel and pause latencies while two threads keep reading the catalog, as the gallery does: the log
/// checkpoint at the end of a run (ADR-0122) must not make a reader hold up the final status. Not a recorded budget;
/// it must stay within the same 250 ms. A wall-clock assertion: it runs alone in the timing pass (ADR-0075).
///
/// Its misses on macOS runners (p95 273-299 ms, every slow trial a cancel) were not the checkpoint: the catalog
/// finished its writes in under a millisecond. A cancel waited out a chain of timed polls (the lane dispatcher's 20 ms
/// send, the pipeline's 50 ms sampling sleep) that macOS ends 30-100 ms late on a loaded 3-core runner, with or
/// without readers. A pause or cancel now wakes those waits ([`ps_scan::Control::interrupted`]).
#[test]
#[ignore = "timing"]
fn control_latency_with_concurrent_readers_stays_within_budget() {
    let _cores = exclusive();
    let trials = env_count("PS_SCAN_LATENCY_TRIALS", 20, 20);
    let lat = control_latencies(trials, true);
    println!("control latencies with readers: {lat:?}");
    let p95 = p95_of(lat);
    println!(
        "control-latency-p95 with readers = {:.3} ms",
        p95.as_secs_f64() * 1e3
    );
    assert!(p95 < Duration::from_millis(250), "{p95:?}");
}

fn p95_of(mut lat: Vec<Duration>) -> Duration {
    lat.sort();
    lat[((lat.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)]
}

/// Cancel (even trials) or pause (odd trials) a scan at a random moment of its analysis, `trials` times; the time
/// until the scanner is idle. With `readers`, two threads read the catalog throughout.
fn control_latencies(trials: usize, readers: bool) -> Vec<Duration> {
    control_latencies_with(trials, readers, &ScanOptions::default())
}

fn control_latencies_with(trials: usize, readers: bool, opts: &ScanOptions) -> Vec<Duration> {
    let roots: Vec<PathBuf> = {
        let c = corpus();
        c.truth.drives.iter().map(|d| c.root.join(d)).collect()
    };
    let mut lat = Vec::new();
    let mut seed = 0x5EEDu64;
    for trial in 0..trials {
        let e = env_with(opts.clone());
        for r in &roots {
            e.add(r);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let mut readers_running = Vec::new();
        if readers {
            for _ in 0..2 {
                let (rd, stop) = (e.s().catalog().readers(), stop.clone());
                readers_running.push(std::thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        let _ = rd.sources();
                        let _ = rd.runs();
                    }
                }));
            }
        }
        e.s().start_scan(&[]).expect("start");
        // A random moment during the analysis phase.
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let target = 0.05 + (seed >> 33) as f64 / (1u64 << 31) as f64 * 0.8;
        wait_snapshot(e.s(), Duration::from_secs(120), "progress", |s| {
            s.to_process > 0 && s.processed as f64 >= target * s.to_process as f64
                || s.status != RunStatus::Running
        });
        let pause = trial % 2 == 1;
        let t = Instant::now();
        let d = if pause {
            // Pause: until every reader and worker is idle.
            let before = e.s().catalog().writer().stats();
            e.s().pause().expect("pause");
            let (call, after) = (t.elapsed(), e.s().catalog().writer().stats());
            // What the call itself waited for: the flush of the rows that were queued (under 1.5 ms on a runner).
            eprintln!(
                "    trial {trial}: pause returned after {call:?}, having flushed {} rows",
                after.rows_committed - before.rows_committed
            );
            wait_snapshot(e.s(), Duration::from_secs(10), "idle", |s| {
                s.active_workers == 0
            });
            let d = t.elapsed();
            e.s().cancel().expect("cancel");
            e.s().wait();
            d
        } else {
            e.s().cancel().expect("cancel");
            e.s().wait();
            t.elapsed()
        };
        lat.push(d);
        stop.store(true, Ordering::SeqCst);
        for h in readers_running {
            h.join().expect("reader");
        }
        let snap = e.s().snapshot().expect("snapshot");
        assert_eq!(snap.active_workers, 0);
        assert!(
            e.files(e.s().sources().expect("s")[0].id)
                .values()
                .all(|f| f.stage != Stage::Analyzed || f.identity.is_some())
        );
    }
    lat
}

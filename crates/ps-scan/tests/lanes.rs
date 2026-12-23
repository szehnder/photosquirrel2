//! Adaptive I/O lanes and bounded memory (scanning tasks 3.4, 3.5).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use ps_model::{DeviceClass, Stage};
use ps_scan::ScanOptions;
use ps_scan::lane::{LaneController, SimulatedDevice, Window, simulate};

#[test]
fn scenario_scanning_lane_starts_by_device_class() {
    let _cores = shared();
    let c = corpus();
    let e = env_with(ScanOptions {
        // drive-a is "detected" as an SSD, drive-c as unknown.
        device_class: Some(Arc::new(|p: &Path| {
            if p.ends_with("drive-a") {
                DeviceClass::SolidState
            } else {
                DeviceClass::Unknown
            }
        })),
        // Two devices: the corpus folders are on one volume, which would be one lane (ADR-0147).
        lane_volume: Some(Arc::new(|_: &Path| None)),
        read_delay: Some(Duration::from_millis(20)),
        ..ScanOptions::default()
    });
    let a = e.add(&c.root.join("drive-a"));
    let b = e.add(&c.root.join("drive-c"));
    e.s().start_scan(&[]).expect("start");
    let snap = wait_snapshot(e.s(), Duration::from_secs(60), "lanes started", |s| {
        s.sources.iter().all(|p| p.readers > 0)
    });
    let readers = |id| {
        snap.sources
            .iter()
            .find(|p| p.source == id)
            .expect("source")
            .readers
    };
    assert_eq!(readers(a), 8, "solid-state lane");
    assert_eq!(readers(b), 2, "unknown-device lane");
    let devices: Vec<_> = snap.sources.iter().map(|p| p.device).collect();
    assert_eq!(devices, vec![DeviceClass::SolidState, DeviceClass::Unknown]);
    e.s().cancel().expect("cancel");
    e.s().wait();
}

/// Throughput rises linearly up to 6 readers and is flat after; per-chunk latency is constant until the
/// device saturates and then grows with the queue.
struct RisesToSix;

impl SimulatedDevice for RisesToSix {
    fn window(&self, readers: usize) -> Window {
        let effective = readers.min(6) as f64;
        Window {
            bytes_per_s: effective * 100e6,
            p90_latency: Duration::from_secs_f64(0.004 * readers as f64 / effective),
        }
    }
}

#[test]
fn scenario_scanning_lane_grows_while_throughput_improves() {
    let mut c = LaneController::new(DeviceClass::Unknown.initial_readers());
    let trace = simulate(&RisesToSix, &mut c, 80);
    println!("readers per window: {trace:?}");
    assert!(
        trace[..12].contains(&6),
        "reaches the knee quickly: {trace:?}"
    );
    let settled = &trace[20..];
    assert!(
        settled.iter().all(|r| (5..=7).contains(r)),
        "settles between 5 and 7 readers: {settled:?}"
    );
}

/// A spinning disk: two readers keep it streaming; more make it seek, halving throughput while per-chunk
/// latency more than doubles.
struct Rotational;

impl SimulatedDevice for Rotational {
    fn window(&self, readers: usize) -> Window {
        let t = 120e6;
        let thr = if readers <= 2 {
            t * readers as f64 / 2.0
        } else {
            t / 2.0
        };
        let chunk = 1_048_576.0;
        Window {
            bytes_per_s: thr,
            p90_latency: Duration::from_secs_f64(readers as f64 * chunk / thr),
        }
    }
}

#[test]
fn scenario_scanning_lane_shrinks_on_latency_rise() {
    let mut c = LaneController::new(4);
    let trace = simulate(&Rotational, &mut c, 80);
    println!("readers per window: {trace:?}");
    let first = trace.iter().position(|r| *r <= 2).expect("shrinks");
    assert!(first < 15, "shrinks to 2 within 15 windows: {trace:?}");
    let settled = &trace[first..];
    let at_most_two = settled.iter().filter(|r| **r <= 2).count();
    assert!(
        at_most_two * 10 >= settled.len() * 8,
        "stays at <= 2 readers (brief probes aside): {settled:?}"
    );
    assert!(settled.iter().all(|r| *r <= 3), "{settled:?}");
    assert!(*trace.last().expect("last") <= 2 || trace[trace.len() - 2] <= 2);
}

/// Camera JPEGs padded (sparsely) to `size` bytes: full reads of `size` bytes, cheap to decode.
fn padded_jpegs(dir: &Path, n: usize, size: u64, seed: u64) {
    std::fs::create_dir_all(dir).expect("mkdir");
    for i in 0..n {
        let jpeg = ps_fixtures::media::jpeg_with_exif(
            640,
            480,
            seed * 1000 + i as u64,
            85,
            &ps_fixtures::media::ExifSpec::canon_5d(),
        );
        let p = dir.join(format!("p{i:03}.jpg"));
        ps_fixtures::scratch::write(&p, &jpeg).expect("write");
        ps_fixtures::scratch::pad(&p, size).expect("pad");
    }
}

#[test]
fn scenario_scanning_memory_cap_respected() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let size = 40 * 1024 * 1024;
    let e = env_with(ScanOptions {
        device_class: Some(Arc::new(|_: &Path| DeviceClass::SolidState)),
        // Three lanes: the folders are on one volume, which would be one lane (ADR-0147).
        lane_volume: Some(Arc::new(|_: &Path| None)),
        // Slow consumers so buffers pile up against the caps.
        cpu_threads: 1,
        ..ScanOptions::default()
    });
    let mut ids = Vec::new();
    for lane in 0..3u64 {
        let root = tmp.path().join(format!("lane-{lane}"));
        padded_jpegs(&root, 16, size, lane);
        ids.push(e.add(&root));
    }
    let summary = e.scan(&ids);
    completed(&summary);
    let (peak, per_reader) = e.s().buffer_peaks().expect("peaks");
    println!("peak in-flight {peak} bytes, peak {per_reader} buffers per reader");
    assert!(
        peak <= 512 * 1024 * 1024,
        "in-flight bytes {peak} exceed 512 MB"
    );
    assert!(per_reader <= 2, "{per_reader} buffers for one reader");
    assert!(
        peak >= 8 * size,
        "the cap was actually under pressure ({peak} bytes peak)"
    );
    for id in ids {
        assert!(e.files(id).values().all(|f| f.stage == Stage::Thumbed));
    }
}

/// n small camera JPEGs in dir.
fn jpegs(dir: &Path, n: usize, seed: u64) {
    std::fs::create_dir_all(dir).expect("mkdir");
    for i in 0..n {
        let jpeg = ps_fixtures::media::jpeg_with_exif(
            320,
            240,
            seed * 1000 + i as u64,
            85,
            &ps_fixtures::media::ExifSpec::canon_5d(),
        );
        ps_fixtures::scratch::write(dir.join(format!("p{i:03}.jpg")), &jpeg).expect("write");
    }
}

#[test]
fn scenario_scanning_sources_on_one_volume_share_a_lane() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
    jpegs(&one, 24, 1);
    jpegs(&two, 24, 2);
    let e = env_with(ScanOptions {
        device_class: Some(Arc::new(|_: &Path| DeviceClass::Unknown)),
        // Both folders are on the volume "VOL-1".
        lane_volume: Some(Arc::new(|_: &Path| Some("VOL-1".to_owned()))),
        read_delay: Some(Duration::from_millis(10)),
        // The controller may not grow the lane during the test: what is counted is the lane's 2 readers.
        max_readers: 2,
        ..ScanOptions::default()
    });
    let a = e.add(&one);
    let b = e.add(&two);
    e.instr.reset();
    e.s().start_scan(&[]).expect("start");
    let (mut seen_a, mut seen_b, mut both, mut most) = (false, false, false, 0);
    wait_snapshot(e.s(), Duration::from_secs(120), "both sources read", |s| {
        let readers = |id| {
            s.sources
                .iter()
                .find(|p| p.source == id)
                .map_or(0, |p| p.readers)
        };
        let (ra, rb) = (readers(a), readers(b));
        seen_a |= ra > 0;
        seen_b |= rb > 0;
        both |= ra > 0 && rb > 0;
        most = most.max(ra + rb);
        s.sources
            .iter()
            .all(|p| p.to_process > 0 && p.processed == p.to_process)
    });
    let summary = e.s().wait().expect("summary");
    completed(&summary);
    assert!(
        seen_a && seen_b,
        "each source reported the lane's readers (a {seen_a}, b {seen_b})"
    );
    assert!(!both, "the sources never report readers at the same time");
    assert_eq!(most, 2, "one lane of 2 readers");
    assert!(
        e.instr.peak_open() <= 2,
        "{} files were open at once on one volume",
        e.instr.peak_open()
    );
    // The second source's files are read after the first's (the readers may overlap by the file in hand).
    let (root_a, root_b) = (e.root(a), e.root(b));
    let opens: Vec<_> = e
        .instr
        .opens()
        .into_iter()
        .filter(|o| o.path.extension().is_some_and(|x| x == "jpg"))
        .collect();
    let first_b = opens
        .iter()
        .position(|o| o.path.starts_with(&root_b))
        .expect("the second source was read");
    let a_after = opens[first_b..]
        .iter()
        .filter(|o| o.path.starts_with(&root_a))
        .count();
    assert!(
        a_after <= 2,
        "{a_after} files of the first source read after the second began"
    );
    assert!(
        opens[..first_b]
            .iter()
            .filter(|o| o.path.starts_with(&root_a))
            .count()
            >= 22
    );
    for id in [a, b] {
        let files = e.files(id);
        assert_eq!(files.len(), 24);
        assert!(files.values().all(|f| f.stage == Stage::Thumbed));
    }
}

#[test]
fn scenario_scanning_sources_without_a_volume_identity_keep_their_own_lanes() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
    jpegs(&one, 24, 3);
    jpegs(&two, 24, 4);
    let e = env_with(ScanOptions {
        device_class: Some(Arc::new(|_: &Path| DeviceClass::Unknown)),
        // Two shares that give no volume identity.
        lane_volume: Some(Arc::new(|_: &Path| None)),
        read_delay: Some(Duration::from_millis(20)),
        max_readers: 2,
        ..ScanOptions::default()
    });
    let a = e.add(&one);
    let b = e.add(&two);
    e.s().start_scan(&[]).expect("start");
    let snap = wait_snapshot(e.s(), Duration::from_secs(60), "both lanes reading", |s| {
        s.sources.iter().all(|p| p.readers > 0)
    });
    assert_eq!(
        snap.sources.iter().map(|p| p.readers).collect::<Vec<_>>(),
        vec![2, 2]
    );
    let summary = e.s().wait().expect("summary");
    completed(&summary);
    for id in [a, b] {
        assert!(e.files(id).values().all(|f| f.stage == Stage::Thumbed));
    }
}

#[test]
fn scenario_scanning_lost_source_does_not_stop_its_lane() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
    jpegs(&one, 60, 5);
    jpegs(&two, 20, 6);
    let e = env_with(ScanOptions {
        device_class: Some(Arc::new(|_: &Path| DeviceClass::Unknown)),
        lane_volume: Some(Arc::new(|_: &Path| Some("VOL-1".to_owned()))),
        read_delay: Some(Duration::from_millis(15)),
        // Windows cannot rename a folder while a file under it is open: one reader leaves moments between files.
        max_readers: if cfg!(windows) { 1 } else { 2 },
        ..ScanOptions::default()
    });
    let a = e.add(&one);
    let b = e.add(&two);
    e.s().start_scan(&[]).expect("start");
    wait_snapshot(
        e.s(),
        Duration::from_secs(120),
        "the first source under way",
        |s| s.sources.iter().any(|p| p.source == a && p.processed >= 5),
    );
    // The first source's folder goes away while its files are read.
    let away = tmp.path().join("unplugged");
    let t = std::time::Instant::now();
    loop {
        match ps_fixtures::scratch::rename(&one, &away) {
            Ok(()) => break,
            Err(err)
                if err.kind() == std::io::ErrorKind::PermissionDenied
                    && t.elapsed() < Duration::from_secs(60) =>
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(err) => panic!("unplug: {err}"),
        }
    }
    let summary = e.s().wait().expect("summary");
    completed(&summary);
    assert_eq!(summary.incomplete_sources, vec![a], "{summary:#?}");
    let src = e.s().sources().expect("sources");
    assert_eq!(
        src.iter().find(|s| s.id == a).expect("a").status,
        ps_model::SourceStatus::Offline
    );
    assert!(
        e.files(a).values().any(|f| !f.stage.is_terminal()),
        "the lost source is unfinished"
    );
    // The lane went on with the volume's other source.
    let fb = e.files(b);
    assert_eq!(fb.len(), 20);
    assert!(
        fb.values().all(|f| f.stage == Stage::Thumbed),
        "the second source completes"
    );
}

//! `sources` scenarios (scanning tasks 2.1-2.6): add, fingerprint, relative paths, offline + re-link,
//! overlap folding, removal. Sources are only ever read.

mod common;

use std::path::Path;

use common::*;
use ps_model::{SourceStatus, Stage};
use ps_scan::{Confirmation, ScanError};

/// A small writable copy of part of a drive: `<tmp>/<name>/{Backup 2015, Backup 2016}` from drive-b.
fn small_drive(tmp: &Path, name: &str) -> std::path::PathBuf {
    let c = corpus();
    let root = tmp.join(name);
    for sub in ["Backup 2015", "Backup 2016"] {
        copy_tree(&c.root.join("drive-b").join(sub), &root.join(sub));
    }
    root
}

#[test]
fn scenario_sources_add_a_source() {
    let c = corpus();
    let e = env();
    let root = c.root.join("drive-a");
    let added = e.s().add_source(&root).expect("add");
    assert!(added.folded.is_empty());
    let list = e.s().sources().expect("sources");
    assert_eq!(list.len(), 1);
    let s = &list[0];
    assert_eq!(
        s.root,
        ps_model::path::simplify_canonical(std::fs::canonicalize(&root).expect("canonical"))
    );
    assert_eq!(s.status, SourceStatus::Online);
    // Listed at once; the size and fingerprint wait for the first scan (ADR-0121).
    assert_eq!(s.total_bytes, None);
    assert_eq!(s.fingerprint_samples, 0);
    assert_eq!(e.instr.open_count(), 0, "adding opens no file");
    completed(&e.scan(&[s.id]));
    let s = &e.s().sources().expect("sources")[0];
    let total: u64 = truth_under(c, "drive-a").map(|(_, f)| f.size).sum();
    assert_eq!(s.total_bytes, Some(total));
    assert!(
        s.fingerprint_samples > 0 && s.fingerprint_samples <= 64,
        "{} samples",
        s.fingerprint_samples
    );
    // The fingerprint came from the scan's own reads: no file was opened twice for it.
    let mut opens = std::collections::HashMap::new();
    for o in e.instr.opens() {
        *opens.entry(o.path).or_insert(0u32) += 1;
    }
    assert!(
        opens.values().all(|n| *n == 1),
        "a file opened twice: {:?}",
        opens.iter().find(|(_, n)| **n > 1)
    );
    // A rescan of the measured source records nothing again.
    let before = s.clone();
    completed(&e.scan(&[s.id]));
    // (Only the time the source was last seen moves, ADR-0139.)
    let after = ps_scan::SourceInfo {
        last_seen_ms: before.last_seen_ms,
        ..e.s().sources().expect("sources")[0].clone()
    };
    assert_eq!(after, before);
}

/// A tree of `files` small files spread over `a/`, `a/b/c/d/` and `x/`, plus, when `deep`, folders below the
/// export-library search's 4 levels (`a/b/c/d/e/f/`).
fn counted_tree(root: &Path, files: usize, deep: bool) {
    let dirs: Vec<&str> = if deep {
        vec!["a", "a/b/c/d", "x", "a/b/c/d/e/f"]
    } else {
        vec!["a", "a/b/c/d", "x"]
    };
    for d in &dirs {
        std::fs::create_dir_all(root.join(d)).expect("mkdir");
    }
    for i in 0..files {
        let d = dirs[i % dirs.len()];
        ps_fixtures::scratch::write(root.join(d).join(format!("f{i:05}.bin")), b"not a photo")
            .expect("write");
    }
}

#[test]
fn scenario_sources_adding_reads_no_file_whatever_the_tree_size() {
    let tmp = tempfile::tempdir().expect("tmp");
    let small = tmp.path().join("small");
    let large = tmp.path().join("large");
    counted_tree(&small, 6, false);
    counted_tree(&large, 3_000, true);
    let e = env();
    let mut costs = Vec::new();
    for root in [&small, &large] {
        e.instr.reset();
        e.add(root);
        costs.push((
            e.instr.open_count(),
            e.instr.total_bytes(),
            e.instr.entry_stat_count(),
            e.instr.stat_count(),
            e.instr.read_dirs(),
        ));
    }
    println!("add costs (opens, bytes, entry stats, stats, listings): {costs:?}");
    for (opens, bytes, entry_stats, _, _) in &costs {
        assert_eq!(*opens, 0, "adding opens no file");
        assert_eq!(*bytes, 0, "adding reads no byte");
        assert_eq!(*entry_stats, 0, "adding stats no file entry");
    }
    assert_eq!(costs[0].3, costs[1].3, "the same metadata calls");
    assert_eq!(costs[0].4, costs[1].4, "the same folder listings");
    for s in e.s().sources().expect("sources") {
        assert_eq!(s.total_bytes, None);
    }
}

#[test]
fn scenario_sources_interrupted_first_scan_records_the_fingerprint_later() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env_with(ps_scan::ScanOptions {
        read_delay: Some(std::time::Duration::from_millis(20)),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    let run = e.s().start_scan(&[id]).expect("start");
    wait_snapshot(
        e.s(),
        std::time::Duration::from_secs(120),
        "some files done",
        |s| s.processed >= 3,
    );
    e.s().cancel().expect("cancel");
    assert_eq!(
        e.s().wait().expect("summary").status,
        ps_model::RunStatus::Cancelled
    );
    let s = &e.s().sources().expect("sources")[0];
    assert_eq!(s.total_bytes, None, "a cancelled run records no size");
    assert_eq!(s.fingerprint_samples, 0, "nor a fingerprint");
    e.s().resume_run(run).expect("resume");
    completed(&e.s().wait().expect("summary"));
    let s = &e.s().sources().expect("sources")[0];
    let total: u64 = snapshot_tree(&root)
        .values()
        .filter(|f| !f.dir)
        .map(|f| f.size)
        .sum();
    assert_eq!(s.total_bytes, Some(total));
    assert!(s.fingerprint_samples > 0 && s.fingerprint_samples <= 64);
}

#[test]
fn scenario_sources_never_scanned_source_relinked() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    let moved = tmp.path().join("drive-moved");
    ps_fixtures::scratch::rename(&root, &moved).expect("move drive");
    e.s().refresh_sources().expect("refresh");
    e.instr.reset();
    let s = e.s().relink_source(id, &moved).expect("relink");
    assert_eq!(s.status, SourceStatus::Online);
    assert_eq!(e.instr.open_count(), 0, "nothing to check, nothing read");
    completed(&e.scan(&[id]));
    let s = &e.s().sources().expect("sources")[0];
    assert!(s.fingerprint_samples > 0, "its first scan records it");
}

#[test]
fn scenario_sources_relink_after_an_interrupted_first_scan() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env_with(ps_scan::ScanOptions {
        read_delay: Some(std::time::Duration::from_millis(20)),
        // One reader, whatever disk the test runs on (macOS and Windows report solid state since ADR-0139, and a
        // dozen files read eight at a time are done before the cancel).
        device_class: Some(std::sync::Arc::new(|_: &Path| {
            ps_model::DeviceClass::Rotational
        })),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    e.s().start_scan(&[id]).expect("start");
    wait_snapshot(
        e.s(),
        std::time::Duration::from_secs(120),
        "some files identified",
        |s| s.stages.thumbed >= 3,
    );
    e.s().cancel().expect("cancel");
    e.s().wait();
    assert_eq!(e.s().sources().expect("sources")[0].fingerprint_samples, 0);
    let moved = tmp.path().join("drive-moved");
    ps_fixtures::scratch::rename(&root, &moved).expect("move drive");
    e.s().refresh_sources().expect("refresh");
    let err = e
        .s()
        .relink_source(id, &corpus().root.join("drive-c"))
        .expect_err("wrong drive");
    assert!(
        matches!(err, ScanError::FingerprintMismatch { mismatched, .. } if mismatched > 0),
        "{err:?}"
    );
    assert_eq!(
        e.s().sources().expect("sources")[0].status,
        SourceStatus::Offline
    );
    let s = e.s().relink_source(id, &moved).expect("relink");
    assert_eq!(s.status, SourceStatus::Online);
}

#[test]
fn scenario_sources_source_empty_at_its_first_scan_records_the_fingerprint_later() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("drive");
    std::fs::create_dir_all(&root).expect("mkdir");
    let mut e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    let s = &e.s().sources().expect("sources")[0];
    assert_eq!(s.total_bytes, Some(0), "the size is recorded");
    assert_eq!(
        s.fingerprint_samples, 0,
        "no sample: the fingerprint stays unset"
    );
    // A catalog written before this fix stored an empty fingerprint: it heals the same way.
    let dir = e.dir.clone();
    e.close();
    rusqlite::Connection::open(dir.join(ps_catalog::CATALOG_FILE))
        .expect("catalog")
        .execute("UPDATE source SET fingerprint = X'' WHERE id = ?1", [id.0])
        .expect("store an empty fingerprint");
    e.reopen(ps_scan::ScanOptions::default());
    // Photos arrive; the next completed scan records the fingerprint.
    for sub in ["Backup 2015", "Backup 2016"] {
        copy_tree(&corpus().root.join("drive-b").join(sub), &root.join(sub));
    }
    completed(&e.scan(&[id]));
    let s = &e.s().sources().expect("sources")[0];
    assert!(
        s.fingerprint_samples > 0 && s.fingerprint_samples <= 64,
        "{} samples",
        s.fingerprint_samples
    );
    let moved = tmp.path().join("drive-moved");
    ps_fixtures::scratch::rename(&root, &moved).expect("move drive");
    e.s().refresh_sources().expect("refresh");
    let err = e
        .s()
        .relink_source(id, &corpus().root.join("drive-c"))
        .expect_err("wrong drive");
    assert!(
        matches!(err, ScanError::FingerprintMismatch { mismatched, .. } if mismatched > 0),
        "{err:?}"
    );
    let s = e.s().relink_source(id, &moved).expect("relink");
    assert_eq!(s.status, SourceStatus::Online);
}

#[test]
fn scenario_sources_missing_folder_rejected() {
    let e = env();
    let tmp = tempfile::tempdir().expect("tmp");
    let missing = tmp.path().join("no such folder");
    let err = e.s().add_source(&missing).expect_err("must fail");
    assert!(matches!(err, ScanError::SourceMissing(_)), "{err:?}");
    assert!(
        err.to_string().contains(&missing.display().to_string()),
        "the error names the path: {err}"
    );
    assert!(e.s().sources().expect("sources").is_empty());
}

#[test]
fn scenario_sources_adding_writes_nothing_to_source() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let before = snapshot_tree(&root);
    let e = env();
    let id = e.add(&root);
    assert_eq!(snapshot_tree(&root), before, "adding and fingerprinting");
    // Re-linking and removing read only as well.
    let moved = tmp.path().join("drive-moved");
    ps_fixtures::scratch::rename(&root, &moved).expect("move drive");
    e.s().refresh_sources().expect("refresh");
    let before_moved = snapshot_tree(&moved);
    e.s().relink_source(id, &moved).expect("relink");
    e.s()
        .remove_source(id, Confirmation::Confirmed)
        .expect("remove");
    assert_eq!(
        snapshot_tree(&moved),
        before_moved,
        "re-linking and removing"
    );
    assert!(e.instr.opens().iter().all(|o| !o.access.writes()));
}

#[test]
fn scenario_sources_paths_are_relative() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("mnt/usb1/Photos");
    std::fs::create_dir_all(root.join("2010")).expect("mkdir");
    let jpeg = ps_fixtures::media::jpeg_with_exif(
        640,
        480,
        1,
        90,
        &ps_fixtures::media::ExifSpec::canon_5d(),
    );
    ps_fixtures::scratch::write(root.join("2010/a.jpg"), &jpeg).expect("write");
    let e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    let files = e.files(id);
    assert_eq!(files.keys().collect::<Vec<_>>(), vec!["2010/a.jpg"]);
    let f = &files["2010/a.jpg"];
    assert_eq!(f.key.source, id);
    assert_eq!(f.key.path.as_bytes(), b"2010/a.jpg");
    assert_eq!(f.stage, Stage::Thumbed);
}

#[test]
fn scenario_sources_remounted_drive_relinked() {
    let tmp = tempfile::tempdir().expect("tmp");
    std::fs::create_dir_all(tmp.path().join("usb1")).expect("mkdir");
    let root = small_drive(&tmp.path().join("usb1"), "Photos");
    let e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    let before = e.files(id);
    // The drive comes back at another mount point.
    ps_fixtures::scratch::rename(tmp.path().join("usb1"), tmp.path().join("usb2"))
        .expect("remount");
    let list = e.s().refresh_sources().expect("refresh");
    assert_eq!(list[0].status, SourceStatus::Offline);
    let new_root = tmp.path().join("usb2/Photos");
    let s = e.s().relink_source(id, &new_root).expect("relink");
    assert_eq!(s.id, id);
    assert_eq!(s.status, SourceStatus::Online);
    assert_eq!(
        s.root,
        ps_model::path::simplify_canonical(std::fs::canonicalize(&new_root).expect("canonical"))
    );
    e.instr.reset();
    let summary = e.scan(&[id]);
    completed(&summary);
    assert_eq!(summary.diff.new, 0, "{:?}", summary.diff);
    assert_eq!(summary.diff.changed, 0, "{:?}", summary.diff);
    assert_eq!(summary.diff.unchanged as usize, before.len());
    assert_eq!(e.instr.total_bytes(), 0, "nothing re-read");
    let after = e.files(id);
    for (rel, f) in &before {
        assert_eq!(after[rel].id, f.id, "{rel} keeps its history");
        assert_eq!(normalized(&after[rel]), normalized(f));
    }
}

#[test]
fn scenario_sources_wrong_drive_rejected() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    ps_fixtures::scratch::rename(&root, tmp.path().join("unplugged")).expect("unplug");
    e.s().refresh_sources().expect("refresh");
    // Another drive entirely.
    let other = corpus().root.join("drive-c");
    let err = e.s().relink_source(id, &other).expect_err("wrong drive");
    match &err {
        ScanError::FingerprintMismatch {
            mismatched,
            samples,
            ..
        } => {
            assert!(*mismatched > 0 && *mismatched <= *samples, "{err}");
        }
        other => panic!("expected a fingerprint mismatch, got {other:?}"),
    }
    assert!(err.to_string().contains("do not match"), "{err}");
    let s = &e.s().sources().expect("sources")[0];
    assert_eq!(s.status, SourceStatus::Offline);
    assert_eq!(
        s.root,
        ps_model::path::simplify_canonical(std::fs::canonicalize(tmp.path()).expect("c"))
            .join("drive")
    );
}

#[test]
fn scenario_sources_unplugged_source_is_offline() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    let before = e.files(id);
    ps_fixtures::scratch::rename(&root, tmp.path().join("elsewhere")).expect("unplug");
    let list = e.s().refresh_sources().expect("refresh");
    assert_eq!(list[0].status, SourceStatus::Offline);
    let after = e.files(id);
    assert_eq!(after.len(), before.len(), "files are still listed");
    let mut thumbs = 0;
    for f in after.values() {
        assert!(f.missing_since_ms.is_none(), "offline is not missing");
        if f.stage == Stage::Thumbed {
            let t = e
                .s()
                .thumbs()
                .get(&f.identity.expect("identity"))
                .expect("get");
            assert!(t.is_some(), "thumbnail still available");
            thumbs += 1;
        }
    }
    assert!(thumbs > 0);
    // A scan of the offline source does not mark its files missing.
    let summary = e.scan(&[id]);
    assert_eq!(summary.incomplete_sources, vec![id]);
    assert!(e.files(id).values().all(|f| f.missing_since_ms.is_none()));
}

#[test]
fn scenario_sources_inner_source_folded_into_outer() {
    let tmp = tempfile::tempdir().expect("tmp");
    let outer = small_drive(tmp.path(), "drive-b");
    let inner = outer.join("Backup 2015");
    let e = env();
    let inner_id = e.add(&inner);
    completed(&e.scan(&[inner_id]));
    let inner_files = e.files(inner_id);
    assert!(!inner_files.is_empty());

    let added = e.s().add_source(&outer).expect("add outer");
    assert_eq!(added.folded, vec![inner_id]);
    let list = e.s().sources().expect("sources");
    assert_eq!(list.len(), 1, "one source remains");
    let outer_id = list[0].id;
    let folded = e.files(outer_id);
    assert_eq!(folded.len(), inner_files.len());
    for (rel, f) in &inner_files {
        let g = &folded[&format!("Backup 2015/{rel}")];
        assert_eq!(g.id, f.id, "{rel} keeps its id");
        assert_eq!(
            normalized(g),
            normalized(f),
            "{rel} keeps stage and results"
        );
    }
    // Scanning the outer source analyzes the rest and leaves the folded files alone.
    e.instr.reset();
    let summary = e.scan(&[outer_id]);
    completed(&summary);
    assert_eq!(summary.diff.unchanged as usize, inner_files.len());
    let after = e.files(outer_id);
    let bytes = e.instr.bytes_per_file();
    let outer_root = e.root(outer_id);
    assert!(
        !bytes.is_empty() && bytes.keys().all(|p| p.starts_with(&outer_root)),
        "the rest of the outer source was read, under its stored root"
    );
    for (rel, f) in &inner_files {
        let key = format!("Backup 2015/{rel}");
        assert_eq!(after[&key].id, f.id);
        assert!(
            !bytes.contains_key(&outer_root.join(&key)),
            "{key} not re-read"
        );
    }
    assert_eq!(
        after.len(),
        after
            .keys()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );
    assert!(after.values().all(|f| f.stage.is_terminal()));
}

#[test]
fn scenario_sources_inner_of_existing_reported() {
    let c = corpus();
    let e = env();
    let outer = e.add(&c.root.join("drive-b"));
    let err = e
        .s()
        .add_source(&c.root.join("drive-b/Backup 2015"))
        .expect_err("covered");
    match &err {
        ScanError::AlreadyCovered { by, .. } => assert_eq!(*by, outer),
        other => panic!("expected AlreadyCovered, got {other:?}"),
    }
    assert!(err.to_string().contains("already covered by"), "{err}");
    assert!(err.to_string().contains("drive-b"), "{err}");
    assert_eq!(e.s().sources().expect("sources").len(), 1);
}

#[test]
fn scenario_sources_remove_keeps_files_on_disk() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    completed(&e.scan(&[id]));
    let before = snapshot_tree(&root);
    assert!(matches!(
        e.s().remove_source(id, Confirmation::NotConfirmed),
        Err(ScanError::NotConfirmed)
    ));
    assert_eq!(e.s().sources().expect("sources").len(), 1);
    e.s()
        .remove_source(id, Confirmation::Confirmed)
        .expect("remove");
    assert!(e.s().sources().expect("sources").is_empty());
    assert!(e.files(id).is_empty(), "catalog records are gone");
    assert_eq!(
        snapshot_tree(&root),
        before,
        "the tree on disk is unchanged"
    );
}

#[test]
fn scenario_sources_source_added_before_the_fix_gains_its_identity() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let mut e = env();
    let id = e.add(&root);
    let canonical = e.root(id);
    let volume = ps_scan::source::volume_info(&canonical);
    // Recorded as a btrfs source was before 0.5.1: no UUID and a hint that identifies nothing.
    let dir = e.dir.clone();
    e.close();
    rusqlite::Connection::open(dir.join(ps_catalog::CATALOG_FILE))
        .expect("catalog")
        .execute(
            "UPDATE source SET volume_uuid = NULL, device_hint = 'class=unknown;fs=?;dev=?' WHERE id = ?1",
            [id.0],
        )
        .expect("forget the identity");
    e.reopen(ps_scan::ScanOptions::default());
    completed(&e.scan(&[id]));
    let record = || {
        e.readers()
            .sources()
            .expect("sources")
            .into_iter()
            .find(|r| r.id == id)
            .expect("record")
    };
    let r = record();
    assert_eq!(r.volume_uuid, volume.uuid, "{volume:?}");
    let hint = r.device_hint.clone().expect("hint");
    if let Some(fs) = &volume.fs_type {
        assert!(hint.contains(&format!(";fs={fs};")), "{hint}");
        assert_eq!(
            ps_scan::source::VolumeInfo::class_from_hint(&hint),
            Some(volume.class)
        );
    }
    // A recorded UUID is never replaced, and a recorded hint is kept.
    let w = e.s().catalog().writer();
    w.submit(ps_catalog::Command::SetVolumeIdentity {
        source: id,
        volume_uuid: Some("another-drive".into()),
        device_hint: Some("class=rotational;fs=ext4;dev=/dev/sdz1".into()),
    })
    .expect("submit");
    w.flush().expect("flush");
    let after = record();
    if volume.uuid.is_some() {
        assert_eq!(after.volume_uuid, volume.uuid);
    } else {
        // Nothing was recorded here (a volume without a UUID), so the first one found fills it.
        assert_eq!(after.volume_uuid.as_deref(), Some("another-drive"));
    }
    if volume.fs_type.is_some() {
        assert_eq!(after.device_hint, Some(hint));
    }
    // Another scan changes nothing but the hint's `ids=` part (a scan records whether the file ids are stable on a
    // hint that does not say yet, as on a volume where nothing else could be identified) and its `seen=` part (the
    // time the source was last found online, ADR-0139).
    completed(&e.scan(&[id]));
    let without_ids = |r: ps_catalog::SourceRecord| ps_catalog::SourceRecord {
        device_hint: r.device_hint.map(|h| {
            h.split(';')
                .filter(|p| !p.starts_with("ids=") && !p.starts_with("seen="))
                .collect::<Vec<_>>()
                .join(";")
        }),
        ..r
    };
    assert_eq!(without_ids(record()), without_ids(after));
}

fn status_of(e: &Env, id: ps_model::SourceId) -> SourceStatus {
    e.s()
        .refresh_sources()
        .expect("refresh")
        .into_iter()
        .find(|s| s.id == id)
        .expect("source")
        .status
}

#[test]
fn scenario_sources_reconnected_source_goes_online_on_refresh() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(&root, &away).expect("unplug");
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    // Still offline, and still offline on a second look.
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    ps_fixtures::scratch::rename(&away, &root).expect("replug");
    assert_eq!(status_of(&e, id), SourceStatus::Online);
}

#[test]
fn scenario_sources_empty_mount_point_of_another_volume_stays_offline() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let uuid = std::sync::Arc::new(parking_lot::Mutex::new(Some("drive-1".to_string())));
    let probe = uuid.clone();
    let e = env_with(ps_scan::ScanOptions {
        volume_uuid: Some(std::sync::Arc::new(move |_: &Path| probe.lock().clone())),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    // The recorded volume is the one the probe reported at add time.
    let w = e.s().catalog().writer();
    w.submit(ps_catalog::Command::SetVolumeIdentity {
        source: id,
        volume_uuid: Some("drive-1".into()),
        device_hint: None,
    })
    .expect("submit");
    w.flush().expect("flush");
    let recorded = e.readers().sources().expect("records")[0]
        .volume_uuid
        .clone();
    if recorded.as_deref() != Some("drive-1") {
        // The platform recorded its own UUID first; make the probe agree with it.
        *uuid.lock() = recorded;
    }
    assert_eq!(status_of(&e, id), SourceStatus::Online);
    // A folder is there, but it is another volume's (an empty mount point).
    *uuid.lock() = Some("another-drive".into());
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
}

#[test]
fn scenario_sources_reconnected_source_can_be_scanned() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(&root, &away).expect("unplug");
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    ps_fixtures::scratch::rename(&away, &root).expect("replug");
    // No refresh: starting the scan checks the root itself.
    completed(&e.scan(&[id]));
    assert_eq!(
        e.s().sources().expect("sources")[0].status,
        SourceStatus::Online
    );
    assert!(!e.files(id).is_empty(), "its files were scanned");
}

#[test]
fn scenario_sources_hung_root_is_offline_within_the_limit() {
    let tmp = tempfile::tempdir().expect("tmp");
    let hung = small_drive(tmp.path(), "nas");
    let fine = small_drive(tmp.path(), "usb");
    let limit = std::time::Duration::from_millis(300);
    let e = env_with(ps_scan::ScanOptions {
        online_check_timeout: limit,
        ..ps_scan::ScanOptions::default()
    });
    let hung_id = e.add(&hung);
    let fine_id = e.add(&fine);
    e.instr
        .stall_stat(&e.root(hung_id), std::time::Duration::from_secs(3));
    let started = std::time::Instant::now();
    let list = e.s().refresh_sources().expect("refresh");
    let took = started.elapsed();
    assert!(
        took >= limit && took < std::time::Duration::from_secs(2),
        "{took:?}"
    );
    let status = |id| list.iter().find(|s| s.id == id).expect("source").status;
    assert_eq!(status(hung_id), SourceStatus::Offline);
    assert_eq!(status(fine_id), SourceStatus::Online);
}

#[test]
fn scenario_sources_hung_root_is_not_checked_twice() {
    let tmp = tempfile::tempdir().expect("tmp");
    let hung = small_drive(tmp.path(), "nas");
    let e = env_with(ps_scan::ScanOptions {
        online_check_timeout: std::time::Duration::from_millis(100),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&hung);
    e.instr
        .stall_stat(&e.root(id), std::time::Duration::from_millis(600));
    e.instr.reset();
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    assert_eq!(e.instr.stat_count(), 1);
    // Asked again while the first check is stuck: it joins that check (no second stat) and gives up at the limit.
    let again = std::time::Instant::now();
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    assert!(again.elapsed() < std::time::Duration::from_millis(1000));
    assert_eq!(e.instr.stat_count(), 1, "no second check was started");
    // Once the stuck check has returned (polled, with a generous deadline), the next refresh asks again.
    wait_until(
        std::time::Duration::from_secs(30),
        "the stalled check to return",
        || {
            e.instr.reset();
            let _ = status_of(&e, id);
            e.instr.stat_count() == 1
        },
    );
}

#[test]
fn scenario_sources_overlapping_refreshes_share_one_check() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    e.instr
        .stall_stat(&e.root(id), std::time::Duration::from_millis(400));
    e.instr.reset();
    // Two refreshes at once (the Sources view opening while a re-check runs): neither may read the other's
    // check in flight as an unreachable root.
    let (a, b) = std::thread::scope(|s| {
        let first = s.spawn(|| status_of(&e, id));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let second = status_of(&e, id);
        (first.join().expect("join"), second)
    });
    assert_eq!((a, b), (SourceStatus::Online, SourceStatus::Online));
    assert_eq!(e.instr.stat_count(), 1, "one check served both");
}

#[test]
fn scenario_sources_a_panicking_check_reads_offline_then_recovers() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let broken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag = broken.clone();
    let e = env_with(ps_scan::ScanOptions {
        volume_uuid: Some(std::sync::Arc::new(move |_: &Path| {
            assert!(
                !flag.load(std::sync::atomic::Ordering::SeqCst),
                "the probe panics"
            );
            None
        })),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    // The check thread panics: this check reads offline, and promptly (no waiting out the limit).
    let started = std::time::Instant::now();
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    // Fixed probe: the root is not stuck in the check map, it reads online.
    broken.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(status_of(&e, id), SourceStatus::Online);
}

#[test]
fn scenario_sources_slow_root_is_waited_for_longer_when_a_scan_starts() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "nas");
    let e = env_with(ps_scan::ScanOptions {
        online_check_timeout: std::time::Duration::from_millis(50),
        scan_start_check_timeout: std::time::Duration::from_secs(20),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    e.instr
        .stall_stat(&e.root(id), std::time::Duration::from_millis(400));
    // The short limit gives up on it...
    assert_eq!(status_of(&e, id), SourceStatus::Offline);
    // ...the scan start waits for the answer, so the source is scanned, not skipped.
    completed(&e.scan(&[id]));
    assert_eq!(
        e.s().sources().expect("sources")[0].status,
        SourceStatus::Online
    );
    assert!(!e.files(id).is_empty(), "its files were scanned");
}

#[test]
fn scenario_sources_timeout_during_a_scan_keeps_the_stored_status() {
    let tmp = tempfile::tempdir().expect("tmp");
    let busy = small_drive(tmp.path(), "busy");
    let slow = small_drive(tmp.path(), "slow");
    let e = env_with(ps_scan::ScanOptions {
        online_check_timeout: std::time::Duration::from_millis(100),
        read_delay: Some(std::time::Duration::from_millis(500)),
        ..ps_scan::ScanOptions::default()
    });
    let busy_id = e.add(&busy);
    let slow_id = e.add(&slow);
    e.s().start_scan(&[busy_id]).expect("start");
    e.s().pause().expect("pause");
    e.instr
        .stall_stat(&e.root(slow_id), std::time::Duration::from_millis(800));
    // A scan is active: the slow answer is not taken as the drive being gone.
    assert_eq!(status_of(&e, slow_id), SourceStatus::Online);
    // A definite answer still downgrades during the scan.
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(&busy, &away).expect("unplug");
    assert_eq!(status_of(&e, busy_id), SourceStatus::Offline);
    ps_fixtures::scratch::rename(&away, &busy).expect("replug");
    e.s().cancel().expect("cancel");
    assert!(e.s().wait_stopped(std::time::Duration::from_secs(30)));
    // With no scan running the same timeout counts as offline.
    e.instr
        .stall_stat(&e.root(slow_id), std::time::Duration::from_millis(800));
    assert_eq!(status_of(&e, slow_id), SourceStatus::Offline);
}

/// A scanner whose volume probe a test steers (a drive swap on any platform), a source on a small drive, and the
/// UUID that stands for that drive: the one the platform recorded when it found one, else `drive-1`.
fn swappable(
    tmp: &Path,
) -> (
    Env,
    ps_model::SourceId,
    std::sync::Arc<parking_lot::Mutex<Option<String>>>,
    String,
) {
    let root = small_drive(tmp, "drive");
    let uuid = std::sync::Arc::new(parking_lot::Mutex::new(Some("drive-1".to_string())));
    let probe = uuid.clone();
    let e = env_with(ps_scan::ScanOptions {
        volume_uuid: Some(std::sync::Arc::new(move |_: &Path| probe.lock().clone())),
        ..ps_scan::ScanOptions::default()
    });
    let id = e.add(&root);
    let w = e.s().catalog().writer();
    w.submit(ps_catalog::Command::SetVolumeIdentity {
        source: id,
        volume_uuid: Some("drive-1".into()),
        device_hint: None,
    })
    .expect("submit");
    w.flush().expect("flush");
    let recorded = e.readers().sources().expect("records")[0]
        .volume_uuid
        .clone()
        .expect("a recorded volume");
    *uuid.lock() = Some(recorded.clone());
    (e, id, uuid, recorded)
}

fn info_of(e: &Env, id: ps_model::SourceId) -> ps_scan::SourceInfo {
    e.s()
        .refresh_sources()
        .expect("refresh")
        .into_iter()
        .find(|s| s.id == id)
        .expect("source")
}

#[test]
fn scenario_sources_another_drive_at_the_same_path_is_refused() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (e, id, uuid, recorded) = swappable(tmp.path());
    let s = info_of(&e, id);
    assert_eq!((s.status, s.other_volume), (SourceStatus::Online, false));
    // The folder is there, on another volume: offline, and said to be another drive (the re-link hint).
    *uuid.lock() = Some("another-drive".into());
    let s = info_of(&e, id);
    assert_eq!((s.status, s.other_volume), (SourceStatus::Offline, true));
    assert_eq!(s.volume_uuid.as_deref(), Some(recorded.as_str()), "kept");
    // A folder that is not there is offline without that mark.
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(e.root(id), &away).expect("unplug");
    let s = info_of(&e, id);
    assert_eq!((s.status, s.other_volume), (SourceStatus::Offline, false));
    ps_fixtures::scratch::rename(&away, e.root(id)).expect("replug");
    // The recorded volume is back.
    *uuid.lock() = Some(recorded);
    let s = info_of(&e, id);
    assert_eq!((s.status, s.other_volume), (SourceStatus::Online, false));
}

/// A refresh that returned must not hand its answer to the next refresh: the next one asks the root again. (The
/// check's thread once published its answer before it left the table of running checks, so a refresh that came
/// right after joined the finished check and reported the previous state.)
#[test]
fn a_refresh_right_after_another_asks_the_root_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (e, id, uuid, recorded) = swappable(tmp.path());
    for round in 0..100 {
        *uuid.lock() = Some("another-drive".into());
        let s = info_of(&e, id);
        assert_eq!(
            (s.status, s.other_volume),
            (SourceStatus::Offline, true),
            "round {round}"
        );
        *uuid.lock() = Some(recorded.clone());
        let s = info_of(&e, id);
        assert_eq!(
            (s.status, s.other_volume),
            (SourceStatus::Online, false),
            "round {round}"
        );
    }
}

#[test]
fn scenario_incremental_rescan_rescan_with_another_drive_at_the_path_marks_nothing_missing() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let (e, id, uuid, recorded) = swappable(tmp.path());
    completed(&e.scan(&[id]));
    let before = e.files(id);
    assert!(!before.is_empty());
    let groups = |e: &Env| e.s().regroup().expect("regroup");
    let grouped = groups(&e);
    // Another drive at the path: other folders, other files, none of the catalogued paths.
    let root = e.root(id);
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(&root, &away).expect("unplug");
    copy_tree(
        &corpus().root.join("drive-b").join("Backup 2016"),
        &root.join("Holiday"),
    );
    *uuid.lock() = Some("another-drive".into());
    let s = e.scan(&[id]);
    completed(&s);
    assert_eq!(s.incomplete_sources, vec![id], "not scanned: {s:#?}");
    assert_eq!(s.diff.missing, 0, "{:?}", s.diff);
    assert_eq!(s.diff.new, 0, "{:?}", s.diff);
    let after = e.files(id);
    assert_eq!(
        after, before,
        "every row as it was, none of the other drive's"
    );
    assert!(after.values().all(|f| f.missing_since_ms.is_none()));
    assert_eq!(groups(&e).groups, grouped.groups, "groups as they were");
    // The drive comes back: a rescan finds everything where it was.
    let other = tmp.path().join("other");
    ps_fixtures::scratch::rename(&root, &other).expect("unplug the other");
    ps_fixtures::scratch::rename(&away, &root).expect("replug");
    *uuid.lock() = Some(recorded);
    let s = e.scan(&[id]);
    completed(&s);
    assert!(s.incomplete_sources.is_empty(), "{s:#?}");
    assert_eq!((s.diff.missing, s.diff.new, s.diff.changed), (0, 0, 0));
}

#[test]
fn scenario_sources_label_and_last_seen_reported() {
    let _cores = shared();
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis() as i64
    };
    let e = env();
    let t0 = now();
    let id = e.add(&root);
    let added = e.s().sources().expect("sources")[0].clone();
    // The label is the one the platform reports for the volume (none where it has none).
    assert_eq!(
        added.volume_label,
        ps_scan::source::volume_info(&e.root(id)).label
    );
    assert!(added.last_seen_ms.is_some_and(|t| t >= t0), "{added:?}");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let t1 = now();
    completed(&e.scan(&[id]));
    let scanned = e.s().sources().expect("sources")[0].clone();
    assert!(scanned.last_seen_ms.is_some_and(|t| t >= t1), "{scanned:?}");
    assert_eq!(scanned.volume_label, added.volume_label);
    // The other facts of the hint are still read.
    assert_eq!(scanned.device, added.device);
    assert_eq!(scanned.stable_file_ids, added.stable_file_ids);
}

#[test]
fn scenario_sources_last_seen_does_not_advance_while_offline() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = small_drive(tmp.path(), "drive");
    let e = env();
    let id = e.add(&root);
    // Last seen long ago.
    let w = e.s().catalog().writer();
    w.submit(ps_catalog::Command::SetSourceSeen {
        source: id,
        at_ms: 1_000,
    })
    .expect("submit");
    w.flush().expect("flush");
    let away = tmp.path().join("away");
    ps_fixtures::scratch::rename(&root, &away).expect("unplug");
    for _ in 0..2 {
        let s = info_of(&e, id);
        assert_eq!(s.status, SourceStatus::Offline);
        assert_eq!(s.last_seen_ms, Some(1_000), "not seen: not advanced");
    }
    ps_fixtures::scratch::rename(&away, &root).expect("replug");
    assert_eq!(info_of(&e, id).status, SourceStatus::Online);
    let seen = e.s().sources().expect("sources")[0].last_seen_ms;
    assert!(seen.is_some_and(|t| t > 1_000), "seen again: {seen:?}");
    // Seen a moment ago: another look does not write again.
    let _ = info_of(&e, id);
    assert_eq!(e.s().sources().expect("sources")[0].last_seen_ms, seen);
}

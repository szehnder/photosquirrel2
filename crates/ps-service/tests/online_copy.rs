//! An export that reads a byte-identical copy in place of an offline keeper (ADR-0140), end to end through the
//! service: two scanned drives hold the same photo, the keeper's drive goes away, the export reads the other
//! copy; the keeper stays the keeper, both copies are accounted for and cleanup treats the copy read like any
//! covered file.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ps_export::quarantine::RunProgress;
use ps_model::{Disposition, FileId, SourceId};
use ps_service::cleanup::RunOptions;
use ps_service::export::profile_settings;
use ps_service::scan::{ScanOptions, ScanService};

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
}

struct Env {
    _tmp: tempfile::TempDir,
    svc: ScanService,
    library: PathBuf,
    jpeg: Vec<u8>,
    /// The group's keeper and the other (byte-identical) member, with their sources and paths.
    keeper: (FileId, SourceId, PathBuf),
    copy: (FileId, SourceId, PathBuf),
}

/// Two drives with the same JPEG, scanned; then the keeper's drive is unplugged and the sources refreshed.
fn keeper_offline() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let rgb = ps_fixtures::media::photo_rgb(1200, 800, 4711);
    let jpeg = ps_fixtures::media::encode_jpeg(&rgb, 1200, 800, 90);
    let a = tmp.path().join("drive-a");
    let b = tmp.path().join("drive-b");
    write(&a, "DCIM/IMG_0001.JPG", &jpeg);
    write(&b, "Backup/IMG_0001.JPG", &jpeg);
    let svc = ScanService::open(&tmp.path().join("data"), ScanOptions::default()).unwrap();
    svc.add_source(&a).unwrap();
    svc.add_source(&b).unwrap();
    svc.start(&[]).unwrap();
    svc.wait().unwrap();
    let library = tmp.path().join("Library");
    let groups = svc.engine().catalog().read().group_memberships().unwrap();
    assert_eq!(groups.len(), 1, "{groups:?}");
    let (_, members, set) = &groups[0];
    assert_eq!(members.len(), 2);
    assert_eq!(set.len(), 1);
    let (files, _, _) = svc.exports().dispositions(&library, false).unwrap();
    let roots = [(SourceId(1), a.clone()), (SourceId(2), b.clone())];
    let of = |id: FileId| {
        let f = files.iter().find(|f| f.file == id).unwrap();
        let root = &roots.iter().find(|(s, _)| *s == f.source).unwrap().1;
        (id, f.source, f.rel_path.under(root))
    };
    let keeper = of(set[0]);
    let copy = of(*members.iter().find(|m| **m != set[0]).unwrap());
    assert_ne!(keeper.1, copy.1);
    // Unplug the keeper's drive.
    let root = &roots.iter().find(|(s, _)| *s == keeper.1).unwrap().1;
    std::fs::rename(root, tmp.path().join("unplugged")).unwrap();
    let sources = svc.refresh_sources().unwrap();
    let online = |s: SourceId| {
        sources.iter().find(|x| x.id == s).unwrap().status == ps_model::SourceStatus::Online
    };
    assert!(!online(keeper.1));
    assert!(online(copy.1));
    Env {
        svc,
        library,
        jpeg,
        keeper,
        copy,
        _tmp: tmp,
    }
}

fn export(e: &Env) -> ps_export::ExportReport {
    e.svc
        .exports()
        .run(
            &e.library,
            profile_settings("google").unwrap(),
            &Default::default(),
            &AtomicBool::new(false),
        )
        .unwrap()
        .1
}

#[test]
fn scenario_best_copy_offline_keeper_stays_the_keeper() {
    let e = keeper_offline();
    let read = e.svc.engine().catalog().read();
    let group = |()| {
        let (gid, members, set) = read.group_memberships().unwrap().remove(0);
        let g = read.group(gid).unwrap().unwrap();
        (g.keeper, members, set, g.reason_texts())
    };
    let before = group(());
    assert_eq!(before.0, e.keeper.0);

    let (plan, input) = e
        .svc
        .exports()
        .plan(&e.library, profile_settings("google").unwrap())
        .unwrap();
    assert_eq!(plan.totals.files, 1, "{:?}", plan.totals);
    assert_eq!(plan.totals.substituted, 1);
    assert_eq!(plan.totals.unavailable, 0);
    let f = plan.files().next().unwrap();
    assert_eq!(f.file, e.copy.0, "the copy on the connected drive is read");
    // A source's root is stored resolved (the macOS runner's temp folder is under /var, a link to /private/var),
    // so compare what the two paths resolve to.
    assert_eq!(
        std::fs::canonicalize(&f.source_path).unwrap(),
        std::fs::canonicalize(&e.copy.2).unwrap()
    );
    assert_eq!(f.instead_of.as_ref().map(|k| k.file), Some(e.keeper.0));
    // The unit is still the keeper's: its name and reasons.
    assert_eq!(input.units[f.unit].files[0].file, e.keeper.0);
    assert_eq!(input.units[f.unit].keeper_reasons, before.3);

    let r = export(&e);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.copied, 1);
    // Neither planning nor exporting moved the keeper.
    assert_eq!(group(()), before);
    // The catalog's ledger names the file that was read.
    let lib = read
        .export_libraries()
        .unwrap()
        .into_iter()
        .next()
        .expect("a library");
    let rows = read.ledger(lib.id).unwrap();
    let done: Vec<_> = rows.iter().filter(|x| x.is_exported_file()).collect();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].file, e.copy.0);

    // The review's cards say which copy is on a drive that is not connected.
    let store = ps_service::review::ReviewStore::for_service(&e.svc);
    let d = {
        let gid = read.group_memberships().unwrap().remove(0).0;
        ps_service::review::show(&e.svc, &store, gid).unwrap()
    };
    assert!(d.card(e.keeper.0).unwrap().offline);
    assert!(!d.card(e.copy.0).unwrap().offline);
}

#[test]
fn scenario_completion_report_cleanup_after_an_export_from_a_copy() {
    let e = keeper_offline();
    assert_eq!(export(&e).copied, 1);
    let (files, d, _) = e.svc.exports().dispositions(&e.library, true).unwrap();
    let by: std::collections::HashMap<_, _> = files.iter().map(|f| f.file).zip(&d).collect();
    assert_eq!(by[&e.keeper.0].disposition, Disposition::Exported);
    assert_eq!(by[&e.copy.0].disposition, Disposition::Covered);
    assert_eq!(by[&e.keeper.0].library_path, by[&e.copy.0].library_path);
    let lib_copy = by[&e.keeper.0]
        .library_path
        .clone()
        .unwrap()
        .under(&e.library);
    let c = e.svc.exports().completion(Some(&e.library), true).unwrap();
    assert_eq!(c.totals.files_of(Disposition::Pending), 0);
    assert!(c.report.mismatches.is_empty());
    assert!(c.report.sources.iter().all(|s| s.counts.fully_accounted()));

    // Cleanup of the connected drive: the copy read is covered like any other duplicate, re-hashed against the
    // library copy and moved into quarantine.
    let plan = e.svc.cleanups().plan(e.copy.1, None, None).unwrap();
    assert_eq!(
        plan.moves.iter().map(|m| m.file).collect::<Vec<_>>(),
        vec![e.copy.0]
    );
    assert_eq!(plan.moves[0].disposition, Disposition::Covered);
    let id = plan.summary.unwrap().run.id;
    let r = e
        .svc
        .cleanups()
        .run(
            id,
            RunOptions::default(),
            &AtomicBool::new(false),
            &RunProgress::default(),
        )
        .unwrap();
    assert_eq!(r.moved, 1, "{:?}", r.skipped);
    assert!(r.skipped.is_empty());
    assert!(!e.copy.2.exists(), "moved into the quarantine folder");
    assert_eq!(std::fs::read(&lib_copy).unwrap(), e.jpeg);
    // Still nothing pending, and nothing to export.
    let c = e.svc.exports().completion(Some(&e.library), false).unwrap();
    assert_eq!(c.totals.files_of(Disposition::Pending), 0);
    let (again, _) = e
        .svc
        .exports()
        .plan(&e.library, profile_settings("google").unwrap())
        .unwrap();
    assert_eq!(
        again.totals.files + again.totals.adopted,
        0,
        "{:?}",
        again.totals
    );
}

/// The drive comes back: the keeper's content is in the ledger, nothing is copied.
#[test]
fn export_after_the_keepers_drive_returns_copies_nothing() {
    let e = keeper_offline();
    assert_eq!(export(&e).copied, 1);
    let root = e.keeper.2.parent().unwrap().parent().unwrap().to_path_buf();
    std::fs::rename(e._tmp.path().join("unplugged"), &root).unwrap();
    e.svc.refresh_sources().unwrap();
    let (plan, _) = e
        .svc
        .exports()
        .plan(&e.library, profile_settings("google").unwrap())
        .unwrap();
    assert_eq!(
        plan.totals.files + plan.totals.adopted,
        0,
        "{:?}",
        plan.totals
    );
    assert_eq!(plan.totals.substituted, 0);
    assert_eq!(plan.totals.unavailable, 0);
    assert_eq!(plan.totals.already_exported, 1);
    assert_eq!(plan.already_exported[0].file, e.keeper.0);
    assert_eq!(export(&e).copied, 0);
}

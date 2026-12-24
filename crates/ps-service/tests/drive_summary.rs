//! The drive summary (change `drive-summary`, ADR-0143) through the service, on catalogs written row by row: the
//! sources' roots do not exist, so nothing here could read a source. Row `i` has the same bytes (content
//! identity) on whatever source it is written to.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../ps-catalog/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::*;
use ps_catalog::groups::{GroupChanges, GroupRow, MemberEdge, MemberRow};
use ps_catalog::{Catalog, FileKey, FileRow, NewSource, Results};
use ps_export::{WipeBlocker, WipeVerdict};
use ps_model::library::GalleryQuery;
use ps_model::{
    ContentId, Disposition, ExportProfile, FileId, LedgerEntry, LedgerKind, LedgerState,
    PhotoClass, SourceId, SourceStatus,
};
use ps_service::drive_summary::{DriveReport, Standing};
use ps_service::library::Library;

/// A photo: analysed, with the identity of index `i`.
fn photo(source: SourceId, i: u64) -> FileRow {
    let mut p = probe_of(i);
    p.class = PhotoClass::Photo;
    p.skip = false;
    FileRow {
        key: FileKey::new(source, path_of(i)),
        stat: stat_of(i),
        results: Results::Analyzed(p, Box::new(analysis_of(i))),
    }
}

/// Clutter: a cache thumbnail, probed only.
fn cache(source: SourceId, i: u64) -> FileRow {
    let mut p = probe_of(i);
    p.class = PhotoClass::ThumbnailCache;
    p.skip = false;
    FileRow {
        key: FileKey::new(source, path_of(i)),
        stat: stat_of(i),
        results: Results::Probed(p),
    }
}

/// A large file: identified by samples.
fn sampled(source: SourceId, i: u64) -> FileRow {
    let mut row = photo(source, i);
    if let Results::Analyzed(_, a) = &mut row.results {
        a.identity = ContentId::sampled(digest_of(i));
    }
    row
}

struct Rig {
    tmp: tempfile::TempDir,
    lib: Library,
    cat: Arc<Catalog>,
    library: PathBuf,
    library_id: Option<i64>,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(tmp.path()).unwrap();
    let cat = lib.catalog().unwrap().clone();
    let library = tmp.path().join("Library");
    Rig {
        tmp,
        lib,
        cat,
        library,
        library_id: None,
    }
}

impl Rig {
    /// A source on `volume`; `scanned`: a completed scan has covered it (its fingerprint is recorded).
    fn source(
        &self,
        root: &str,
        volume: Option<&str>,
        label: Option<&str>,
        scanned: bool,
    ) -> SourceId {
        self.cat
            .writer()
            .add_source(NewSource {
                root: root.as_bytes().to_vec(),
                volume_uuid: volume.map(str::to_owned),
                device_hint: label.map(|l| format!("class=rotational;fs=exfat;label={l}")),
                fingerprint: scanned.then(|| vec![1]),
                ..NewSource::default()
            })
            .unwrap()
    }

    fn put(
        &self,
        source: SourceId,
        range: std::ops::Range<u64>,
        make: fn(SourceId, u64) -> FileRow,
    ) {
        write_rows(&self.cat, source, range, 1, make);
    }

    fn file(&self, source: SourceId, i: u64) -> FileId {
        self.cat
            .read()
            .file(&FileKey::new(source, path_of(i)))
            .unwrap()
            .expect("row")
            .id
    }

    /// Record a verified library copy of row `i` (read from `source`) and write the copy.
    fn export(&mut self, source: SourceId, i: u64) -> PathBuf {
        std::fs::create_dir_all(&self.library).unwrap();
        let id = match self.library_id {
            Some(id) => id,
            None => {
                let id = self
                    .cat
                    .writer()
                    .export_library(ps_model::path_to_bytes(&self.library), None)
                    .unwrap();
                self.library_id = Some(id);
                id
            }
        };
        let name = format!("IMG_{i:07}.JPG");
        std::fs::write(self.library.join(&name), b"abc").unwrap();
        self.cat
            .writer()
            .ledger_record(
                id,
                LedgerEntry {
                    content: ContentId::full(digest_of(i)),
                    full_hash: Some(digest_of(i)),
                    file: self.file(source, i),
                    library_rel_path: rel(&name),
                    size: 3,
                    state: LedgerState::Done,
                    profile: ExportProfile::ALL[0],
                    at_ms: 1,
                    library_mtime_ns: None,
                    kind: LedgerKind::File,
                },
            )
            .unwrap();
        self.library.join(name)
    }

    /// A duplicate group: the best copy first, the other members as resized versions of it.
    fn group(&self, files: &[FileId]) {
        let row = GroupRow {
            id: files[0],
            keeper: files[0],
            display: files[0],
            keeper_set: vec![files[0]],
            reasons: serde_json::json!([]),
            reclaimable_bytes: 1,
            digest: [0; 32],
            members: files
                .iter()
                .enumerate()
                .map(|(rank, f)| MemberRow {
                    file: *f,
                    rank: rank as u32,
                    edge: if rank == 0 {
                        MemberEdge::Keeper
                    } else {
                        MemberEdge::Derivative
                    },
                    via: (rank > 0).then_some(files[0]),
                    phash_distance: (rank > 0).then_some(1),
                    dhash_distance: (rank > 0).then_some(1),
                    in_keeper_set: rank == 0,
                })
                .collect(),
            reviewed_at_ms: None,
        };
        self.cat
            .writer()
            .apply_groups(GroupChanges {
                groups: vec![row],
                ..GroupChanges::default()
            })
            .unwrap();
        self.cat.writer().flush().unwrap();
    }

    fn report(&self) -> DriveReport {
        self.lib
            .scan()
            .unwrap()
            .exports()
            .drive_summary(None)
            .unwrap()
    }
}

#[test]
fn scenario_sources_photos_only_on_a_source_are_counted() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), Some("Old laptop"), true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    // 10 photos on A: 0..3 also on B, 3..5 in the library, 5..10 nowhere else. Clutter beside them.
    r.put(a, 0..10, photo);
    r.put(a, 100..104, cache);
    r.put(b, 0..3, photo);
    r.put(b, 50..52, photo);
    for i in 3..5 {
        r.export(a, i);
    }
    let rep = r.report();
    let s = &rep.row(a).unwrap().summary;
    assert_eq!(s.photos.count, 10);
    assert_eq!(s.photo_files, 10);
    assert_eq!(s.only_here.count, 5, "{s:#?}");
    assert_eq!(
        s.only_here.bytes,
        (5..10).map(|i| stat_of(i).size).sum::<u64>()
    );
    assert_eq!(s.in_library.count, 2);
    assert_eq!(s.on_other_sources_only.count, 3);
    assert_eq!(s.also_on.len(), 1);
    assert_eq!((s.also_on[0].source, s.also_on[0].photos.count), (b, 3));
    assert_eq!(s.also_on[0].not_in_library.count, 3);
    assert!(!s.also_on[0].same_drive);
    assert_eq!(s.clutter.count, 4, "clutter is counted apart");
    assert_eq!(s.files, 14);
    assert_eq!(
        s.verdict,
        WipeVerdict::NotSafe {
            blockers: vec![WipeBlocker::OnlyHere {
                photos: 5,
                bytes: s.only_here.bytes
            }]
        }
    );
    let row = rep.row(a).unwrap();
    assert_eq!(row.standing(), Standing::NotSafe);
    let headline = rep.headline(row);
    assert!(
        headline.starts_with("Not safe to wipe: 5 photos (")
            && headline.contains("only on this drive"),
        "{headline}"
    );
    assert_eq!(row.drive.volume_label.as_deref(), Some("Old laptop"));
    // The other source: 2 of its 5 photos are only there.
    let sb = &rep.row(b).unwrap().summary;
    assert_eq!((sb.photos.count, sb.only_here.count), (5, 2));
    assert_eq!(sb.on_other_sources_only.count, 3);
    // The files behind "only on this drive", for the Library.
    let only = r
        .lib
        .scan()
        .unwrap()
        .exports()
        .drive_summary(Some(a))
        .unwrap()
        .only_here_files;
    let want: Vec<FileId> = {
        let mut v: Vec<FileId> = (5..10).map(|i| r.file(a, i)).collect();
        v.sort();
        v
    };
    assert_eq!(only, want);
}

#[test]
fn scenario_sources_resized_version_elsewhere_is_not_a_copy() {
    let r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    // Row 1 on A and row 2 on B are one duplicate group (the same picture, other bytes): B's is the best copy.
    r.put(a, 1..2, photo);
    r.put(b, 2..3, photo);
    r.group(&[r.file(b, 2), r.file(a, 1)]);
    let rep = r.report();
    let s = &rep.row(a).unwrap().summary;
    assert_eq!(
        s.only_here.count, 1,
        "another version is not a copy: {s:#?}"
    );
    assert_eq!(s.other_version_elsewhere.count, 1);
    assert_eq!(s.best_copy_elsewhere.count, 1);
    assert!(s.also_on.is_empty());
    assert!(!s.verdict.is_safe());
    let lines = rep.breakdown(rep.row(a).unwrap()).join("\n");
    assert!(
        lines.contains("1 of them has another version on another source")
            && lines.contains("not a copy of these bytes"),
        "{lines}"
    );
    // The best copy, on B, is only there too: the lesser version on A does not stand in for it.
    let sb = &rep.row(b).unwrap().summary;
    assert_eq!((sb.only_here.count, sb.best_copy_elsewhere.count), (1, 0));
    assert_eq!(sb.other_version_elsewhere.count, 1);
}

#[test]
fn scenario_sources_safe_to_wipe_when_every_photo_is_in_the_library() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    // A: rows 0..3 exported from A; row 3 is a lesser version of row 20 on B, whose best copy is exported.
    r.put(a, 0..4, photo);
    r.put(a, 100..103, cache);
    r.put(b, 20..21, photo);
    r.group(&[r.file(b, 20), r.file(a, 3)]);
    for i in 0..3 {
        r.export(a, i);
    }
    let rep = r.report();
    assert_eq!(rep.row(a).unwrap().summary.only_here.count, 1);
    assert!(!rep.row(a).unwrap().summary.verdict.is_safe());
    r.export(b, 20);
    let rep = r.report();
    let row = rep.row(a).unwrap();
    let s = &row.summary;
    assert_eq!(s.in_library.count, 3);
    assert_eq!(s.best_copy_in_library.count, 1);
    assert_eq!(s.only_here.count, 0);
    assert_eq!(s.clutter.count, 3, "clutter does not block");
    assert_eq!(s.verdict, WipeVerdict::InLibrary);
    assert_eq!(row.standing(), Standing::Safe);
    assert_eq!(
        rep.headline(row),
        "Safe to wipe: all 4 photos have a verified copy in the library."
    );
    assert_eq!(rep.row(b).unwrap().summary.verdict, WipeVerdict::InLibrary);
}

#[test]
fn scenario_sources_identical_copies_elsewhere_give_the_weaker_statement() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), Some("Backup 2014"), true);
    let c = r.source("/mnt/c", Some("vol-c"), None, true);
    // A: 0..6. B holds 0..5, C holds 4..6 and row 0; row 0 is in the library.
    r.put(a, 0..6, photo);
    r.put(b, 0..5, photo);
    r.put(c, 4..6, photo);
    r.export(a, 0);
    // B's drive is not connected.
    r.cat
        .writer()
        .submit(ps_catalog::Command::SetSourceStatus {
            source: b,
            status: SourceStatus::Offline,
        })
        .unwrap();
    r.cat.writer().flush().unwrap();
    let rep = r.report();
    let row = rep.row(a).unwrap();
    let s = &row.summary;
    assert_eq!(s.only_here.count, 0);
    assert_eq!(s.in_library.count, 1);
    assert_eq!(s.on_other_sources_only.count, 5);
    assert_eq!(
        s.verdict,
        WipeVerdict::OnOtherSources {
            sources: vec![b, c]
        },
        "B holds four of the five, C the last"
    );
    assert_eq!(row.standing(), Standing::Copies);
    let headline = rep.headline(row);
    assert!(!headline.starts_with("Safe to wipe"), "{headline}");
    assert!(
        headline.contains("5 of 6 are not in the library")
            && headline.contains("“b” on “Backup 2014” (offline) and “c”")
            && headline.contains("Safe to wipe only while those copies are kept"),
        "{headline}"
    );
    let lines = rep.breakdown(row).join("\n");
    assert!(
        lines.contains("Also on “b” on “Backup 2014” (offline), byte for byte: 5 photos"),
        "{lines}"
    );
}

#[test]
fn scenario_sources_another_folder_of_the_same_drive_is_not_elsewhere() {
    let r = rig();
    let a = r.source("/mnt/disk/photos", Some("vol-a"), None, true);
    let a2 = r.source("/mnt/disk/backup", Some("vol-a"), None, true);
    // A source without a volume identity is a drive of its own.
    let n = r.source("/mnt/nas", None, None, true);
    r.put(a, 0..3, photo);
    r.put(a2, 0..2, photo);
    r.put(n, 2..3, photo);
    let rep = r.report();
    let row = rep.row(a).unwrap();
    let s = &row.summary;
    assert_eq!(
        s.only_here.count, 2,
        "copies in another folder of the drive go with it: {s:#?}"
    );
    assert_eq!(s.on_other_sources_only.count, 1);
    let same = s.also_on.iter().find(|x| x.source == a2).unwrap();
    assert!(same.same_drive);
    assert_eq!(same.photos.count, 2);
    assert!(!s.also_on.iter().find(|x| x.source == n).unwrap().same_drive);
    assert!(!s.verdict.is_safe());
    let lines = rep.breakdown(row).join("\n");
    assert!(
        lines.contains(
            "Also in “backup”, another folder of this drive: 2 photos (not a copy elsewhere)."
        ),
        "{lines}"
    );
}

#[test]
fn scenario_sources_source_not_fully_examined_is_never_called_safe() {
    let mut r = rig();
    // Never scanned, no files: nothing is known.
    let fresh = r.source("/mnt/new", Some("vol-n"), None, false);
    // Scanned, every photo in the library, but two files were found and not examined yet.
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    r.put(a, 0..2, photo);
    r.put(a, 10..12, discovered_row);
    for i in 0..2 {
        r.export(a, i);
    }
    // Every photo in the library, but no scan of the source has finished.
    let part = r.source("/mnt/part", Some("vol-p"), None, false);
    r.put(part, 0..2, photo);
    let rep = r.report();
    let row = rep.row(fresh).unwrap();
    assert_eq!(
        row.summary.verdict,
        WipeVerdict::NotSafe {
            blockers: vec![WipeBlocker::NotScanned]
        }
    );
    assert_eq!(
        rep.headline(row),
        "Not scanned yet: what is on this drive is not known."
    );
    assert_eq!(row.standing(), Standing::Unknown);
    let row = rep.row(a).unwrap();
    assert_eq!(row.summary.not_examined.count, 2);
    assert_eq!(
        row.summary.verdict,
        WipeVerdict::NotSafe {
            blockers: vec![WipeBlocker::NotExamined { files: 2 }]
        }
    );
    assert_eq!(
        rep.headline(row),
        "Not known to be safe to wipe: 2 files have not been examined yet."
    );
    let row = rep.row(part).unwrap();
    assert_eq!(row.summary.in_library.count, 2);
    assert_eq!(
        row.summary.verdict,
        WipeVerdict::NotSafe {
            blockers: vec![WipeBlocker::NotScanned]
        }
    );
    assert!(
        rep.headline(row)
            .starts_with("Not known to be safe to wipe")
    );
}

#[test]
fn scenario_sources_library_copy_that_is_gone_does_not_count() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    r.put(a, 0..2, photo);
    let first = r.export(a, 0);
    r.export(a, 1);
    assert_eq!(
        r.report().row(a).unwrap().summary.verdict,
        WipeVerdict::InLibrary
    );
    // Someone removed a copy from the library folder.
    std::fs::rename(&first, r.tmp.path().join("moved-away.jpg")).unwrap();
    let rep = r.report();
    let s = &rep.row(a).unwrap().summary;
    assert_eq!((s.in_library.count, s.only_here.count), (1, 1), "{s:#?}");
    assert!(!s.verdict.is_safe());
    // The whole library folder is not reachable: nothing counts, and the breakdown says why.
    std::fs::rename(&r.library, r.tmp.path().join("Library-unplugged")).unwrap();
    let rep = r.report();
    assert!(!rep.library_reachable);
    let row = rep.row(a).unwrap();
    assert_eq!(row.summary.in_library.count, 0);
    assert_eq!(row.summary.only_here.count, 2);
    let lines = rep.breakdown(row).join("\n");
    assert!(
        lines.contains("is not reachable, so nothing is counted as in the library"),
        "{lines}"
    );
}

#[test]
fn scenario_sources_file_identified_by_samples_is_never_a_copy() {
    let r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    r.put(a, 0..1, sampled);
    r.put(b, 0..1, sampled);
    let rep = r.report();
    for id in [a, b] {
        let s = &rep.row(id).unwrap().summary;
        assert_eq!(s.only_here.count, 1, "{s:#?}");
        assert_eq!(s.compared_by_samples.count, 1);
        assert!(s.also_on.is_empty());
        assert!(!s.verdict.is_safe());
    }
}

/// The "in the library" figures are the completion report's exported and covered files, counted once per photo.
#[test]
fn scenario_completion_report_drive_summary_agrees_with_the_report() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    r.put(a, 0..6, photo);
    r.put(a, 100..102, cache);
    r.put(b, 20..21, photo);
    r.group(&[r.file(b, 20), r.file(a, 5)]);
    for i in 0..3 {
        r.export(a, i);
    }
    r.export(b, 20);
    let svc = r.lib.scan().unwrap();
    let c = svc.exports().completion(None, false).unwrap();
    let rep = r.report();
    for s in &c.report.sources {
        let d = &rep.row(s.source).unwrap().summary;
        let n = |x: Disposition| s.counts.files[x as usize];
        assert_eq!(d.in_library.count, n(Disposition::Exported), "{d:#?}");
        assert_eq!(d.best_copy_in_library.count, n(Disposition::Covered));
        assert_eq!(d.clutter.count, n(Disposition::Excluded));
        assert_eq!(
            d.only_here.count + d.on_other_sources_only.count,
            n(Disposition::Pending)
        );
    }
    // The summary names the library by its resolved path (the macOS runner's temp folder is under /var, a link
    // to /private/var), so compare what the two paths resolve to.
    let resolved = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
    assert_eq!(
        rep.library.as_deref().map(resolved),
        Some(resolved(c.library.as_path()))
    );
}

/// The Library's "only on this drive" list is the summary's figure, photo for photo.
#[test]
fn scenario_gallery_only_on_this_drive_lists_those_photos() {
    let mut r = rig();
    let a = r.source("/mnt/a", Some("vol-a"), None, true);
    let b = r.source("/mnt/b", Some("vol-b"), None, true);
    r.put(a, 0..8, photo);
    r.put(b, 0..3, photo);
    r.export(a, 3);
    let all = r.lib.id_list(&GalleryQuery::default()).unwrap();
    assert_eq!(all.len(), 11);
    let only = r
        .lib
        .id_list(&GalleryQuery {
            only_on: Some(a),
            ..GalleryQuery::default()
        })
        .unwrap();
    let mut got: Vec<i64> = only.ids.iter().map(|i| FileId::from(*i).0).collect();
    got.sort();
    let mut want: Vec<i64> = (4..8).map(|i| r.file(a, i).0).collect();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        got.len() as u64,
        r.report().row(a).unwrap().summary.only_here.count
    );
    // A source where nothing is only there lists nothing.
    let none = r
        .lib
        .id_list(&GalleryQuery {
            only_on: Some(b),
            ..GalleryQuery::default()
        })
        .unwrap();
    assert_eq!(none.len(), 0);
}

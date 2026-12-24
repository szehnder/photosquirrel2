//! identical-copy-reuse (ADR-0144): a file whose bytes are already catalogued takes that row's perceptual hashes
//! and the stored preview instead of being decoded, and ends as the same row a decode would have written.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use ps_catalog::FileRecord;
use ps_fixtures::CorpusWriter as _;
use ps_media::{Decoders, FixedZone};
use ps_model::{ContentId, ContentIdKind, DateProvenance, ShotQuality, SourceId, Stage, ThumbKind};
use ps_scan::ScanOptions;

const HEIC: &[u8] = include_bytes!("../../ps-sysdecode/data/selftest.heic");

struct Source {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

fn source(name: &str, files: &[(String, Vec<u8>)]) -> Source {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join(name);
    let w = ps_fixtures::DirWriter::new(&root).expect("writer");
    for (rel, b) in files {
        w.write(rel, b, 1_600_000_000).expect("write");
    }
    Source { _tmp: tmp, root }
}

fn opts(reuse: bool) -> ScanOptions {
    ScanOptions {
        zone: Some(Arc::new(FixedZone(0))),
        reuse_identical: reuse,
        ..ScanOptions::default()
    }
}

/// Six camera photos, and two photos without any embedded date.
fn photos() -> Vec<Vec<u8>> {
    let spec = ps_fixtures::media::ExifSpec {
        date_time_original: Some("2018:01:02 10:00:00".into()),
        ..ps_fixtures::media::ExifSpec::canon_5d()
    };
    let mut v: Vec<Vec<u8>> = (0..6u64)
        .map(|i| ps_fixtures::media::jpeg_with_exif(640, 480, 700 + i, 85, &spec))
        .collect();
    v.push(ps_fixtures::media::jpeg(640, 480, 801, 85));
    v.push(ps_fixtures::media::jpeg(640, 480, 802, 85));
    v
}

fn original(p: &[Vec<u8>]) -> Vec<(String, Vec<u8>)> {
    p.iter()
        .enumerate()
        .map(|(i, b)| (format!("DCIM/100CANON/IMG_{i:04}.JPG"), b.clone()))
        .collect()
}

/// The same bytes under other folders and names (a dated folder among them), plus one photo of its own.
fn backup(p: &[Vec<u8>]) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = p
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let folder = if i % 2 == 0 {
                "2019-07-04 Beach"
            } else {
                "Backup/old laptop"
            };
            (format!("{folder}/photo {i}.jpg"), b.clone())
        })
        .collect();
    v.push((
        "Backup/new.jpg".to_owned(),
        ps_fixtures::media::jpeg(640, 480, 900, 85),
    ));
    v
}

/// A row without what differs between two catalogs of the same files.
fn facts(mut r: FileRecord) -> FileRecord {
    r.id = ps_model::FileId(0);
    r.first_seen_ms = None;
    r
}

struct Scanned {
    env: Env,
    a: SourceId,
    b: SourceId,
    second: ps_scan::RunSummary,
}

/// The original scanned, then the backup scanned alone.
fn scan_both(a: &Source, b: &Source, reuse: bool) -> Scanned {
    let env = env_with(opts(reuse));
    let ia = env.add(&a.root);
    completed(&env.scan(&[ia]));
    let ib = env.add(&b.root);
    let second = env.scan(&[ib]);
    completed(&second);
    Scanned {
        env,
        a: ia,
        b: ib,
        second,
    }
}

fn rows_and_metadata(
    s: &Scanned,
    id: SourceId,
) -> BTreeMap<String, (FileRecord, ps_model::Metadata)> {
    s.env
        .files(id)
        .into_iter()
        .map(|(p, r)| {
            let m = s
                .env
                .readers()
                .metadata(r.id)
                .expect("metadata")
                .expect("stored");
            (p, (facts(r), m))
        })
        .collect()
}

#[test]
fn scenario_scanning_identical_copy_takes_over_the_analysis() {
    let _g = shared();
    let p = photos();
    let a = source("laptop", &original(&p));
    let b = source("usb", &backup(&p));
    let with = scan_both(&a, &b, true);
    // Every copy took the catalogued analysis; the backup's own photo was decoded.
    assert_eq!(with.second.reused, p.len() as u64, "{:#?}", with.second);
    assert_eq!(with.second.stages.thumbed, p.len() as u64 + 1);
    assert_eq!(with.second.errors, 0);
    let originals = with.env.files(with.a);
    let copies = with.env.files(with.b);
    for (i, _) in p.iter().enumerate() {
        let o = &originals[&format!("DCIM/100CANON/IMG_{i:04}.JPG")];
        let c = copies
            .iter()
            .find(|(path, _)| path.ends_with(&format!("photo {i}.jpg")))
            .map(|(_, r)| r)
            .expect("copy");
        assert_eq!(c.stage, Stage::Thumbed);
        assert_eq!(c.identity, o.identity);
        assert!(c.hashes.is_some());
        assert_eq!(c.hashes, o.hashes);
        assert_eq!(c.preview, None);
        assert_eq!(c.colour, o.colour);
    }
    assert!(copies["Backup/new.jpg"].hashes.is_some());
    // One stored preview per content, the copies' among them.
    assert_eq!(with.env.s().thumbs().count().unwrap(), p.len() as u64 + 1);
    // The rows are exactly those a scan that decodes every file writes.
    let without = scan_both(&a, &b, false);
    assert_eq!(without.second.reused, 0);
    assert_eq!(
        rows_and_metadata(&with, with.b),
        rows_and_metadata(&without, without.b)
    );
    // An unchanged rescan reads nothing.
    with.env.instr.reset();
    let again = with.env.scan(&[]);
    completed(&again);
    assert_eq!(again.reused, 0);
    assert_eq!(with.env.instr.open_count(), 0);
}

#[test]
fn scenario_scanning_copy_keeps_the_dates_of_its_own_path() {
    let _g = shared();
    let p = photos();
    let a = source("laptop", &original(&p));
    let b = source("usb", &backup(&p));
    let s = scan_both(&a, &b, true);
    assert_eq!(s.second.reused, p.len() as u64);
    let originals = s.env.files(s.a);
    let copies = s.env.files(s.b);
    // Photo 6 has no embedded date: the original is dated by its file time, the copy by its dated folder.
    let o = &originals["DCIM/100CANON/IMG_0006.JPG"];
    let c = &copies["2019-07-04 Beach/photo 6.jpg"];
    assert_eq!(o.capture_provenance, Some(DateProvenance::FileMtime));
    assert_eq!(c.capture_provenance, Some(DateProvenance::FolderName));
    let day = ps_model::CaptureTime::from_parts(2019, 7, 4, 0, 0, 0).local_seconds * 1000;
    let ms = c.capture_ms.expect("dated");
    assert!((day..day + 86_400_000).contains(&ms), "{ms}");
    assert!(!c.capture_undated);
    // Photo 7 sits in an undated folder on both: its file time.
    assert_eq!(
        copies["Backup/old laptop/photo 7.jpg"].capture_provenance,
        Some(DateProvenance::FileMtime)
    );
    // A photo with an embedded date keeps it wherever it lies.
    let c0 = &copies["2019-07-04 Beach/photo 0.jpg"];
    assert_eq!(
        c0.capture_provenance,
        Some(DateProvenance::DateTimeOriginal)
    );
    assert_eq!(
        c0.capture_ms,
        originals["DCIM/100CANON/IMG_0000.JPG"].capture_ms
    );
    assert_eq!(
        c0.camera_model,
        originals["DCIM/100CANON/IMG_0000.JPG"].camera_model
    );
}

#[test]
fn scenario_scanning_copy_of_a_file_without_a_preview_is_decoded_itself() {
    let _g = shared();
    let none = || ScanOptions {
        decoders: Arc::new(Decoders::none()),
        ..opts(true)
    };
    let heic = ps_fixtures::heif::heif_with_transforms(HEIC, 0, None).expect("rebox");
    let a = source("phone", &[("IMG_0100.HEIC".to_owned(), heic.clone())]);
    let b = source("usb", &[("backup/IMG_0100.HEIC".to_owned(), heic)]);
    let env = env_with(none());
    let ia = env.add(&a.root);
    completed(&env.scan(&[ia]));
    let o = env.files(ia).into_values().next().expect("row");
    assert!(o.decoder_missing.is_some() && o.preview.is_some(), "{o:?}");
    let ib = env.add(&b.root);
    let s = env.scan(&[ib]);
    completed(&s);
    // Nothing to take over from a row that waits for a decoder: the copy is analysed itself and waits too.
    assert_eq!(s.reused, 0);
    let c = env.files(ib).into_values().next().expect("row");
    assert_eq!(c.identity, o.identity);
    assert_eq!(c.decoder_missing, o.decoder_missing);
    assert!(c.preview.is_some() && c.hashes.is_none());
    assert_eq!(
        env.s().thumbs().stored_kind(&c.identity.unwrap()).unwrap(),
        Some(ThumbKind::Placeholder)
    );
}

/// The row of the only file of a freshly scanned source, its catalog closed so the test can age the row.
fn scanned_one() -> (Env, FileRecord) {
    let p = photos();
    let a = source("laptop", &[("IMG_0001.JPG".to_owned(), p[0].clone())]);
    let mut env = env_with(opts(true));
    let ia = env.add(&a.root);
    completed(&env.scan(&[ia]));
    let row = env.files(ia).into_values().next().expect("row");
    env.close();
    (env, row)
}

fn donor_after(change: &str) -> (Option<ps_catalog::AnalysisDonor>, FileRecord) {
    let (env, row) = scanned_one();
    if !change.is_empty() {
        let c = rusqlite::Connection::open(ps_catalog::db::catalog_path(&env.dir)).expect("open");
        c.busy_timeout(Duration::from_secs(10)).expect("busy");
        assert_eq!(
            c.execute(&format!("UPDATE file SET {change}"), [])
                .expect("update"),
            1
        );
    }
    let cat = ps_catalog::Catalog::open_observer(&env.dir, 1).expect("observer");
    let id = row.identity.expect("identity");
    let d = cat
        .read()
        .analysis_donor(&id, "srgb", true, ps_hash::PERCEPTUAL_HASH_VERSION)
        .expect("query");
    (d, row)
}

#[test]
fn scenario_scanning_only_a_current_complete_row_is_taken_over() {
    let _g = shared();
    let (d, row) = donor_after("");
    assert_eq!(row.colour.as_deref(), Some("srgb"));
    let d = d.expect("a fresh row is taken");
    assert_eq!((d.file, d.hashes), (row.id, row.hashes));
    for change in [
        // Hashes of another algorithm version.
        "hash_version = hash_version + 1",
        // No hashes.
        "phash = NULL, dhash = NULL, hash_version = NULL",
        // Analysed before colour spaces were read; a preview that was not converted; another colour space.
        "colour = NULL",
        "colour = 'unchecked'",
        "colour = 'unconverted:srgb'",
        "colour = 'adobe_rgb'",
        // Waiting for a decoder, or for a retry after a failed decode.
        "decoder_missing = 'heif'",
        "decode_failure = '{}'",
        // A placeholder instead of pixels.
        "preview_gen = 1, preview_reason = 'unsupported_variant'",
        // Not analysed to the end.
        "stage = 2",
        // Identified by samples.
        "identity_kind = 1",
    ] {
        let (d, _) = donor_after(change);
        assert_eq!(d, None, "{change}");
    }
    // A sampled identity never asks.
    let (env, row) = scanned_one();
    let cat = ps_catalog::Catalog::open_observer(&env.dir, 1).expect("observer");
    let sampled = ContentId {
        digest: row.identity.unwrap().digest,
        kind: ContentIdKind::Sampled,
    };
    assert_eq!(
        cat.read()
            .analysis_donor(&sampled, "srgb", true, ps_hash::PERCEPTUAL_HASH_VERSION)
            .unwrap(),
        None
    );
    // A video asks for a row without hashes: a still's row is not one.
    assert_eq!(
        cat.read()
            .analysis_donor(
                &row.identity.unwrap(),
                "srgb",
                false,
                ps_hash::PERCEPTUAL_HASH_VERSION
            )
            .unwrap(),
        None
    );
}

#[test]
fn scenario_scanning_copy_whose_preview_is_not_stored_is_decoded() {
    let _g = shared();
    let p = photos();
    let a = source("laptop", &[("IMG_0001.JPG".to_owned(), p[0].clone())]);
    let b = source("usb", &[("copy.jpg".to_owned(), p[0].clone())]);
    let mut env = env_with(opts(true));
    let ia = env.add(&a.root);
    completed(&env.scan(&[ia]));
    let id = env
        .files(ia)
        .into_values()
        .next()
        .unwrap()
        .identity
        .unwrap();
    env.close();
    // The preview store lost the row (a deleted or replaced thumbs.db).
    let t = rusqlite::Connection::open(env.dir.join(ps_catalog::THUMBS_FILE)).expect("thumbs");
    t.busy_timeout(Duration::from_secs(10)).expect("busy");
    assert_eq!(t.execute("DELETE FROM thumb", []).expect("delete"), 1);
    drop(t);
    env.reopen(opts(true));
    let ib = env.add(&b.root);
    let s = env.scan(&[ib]);
    completed(&s);
    assert_eq!(s.reused, 0);
    assert_eq!(
        env.s().thumbs().stored_kind(&id).unwrap(),
        Some(ThumbKind::Image),
        "the copy's decode stored the preview again"
    );
    assert!(env.files(ib).into_values().next().unwrap().hashes.is_some());
}

#[test]
fn scenario_scanning_copy_takes_the_shot_quality_score() {
    let _g = shared();
    let p = photos();
    let a = source("laptop", &[("IMG_0001.JPG".to_owned(), p[0].clone())]);
    let b = source("usb", &[("copy.jpg".to_owned(), p[0].clone())]);
    let env = env_with(opts(true));
    let ia = env.add(&a.root);
    completed(&env.scan(&[ia]));
    let o = env.files(ia).into_values().next().unwrap();
    let scores = env.readers().shot_qualities().unwrap();
    assert!(scores.contains_key(&o.id), "scored at the end of its scan");
    // A score no computation gives: the copy's can only come from the original's row.
    let marked = ShotQuality {
        sharpness: 12345.5,
        clipped_high: 0.25,
        clipped_low: 0.5,
    };
    let w = env.s().catalog().writer();
    w.set_shot_quality(vec![(o.id, Some(marked))]).unwrap();
    w.flush().unwrap();
    let ib = env.add(&b.root);
    let s = env.scan(&[ib]);
    completed(&s);
    assert_eq!(s.reused, 1);
    let c = env.files(ib).into_values().next().unwrap();
    assert_eq!(
        env.readers().shot_qualities().unwrap().get(&c.id),
        Some(&marked)
    );
}

//! `rescan-walk-error-guard`: a folder the walk could not read marks nothing under it missing; the summary names
//! it; a failed comparison or flush leaves the run incomplete instead of only being logged.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use common::*;
use ps_model::{FileId, PhotoClass, SourceId, Stage};
use ps_scan::walk::{WalkOptions, walk};
use ps_scan::{Control, Faults, RunSummary, ScanOptions, SourceFs};

struct Fixture {
    _tmp: tempfile::TempDir,
    /// The root as the scanner opens it (canonical): the instrumented layer is told these paths.
    root: PathBuf,
    env: Env,
    id: SourceId,
}

/// drive-c of the corpus copied to a temp folder, added and scanned once.
fn scanned(opts: ScanOptions) -> Fixture {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("drive-c");
    copy_tree(&corpus().root.join("drive-c"), &root);
    let env = env_with(opts);
    let id = env.add(&root);
    completed(&env.scan(&[id]));
    env.instr.reset();
    let root = env.root(id);
    Fixture {
        _tmp: tmp,
        root,
        env,
        id,
    }
}

fn top(rel: &str) -> Option<&str> {
    rel.split_once('/').map(|(t, _)| t)
}

/// Thumbed photos of the fixture inside a top-level folder, by path (sorted).
fn photos(f: &Fixture) -> Vec<String> {
    f.env
        .files(f.id)
        .into_iter()
        .filter(|(p, r)| {
            r.stage == Stage::Thumbed && r.class == Some(PhotoClass::Photo) && top(p).is_some()
        })
        .map(|(p, _)| p)
        .collect()
}

/// Two top-level folders that hold photos.
fn two_folders(f: &Fixture) -> (String, String) {
    let tops: BTreeSet<String> = photos(f)
        .iter()
        .filter_map(|p| top(p).map(str::to_owned))
        .collect();
    let mut it = tops.into_iter();
    (
        it.next().expect("a folder"),
        it.next().expect("two folders"),
    )
}

/// Present catalogued files at or under `folder`.
fn under(f: &Fixture, folder: &str) -> Vec<String> {
    f.env
        .files(f.id)
        .into_iter()
        .filter(|(p, r)| top(p) == Some(folder) && r.missing_since_ms.is_none())
        .map(|(p, _)| p)
        .collect()
}

fn memberships(f: &Fixture) -> Vec<(FileId, Vec<FileId>, Vec<FileId>)> {
    let mut m = f.env.readers().group_memberships().expect("memberships");
    m.sort();
    m
}

fn missing(f: &Fixture) -> Vec<String> {
    f.env
        .files(f.id)
        .into_iter()
        .filter(|(_, r)| r.missing_since_ms.is_some())
        .map(|(p, _)| p)
        .collect()
}

fn stored(f: &Fixture) -> RunSummary {
    let run = f.env.s().runs().expect("runs").pop().expect("a run");
    RunSummary::from_json(&run.stats).expect("stored summary")
}

#[test]
fn walk_reports_what_it_could_not_read() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().to_path_buf();
    for rel in ["a/x.jpg", "a/deep/z.jpg", "b/y.jpg", "c.jpg", "d/w.jpg"] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        ps_fixtures::scratch::write(path, b"not a photo").expect("write");
    }
    let (fs, instr) = SourceFs::instrumented();
    instr.deny_list(&root.join("a"));
    instr.deny_entry(&root.join("c.jpg"));
    instr.deny_entry(&root.join("d"));
    let out = walk(&fs, &root, WalkOptions::default(), &Control::new(), |_| {}).expect("walk");
    let listed: Vec<String> = out
        .entries
        .iter()
        .map(|e| e.path.display().into_owned())
        .collect();
    assert_eq!(listed, ["b/y.jpg"]);
    let unread: BTreeSet<String> = out
        .unread
        .iter()
        .map(|p| p.display().into_owned())
        .collect();
    assert_eq!(
        unread,
        ["a", "c.jpg", "d"].into_iter().map(str::to_owned).collect()
    );
    assert!(!out.unread_root);
    assert_eq!(out.errors.len(), 3, "{:?}", out.errors);
    // Everything reads again.
    instr.allow_listings();
    let out = walk(&fs, &root, WalkOptions::default(), &Control::new(), |_| {}).expect("walk");
    assert_eq!(out.entries.len(), 5);
    assert!(out.unread.is_empty() && out.errors.is_empty());
}

#[test]
fn scenario_incremental_rescan_unreadable_folder_keeps_its_files() {
    let _g = shared();
    let f = scanned(ScanOptions::default());
    let (folder, other) = two_folders(&f);
    let inside = under(&f, &folder);
    let before = f.env.files(f.id);
    let groups = memberships(&f);
    assert!(!groups.is_empty(), "the corpus has duplicate groups");

    // Nothing changed on disk; the folder just cannot be listed.
    f.env.instr.deny_list(&f.root.join(&folder));
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(s.diff.missing, 0, "{:?}", s.diff);
    assert_eq!(s.diff.unread, inside.len() as u64, "{:?}", s.diff);
    assert_eq!(
        s.diff.unchanged + s.diff.unread,
        before.len() as u64,
        "every row is unchanged or not read: {:?}",
        s.diff
    );
    assert_eq!(missing(&f), Vec::<String>::new());
    assert_eq!(memberships(&f), groups, "groups and keepers unchanged");
    assert_eq!(f.env.instr.open_count(), 0, "no file read");
    assert!(s.incomplete_sources.is_empty(), "{s:?}");
    let after = f.env.files(f.id);
    for rel in &inside {
        assert_eq!(normalized(&after[rel]), normalized(&before[rel]), "{rel}");
    }

    // A file removed from a folder that was read is still found missing.
    let gone = under(&f, &other).into_iter().next().expect("a file");
    ps_fixtures::scratch::remove(f.root.join(&gone)).expect("remove");
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(s.diff.missing, 1, "{:?}", s.diff);
    assert_eq!(s.diff.unread, inside.len() as u64);
    assert_eq!(missing(&f), vec![gone]);
}

#[test]
fn scenario_incremental_rescan_entry_that_could_not_be_examined_keeps_its_files() {
    let _g = shared();
    let f = scanned(ScanOptions::default());
    let (folder, other) = two_folders(&f);
    let inside = under(&f, &folder);
    let single = under(&f, &other).into_iter().next().expect("a file");
    let total = f.env.files(f.id).len() as u64;
    // The folder's own entry (everything under it is unknown) and one file of another folder.
    f.env.instr.deny_entry(&f.root.join(&folder));
    f.env.instr.deny_entry(&f.root.join(&single));
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(s.diff.unread, inside.len() as u64 + 1, "{:?}", s.diff);
    assert_eq!(s.diff.missing, 0);
    assert_eq!(s.diff.unchanged, total - s.diff.unread, "the rest compared");
    assert_eq!(missing(&f), Vec::<String>::new());
    assert_eq!(s.sources[0].walk_errors, 2);
}

#[test]
fn scenario_incremental_rescan_copy_of_a_file_under_an_unread_folder_is_not_a_move() {
    let _g = shared();
    let f = scanned(ScanOptions::default());
    let (folder, _) = two_folders(&f);
    let rel = photos(&f)
        .into_iter()
        .find(|p| top(p) == Some(folder.as_str()))
        .expect("a photo in the folder");
    let rec = f.env.files(f.id)[&rel].clone();
    std::fs::create_dir_all(f.root.join("Copied Here")).expect("mkdir");
    let to = "Copied Here/copy.jpg";
    ps_fixtures::scratch::copy(f.root.join(&rel), f.root.join(to)).expect("copy");
    f.env.instr.deny_list(&f.root.join(&folder));
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(
        (s.diff.new, s.diff.moved, s.diff.missing),
        (1, 0, 0),
        "{:?}",
        s.diff
    );
    let files = f.env.files(f.id);
    let kept = &files[&rel];
    assert_eq!(
        kept.id, rec.id,
        "the row under the unread folder is the same row"
    );
    assert!(kept.missing_since_ms.is_none());
    let copy = &files[to];
    assert_ne!(copy.id, rec.id, "the copy is a new file");
    assert_eq!(copy.identity, rec.identity);
}

#[test]
fn scenario_incremental_rescan_later_clean_scan_marks_truly_missing_files() {
    let _g = shared();
    let f = scanned(ScanOptions::default());
    let (folder, _) = two_folders(&f);
    let gone = under(&f, &folder).into_iter().next().expect("a file");
    ps_fixtures::scratch::remove(f.root.join(&gone)).expect("remove");
    f.env.instr.deny_list(&f.root.join(&folder));
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(s.diff.missing, 0, "not known to be gone yet: {:?}", s.diff);
    assert!(f.env.files(f.id)[&gone].missing_since_ms.is_none());
    // The folder reads again.
    f.env.instr.allow_listings();
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!((s.diff.missing, s.diff.unread), (1, 0), "{:?}", s.diff);
    assert_eq!(missing(&f), vec![gone]);
    assert!(s.sources[0].unread.is_empty());
}

#[test]
fn scenario_incremental_rescan_failed_comparison_marks_the_source_incomplete() {
    let _g = shared();
    let faults = Faults::default();
    let f = scanned(ScanOptions {
        faults: faults.clone(),
        ..ScanOptions::default()
    });
    let (folder, _) = two_folders(&f);
    let gone = under(&f, &folder).into_iter().next().expect("a file");
    ps_fixtures::scratch::remove(f.root.join(&gone)).expect("remove");
    faults.fail_diffs(1);
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert_eq!(s.incomplete_sources, vec![f.id], "{s:?}");
    assert!(s.sources[0].incomplete);
    assert_eq!(s.problems.len(), 1, "{:?}", s.problems);
    assert!(
        s.problems[0].contains("comparing source"),
        "{:?}",
        s.problems
    );
    assert_eq!(missing(&f), Vec::<String>::new(), "nothing marked missing");
    let kept = stored(&f);
    assert_eq!(kept.incomplete_sources, vec![f.id], "stored with the run");
    assert_eq!(kept.problems, s.problems);
    // The run is resumable, and the resumed run finds what is gone.
    let run = f.env.s().runs().expect("runs").pop().expect("run").id;
    f.env.s().resume_run(run).expect("resume");
    let s = f.env.s().wait().expect("summary");
    completed(&s);
    assert!(
        s.incomplete_sources.is_empty() && s.problems.is_empty(),
        "{s:?}"
    );
    assert_eq!(missing(&f), vec![gone]);
}

#[test]
fn scenario_incremental_rescan_failed_flush_marks_the_run_incomplete() {
    let _g = shared();
    let faults = Faults::default();
    let f = scanned(ScanOptions {
        faults: faults.clone(),
        ..ScanOptions::default()
    });
    // The flush of the results fails: the stored summary says so.
    faults.fail_flushes(0, 1);
    let s = f.env.scan(&[f.id]);
    assert_eq!(s.incomplete_sources, vec![f.id], "{s:?}");
    assert!(
        s.problems
            .iter()
            .any(|p| p.contains("writing the scan's results")),
        "{:?}",
        s.problems
    );
    let kept = stored(&f);
    assert_eq!(kept.incomplete_sources, vec![f.id]);
    assert_eq!(kept.problems, s.problems);
    // The flush that stores the summary fails: the returned summary says so.
    faults.fail_flushes(1, 1);
    let s = f.env.scan(&[f.id]);
    assert_eq!(s.incomplete_sources, vec![f.id], "{s:?}");
    assert!(s.sources.iter().all(|x| x.incomplete));
    assert!(
        s.problems
            .iter()
            .any(|p| p.contains("storing the scan's summary")),
        "{:?}",
        s.problems
    );
    // A run without failures is complete again.
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert!(
        s.incomplete_sources.is_empty() && s.problems.is_empty(),
        "{s:?}"
    );
}

#[test]
fn scenario_scan_progress_summary_names_the_folders_not_read() {
    let _g = shared();
    let f = scanned(ScanOptions::default());
    let (a, b) = two_folders(&f);
    f.env.instr.deny_list(&f.root.join(&a));
    f.env.instr.deny_list(&f.root.join(&b));
    let s = f.env.scan(&[f.id]);
    completed(&s);
    let mut named = s.sources[0].unread.clone();
    named.sort();
    assert_eq!(named, vec![a.clone(), b.clone()]);
    assert_eq!(s.sources[0].walk_errors, 2);
    assert_eq!(
        s.diff.unread,
        (under(&f, &a).len() + under(&f, &b).len()) as u64
    );
    let kept = stored(&f);
    assert_eq!(
        kept.sources[0].unread, s.sources[0].unread,
        "stored with the run"
    );
    let json = kept.to_json();
    assert_eq!(
        json["sources"][0]["unread"].as_array().map(Vec::len),
        Some(2)
    );
    // Every folder read: none named.
    f.env.instr.allow_listings();
    let s = f.env.scan(&[f.id]);
    completed(&s);
    assert!(s.sources[0].unread.is_empty());
    assert_eq!((s.sources[0].walk_errors, s.diff.unread), (0, 0));
    assert!(s.to_json()["sources"][0].get("unread").is_none());
}

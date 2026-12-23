//! A keeper on an offline source is read from a byte-identical copy on an online source (ADR-0140): the plan
//! says which copy is read, the ledger records it, sets stay whole, sampled identities and lesser copies are
//! never substituted, and unavailable files name the drives to connect.

mod common;

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::*;
use ps_export::{
    BundleKind, CopyRef, DispositionFacts, ExecConfig, ExportInput, ExportUnit, FileFacts,
    FsLibrary, GroupFacts, KeeperFile, Ledger, MemoryLedger, NoHooks, Plan, PlannedAction,
    ProfileSettings, check_library, derive_dispositions, execute, plan, report,
};
use ps_model::{ContentId, Disposition, ExportProfile, FileId, GroupId, LedgerState, PhotoClass};

fn lightroom() -> ProfileSettings {
    ProfileSettings::defaults(ExportProfile::Lightroom)
}

fn google() -> ProfileSettings {
    ProfileSettings::defaults(ExportProfile::GooglePhotos)
}

fn apple() -> ProfileSettings {
    ProfileSettings::defaults(ExportProfile::ApplePhotos)
}

fn copy_ref(f: &KeeperFile) -> CopyRef {
    CopyRef {
        file: f.file,
        source: f.source,
        rel_path: f.rel_path.clone(),
        content: Some(f.content),
        read_from: None,
    }
}

/// A group unit: keeper_set exported, others members too.
fn group_unit(g: i64, keeper_set: Vec<KeeperFile>, others: &[&KeeperFile]) -> ExportUnit {
    let mut u = unit(keeper_set);
    u.group = Some(GroupId(g));
    u.keeper_reasons = vec!["largest pixel dimensions".into()];
    for o in others {
        u.copies.push(copy_ref(o));
    }
    u
}

fn gone(root: &std::path::Path) -> PathBuf {
    let mut p = root.as_os_str().to_owned();
    p.push(".unplugged");
    PathBuf::from(p)
}

/// Unplug source i: it reads offline and its folder is really gone, so nothing can be read from it.
fn unplug(s: &mut Sources, i: usize) {
    let root = s.sources[i].root.clone();
    fs::rename(&root, gone(&root)).expect("unplug");
    s.sources[i].online = false;
}

fn replug(s: &mut Sources, i: usize) {
    let root = s.sources[i].root.clone();
    fs::rename(gone(&root), &root).expect("replug");
    s.sources[i].online = true;
}

fn plan_of(
    input: &ExportInput,
    lib: &std::path::Path,
    ledger: &MemoryLedger,
    st: ProfileSettings,
) -> Plan {
    let rows = ledger.entries().expect("rows");
    plan(input, &rows, lib, &FsLibrary::new(lib), st).expect("plan")
}

fn run_plan(p: &Plan, input: &ExportInput, ledger: &mut MemoryLedger) -> ps_export::ExportReport {
    execute(
        p,
        input,
        ledger,
        &ExecConfig::default(),
        &NoHooks,
        &AtomicBool::new(false),
    )
    .expect("export")
}

fn facts_of(f: &KeeperFile) -> FileFacts {
    FileFacts {
        file: f.file,
        source: f.source,
        rel_path: f.rel_path.clone(),
        size: f.size,
        content: Some(f.content),
        class: Some(PhotoClass::Photo),
        unreadable: false,
        missing: false,
        user_excluded: false,
        quarantined: None,
        damaged: false,
        not_picked: false,
    }
}

/// The keeper on drive-0 (unplugged), a byte-identical copy under another name and time on drive-1 and a
/// resized copy on drive-1.
struct Offline {
    s: Sources,
    keeper: KeeperFile,
    copy: KeeperFile,
    small: KeeperFile,
    data: Vec<u8>,
    input: ExportInput,
}

fn offline_keeper(tag: &str) -> Offline {
    let mut s = Sources::new(tag, 2);
    let data = bytes(11, 20_000);
    let keeper = s.add(
        0,
        "DCIM/IMG_0001.JPG",
        &data,
        1_500_000_000,
        day(2019, 7, 4),
    );
    let copy = s.add(
        1,
        "Backup/Copy of IMG_0001.JPG",
        &data,
        1_600_000_000,
        day(2019, 7, 4),
    );
    let small = s.add(
        1,
        "Web/IMG_0001 small.jpg",
        &bytes(12, 4_000),
        1_600_000_000,
        day(2019, 7, 4),
    );
    s.sources[0].label = Some("Backup 2014".into());
    unplug(&mut s, 0);
    let input = s.input(vec![group_unit(1, vec![keeper.clone()], &[&copy, &small])]);
    Offline {
        s,
        keeper,
        copy,
        small,
        data,
        input,
    }
}

#[test]
fn scenario_export_identical_online_copy_is_read() {
    let o = offline_keeper("oc-read");
    let lib = o.s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&o.input, &lib, &ledger, google());
    assert!(p.unavailable.is_empty(), "{:?}", p.unavailable);
    assert_eq!(p.totals.files, 1);
    assert_eq!(p.totals.substituted, 1);
    let f = p.files().next().expect("planned file");
    assert_eq!(f.action, PlannedAction::Copy);
    // The file read is the copy; what it stands for is the keeper.
    assert_eq!(f.file, o.copy.file);
    assert_eq!(f.source, o.copy.source);
    assert!(
        f.source_path
            .ends_with("drive-1/Backup/Copy of IMG_0001.JPG")
    );
    let k = f.instead_of.as_ref().expect("names the keeper");
    assert_eq!(k.file, o.keeper.file);
    assert_eq!(k.source, o.keeper.source);
    assert_eq!(k.source_name, "drive-0");
    assert_eq!(k.volume_label.as_deref(), Some("Backup 2014"));
    assert!(k.source_path.ends_with("drive-0/DCIM/IMG_0001.JPG"));
    assert_eq!(k.drive().display(), "\"Backup 2014\" (drive-0)");
    // The keeper's name, folder and file time.
    assert_eq!(f.target.display(), "2019/2019-07-04/IMG_0001.JPG");
    assert_eq!(f.mtime_ns, o.keeper.mtime_ns);
    assert_eq!(f.content, o.keeper.content);
    assert_eq!(
        p.substituted_by_drive()
            .iter()
            .map(|(d, n)| (d.name.as_str(), *n))
            .collect::<Vec<_>>(),
        vec![("drive-0", 1)]
    );

    // drive-0 does not exist: the export can only have read drive-1.
    let r = run_plan(&p, &o.input, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.copied, 1);
    let out = lib.join("2019/2019-07-04/IMG_0001.JPG");
    assert_eq!(fs::read(&out).expect("library copy"), o.data);
    assert_eq!(mtime_ns(&out), o.keeper.mtime_ns);
    assert_ne!(o.keeper.mtime_ns, o.copy.mtime_ns);
    let rows = ledger.entries().expect("rows");
    let done: Vec<_> = rows
        .iter()
        .filter(|e| e.state == LedgerState::Done && e.is_exported_file())
        .collect();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].file, o.copy.file, "the ledger names the file read");
    assert_eq!(done[0].content, o.keeper.content);
    assert_eq!(
        done[0].full_hash,
        Some(o.keeper.content.digest),
        "the verified full hash is the keeper's identity"
    );
    // The copy that was read is untouched.
    assert_eq!(
        fs::read(o.s.sources[1].root.join("Backup/Copy of IMG_0001.JPG")).expect("copy"),
        o.data
    );
}

#[test]
fn scenario_export_lesser_online_copy_is_not_read() {
    let mut s = Sources::new("oc-lesser", 2);
    let keeper = s.add(0, "IMG_2.JPG", &bytes(21, 9_000), 0, day(2020, 1, 1));
    let small = s.add(1, "IMG_2 small.JPG", &bytes(22, 2_000), 0, day(2020, 1, 1));
    unplug(&mut s, 0);
    let input = s.input(vec![group_unit(1, vec![keeper.clone()], &[&small])]);
    let lib = s.library();
    let p = plan_of(&input, &lib, &MemoryLedger::new(), google());
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.substituted, 0);
    assert_eq!(p.unavailable.len(), 1);
    let u = &p.unavailable[0];
    assert_eq!(u.file, keeper.file);
    assert!(!u.readable);
    assert!(u.also_on.is_empty());
    assert!(p.bundles.is_empty());
}

#[test]
fn scenario_export_sampled_identity_is_not_substituted() {
    let mut s = Sources::new("oc-sampled", 2);
    let data = bytes(31, 5_000);
    let mut keeper = s.add(0, "VID_3.MP4", &data, 0, day(2020, 2, 2));
    let mut copy = s.add(1, "VID_3.MP4", &data, 0, day(2020, 2, 2));
    // What the catalog holds for a file over 256 MB: a sampled identity, equal for both.
    let sampled = ContentId::sampled([7; 32]);
    keeper.content = sampled;
    copy.content = sampled;
    unplug(&mut s, 0);
    let input = s.input(vec![group_unit(1, vec![keeper.clone()], &[&copy])]);
    let lib = s.library();
    let p = plan_of(&input, &lib, &MemoryLedger::new(), google());
    assert_eq!(p.totals.files + p.totals.adopted, 0);
    assert_eq!(p.totals.substituted, 0);
    assert_eq!(p.unavailable.len(), 1);
    assert_eq!(p.unavailable[0].file, keeper.file);
    // Not even named as "also on": equal sampled identities are not proof of equal bytes.
    assert!(p.unavailable[0].also_on.is_empty());
}

#[test]
fn scenario_export_unavailable_file_names_the_drives_to_connect() {
    let mut s = Sources::new("oc-drives", 3);
    let data = bytes(41, 8_000);
    let keeper = s.add(0, "IMG_4.JPG", &data, 0, day(2020, 3, 3));
    let twin = s.add(1, "Old/IMG_4.JPG", &data, 0, day(2020, 3, 3));
    let small = s.add(2, "IMG_4 small.JPG", &bytes(42, 900), 0, day(2020, 3, 3));
    s.sources[0].label = Some("Backup 2014".into());
    unplug(&mut s, 0);
    unplug(&mut s, 1);
    let input = s.input(vec![group_unit(1, vec![keeper.clone()], &[&twin, &small])]);
    let lib = s.library();
    let p = plan_of(&input, &lib, &MemoryLedger::new(), google());
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.unavailable, 1);
    let u = &p.unavailable[0];
    assert_eq!(u.source_name, "drive-0");
    assert_eq!(u.volume_label.as_deref(), Some("Backup 2014"));
    assert_eq!(u.drive().display(), "\"Backup 2014\" (drive-0)");
    assert_eq!(
        u.also_on.iter().map(|d| d.display()).collect::<Vec<_>>(),
        vec!["drive-1".to_owned()]
    );
    assert_eq!(
        p.drives_to_connect()
            .iter()
            .map(|(d, n)| (d.display(), *n))
            .collect::<Vec<_>>(),
        vec![
            ("\"Backup 2014\" (drive-0)".to_owned(), 1),
            ("drive-1".to_owned(), 1)
        ]
    );
    let json = serde_json::to_value(&p.unavailable).expect("json");
    assert_eq!(json[0]["volume_label"], "Backup 2014");
    assert_eq!(json[0]["also_on"][0]["name"], "drive-1");
}

#[test]
fn scenario_export_manifest_names_the_copy_read_and_the_keeper() {
    let o = offline_keeper("oc-manifest");
    let lib = o.s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&o.input, &lib, &ledger, lightroom());
    assert_eq!(p.totals.sidecars, 1);
    let r = run_plan(&p, &o.input, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    let recs = ps_export::manifest::read_manifest(&lib).expect("manifest");
    assert_eq!(recs.len(), 1);
    let m = &recs[0];
    let norm = |p: &str| p.replace('\\', "/");
    assert!(norm(&m.source_path).ends_with("drive-1/Backup/Copy of IMG_0001.JPG"));
    assert!(
        norm(m.instead_of.as_deref().expect("keeper named")).ends_with("drive-0/DCIM/IMG_0001.JPG")
    );
    assert_eq!(m.file_id, o.copy.file.0);
    assert_eq!(m.content_id, o.keeper.content.to_hex());
    assert_eq!(m.library_path, "2019/2019-07-04/IMG_0001.JPG");
    for want in [
        "drive-0/DCIM/IMG_0001.JPG",
        "drive-1/Backup/Copy of IMG_0001.JPG",
        "drive-1/Web/IMG_0001 small.jpg",
    ] {
        assert!(
            m.source_paths.iter().any(|p| norm(p).ends_with(want)),
            "{want} in {:?}",
            m.source_paths
        );
    }
    let xmp = norm(&fs::read_to_string(lib.join("2019/2019-07-04/IMG_0001.xmp")).expect("sidecar"));
    assert!(xmp.contains("drive-0/DCIM/IMG_0001.JPG"), "{xmp}");
    assert!(xmp.contains("drive-1/Backup/Copy of IMG_0001.JPG"), "{xmp}");
    // A record without the field (every record written before) still parses.
    let old = serde_json::to_string(&ps_export::manifest::ManifestRecord {
        instead_of: None,
        ..m.clone()
    })
    .expect("json");
    assert!(!old.contains("instead_of"));
}

#[test]
fn scenario_export_changed_copy_fails_verification() {
    let o = offline_keeper("oc-changed");
    let lib = o.s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&o.input, &lib, &ledger, google());
    assert_eq!(p.totals.substituted, 1);
    // Same size, other bytes: no longer the keeper's content.
    fs::write(
        o.s.sources[1].root.join("Backup/Copy of IMG_0001.JPG"),
        bytes(999, o.data.len()),
    )
    .expect("change the copy");
    let r = run_plan(&p, &o.input, &mut ledger);
    assert_eq!(r.copied, 0);
    assert_eq!(r.failed.len(), 1, "{:?}", r.failed);
    assert!(
        r.failed[0].error.contains("hash mismatch"),
        "{:?}",
        r.failed
    );
    assert!(!lib.join("2019/2019-07-04/IMG_0001.JPG").exists());
    assert!(!lib.join("2019/2019-07-04/IMG_0001.JPG.ps-partial").exists());
    let rows = ledger.entries().expect("rows");
    assert!(
        rows.iter().all(|e| e.state != LedgerState::Done),
        "{rows:?}"
    );
}

#[test]
fn scenario_export_export_again_after_the_drive_returns_copies_nothing() {
    let mut o = offline_keeper("oc-again");
    let lib = o.s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&o.input, &lib, &ledger, lightroom());
    let r = run_plan(&p, &o.input, &mut ledger);
    assert_eq!((r.copied, r.sidecars), (1, 1));
    let before = snapshot(&lib, &[]);

    // Still offline: nothing to do, nothing unavailable.
    let p = plan_of(&o.input, &lib, &ledger, lightroom());
    assert_eq!(
        p.totals.files + p.totals.adopted + p.totals.sidecars,
        0,
        "{:?}",
        p.totals
    );
    assert_eq!(p.totals.already_exported, 1);
    assert_eq!(p.totals.unavailable, 0);

    // The drive is back.
    replug(&mut o.s, 0);
    o.input.sources = o.s.sources.clone();
    let p = plan_of(&o.input, &lib, &ledger, lightroom());
    assert_eq!(
        p.totals.files + p.totals.adopted + p.totals.sidecars,
        0,
        "{:?}",
        p.totals
    );
    assert_eq!(p.totals.substituted, 0);
    assert_eq!(p.totals.already_exported, 1);
    assert_eq!(p.already_exported[0].file, o.keeper.file);
    assert!(p.files().all(|f| f.instead_of.is_none()));
    let r = run_plan(&p, &o.input, &mut ledger);
    assert_eq!(r.copied + r.adopted + r.sidecars, 0);
    assert_eq!(snapshot(&lib, &[]), before, "the library is unchanged");
}

/// A RAW+JPEG keeper set on drive-0 (unplugged); copies of the files as asked for.
fn offline_pair(tag: &str, raw_copy: bool) -> (Sources, [KeeperFile; 2], ExportInput) {
    let mut s = Sources::new(tag, 3);
    let raw_data = bytes(51, 30_000);
    let jpg_data = bytes(52, 6_000);
    let raw = s.add(0, "DCIM/IMG_7.DNG", &raw_data, 0, day(2021, 5, 5));
    let jpg = s.add(0, "DCIM/IMG_7.JPG", &jpg_data, 0, day(2021, 5, 5));
    let jpg2 = s.add(2, "Phone/IMG_7.JPG", &jpg_data, 0, day(2021, 5, 5));
    let mut u = group_unit(1, vec![raw.clone(), jpg.clone()], &[&jpg2]);
    if raw_copy {
        let raw2 = s.add(1, "Raw backup/IMG_7.DNG", &raw_data, 0, day(2021, 5, 5));
        u.copies.push(copy_ref(&raw2));
    }
    unplug(&mut s, 0);
    let input = s.input(vec![u]);
    (s, [raw, jpg], input)
}

#[test]
fn scenario_export_pair_files_read_from_their_own_copies() {
    let (s, [raw, jpg], input) = offline_pair("oc-pair", true);
    let lib = s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&input, &lib, &ledger, lightroom());
    assert!(p.unavailable.is_empty());
    assert_eq!(p.bundles.len(), 1);
    assert_eq!(p.bundles[0].kind, BundleKind::KeeperSet);
    assert_eq!(p.totals.substituted, 2);
    let by: HashMap<FileId, _> = p
        .files()
        .map(|f| (f.instead_of.as_ref().expect("substituted").file, f))
        .collect();
    assert_eq!(by[&raw.file].source, s.sources[1].id);
    assert_eq!(by[&jpg.file].source, s.sources[2].id);
    assert_eq!(by[&raw.file].target.display(), "2021/2021-05-05/IMG_7.DNG");
    assert_eq!(by[&jpg.file].target.display(), "2021/2021-05-05/IMG_7.JPG");
    let r = run_plan(&p, &input, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.copied, 2);
    assert_eq!(
        fs::read(lib.join("2021/2021-05-05/IMG_7.DNG")).expect("raw"),
        bytes(51, 30_000)
    );
    assert_eq!(
        fs::read(lib.join("2021/2021-05-05/IMG_7.JPG")).expect("jpg"),
        bytes(52, 6_000)
    );
    assert!(lib.join("2021/2021-05-05/IMG_7.xmp").is_file());
}

#[test]
fn scenario_export_pair_with_one_unreadable_file_stays_unavailable() {
    let (s, [raw, jpg], input) = offline_pair("oc-half", false);
    let lib = s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&input, &lib, &ledger, lightroom());
    assert!(p.bundles.is_empty(), "{:?}", p.bundles);
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.unavailable, 2);
    let by: HashMap<FileId, _> = p.unavailable.iter().map(|u| (u.file, u)).collect();
    assert!(!by[&raw.file].readable);
    assert!(by[&jpg.file].readable, "the JPEG only waits for its RAW");
    assert_eq!(
        p.drives_to_connect()
            .iter()
            .map(|(d, n)| (d.display(), *n))
            .collect::<Vec<_>>(),
        vec![("drive-0".to_owned(), 1)]
    );
    let r = run_plan(&p, &input, &mut ledger);
    assert_eq!(r.copied, 0);
    assert!(!lib.join("2021").exists(), "half a pair is never exported");
}

#[test]
fn scenario_export_live_photo_read_from_identical_copies() {
    let mut s = Sources::new("oc-live", 2);
    let still_data = bytes(61, 7_000);
    let video_data = bytes(62, 40_000);
    let mut still = s.add(0, "DCIM/IMG_9.HEIC", &still_data, 0, day(2022, 6, 6));
    let mut video = s.add(0, "DCIM/IMG_9.MOV", &video_data, 0, day(2022, 6, 6));
    still.content_identifier = Some("CID-LIVE-9".into());
    video.content_identifier = Some("CID-LIVE-9".into());
    let still2 = s.add(1, "Import/IMG_9 (1).HEIC", &still_data, 0, day(2022, 6, 6));
    let video2 = s.add(1, "Import/IMG_9 (1).MOV", &video_data, 0, day(2022, 6, 6));
    unplug(&mut s, 0);
    let input = s.input(vec![
        group_unit(1, vec![still.clone()], &[&still2]),
        group_unit(2, vec![video.clone()], &[&video2]),
    ]);
    let lib = s.library();
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&input, &lib, &ledger, apple());
    assert!(p.unavailable.is_empty(), "{:?}", p.unavailable);
    assert_eq!(p.bundles.len(), 1);
    assert_eq!(p.bundles[0].kind, BundleKind::LivePhoto);
    assert_eq!(p.totals.substituted, 2);
    assert!(p.files().all(|f| f.source == s.sources[1].id));
    let mut t: Vec<String> = p.files().map(|f| f.target.display().into_owned()).collect();
    t.sort();
    assert_eq!(
        t,
        vec!["2022/2022-06-06/IMG_9.HEIC", "2022/2022-06-06/IMG_9.MOV"]
    );
    let r = run_plan(&p, &input, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.copied, 2);

    // Only the still has a copy: the pair stays together and unavailable.
    let half = ExportInput {
        sources: input.sources.clone(),
        units: vec![
            group_unit(1, vec![still.clone()], &[&still2]),
            group_unit(2, vec![video.clone()], &[]),
        ],
    };
    let p = plan_of(&half, &lib, &MemoryLedger::new(), apple());
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.unavailable, 2);
}

#[test]
fn scenario_export_upgrade_reads_an_identical_copy_of_an_offline_keeper() {
    let mut s = Sources::new("oc-upgrade", 3);
    let jpg = s.add(
        0,
        "Export/IMG_1234.JPG",
        &bytes(1, 3_000),
        0,
        day(2019, 7, 4),
    );
    let heic_data = bytes(2, 9_000);
    let heic = s.add(1, "DCIM/IMG_1234.HEIC", &heic_data, 0, day(2019, 7, 4));
    let heic2 = s.add(2, "Mirror/IMG_1234.HEIC", &heic_data, 0, day(2019, 7, 4));
    let lib = s.library();
    let mut ledger = MemoryLedger::new();
    let before = s.input(vec![group_unit(1, vec![jpg.clone()], &[])]);
    let p = plan_of(&before, &lib, &ledger, lightroom());
    assert_eq!(run_plan(&p, &before, &mut ledger).copied, 1);

    unplug(&mut s, 1);
    let after = s.input(vec![group_unit(1, vec![heic.clone()], &[&jpg, &heic2])]);
    // Without upgrade: covered, nothing copied, nothing unavailable.
    let p = plan_of(&after, &lib, &ledger, lightroom());
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.better_copies, 1);
    assert!(p.unavailable.is_empty());
    // With upgrade: the original's bytes come from the mirror.
    let p = plan_of(&after, &lib, &ledger, lightroom().with_upgrade(true));
    assert!(p.unavailable.is_empty(), "{:?}", p.unavailable);
    assert_eq!(p.totals.files, 1);
    let f = p.files().next().expect("file");
    assert_eq!(f.file, heic2.file);
    assert_eq!(f.instead_of.as_ref().map(|k| k.file), Some(heic.file));
    assert_eq!(f.target.display(), "2019/2019-07-04/IMG_1234.HEIC");
    assert_eq!(
        p.bundles[0]
            .better_copy_of
            .iter()
            .map(|p| p.display().into_owned())
            .collect::<Vec<_>>(),
        vec!["2019/2019-07-04/IMG_1234.JPG"]
    );
    let r = run_plan(&p, &after, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.copied, 1);
    assert_eq!(
        fs::read(lib.join("2019/2019-07-04/IMG_1234.HEIC")).expect("better copy"),
        heic_data
    );

    // No identical online copy: the better copy waits, the group stays covered.
    let alone = s.input(vec![group_unit(1, vec![heic.clone()], &[&jpg])]);
    let mut first = MemoryLedger::new();
    let lib2 = s.dir.path().join("library-2");
    let p = plan_of(&before, &lib2, &first, lightroom());
    run_plan(&p, &before, &mut first);
    let p = plan_of(&alone, &lib2, &first, lightroom().with_upgrade(true));
    assert_eq!(p.totals.files, 0);
    assert_eq!(p.totals.unavailable, 1);
    assert_eq!(p.totals.better_copies, 1);
}

#[test]
fn scenario_completion_report_keeper_and_the_copy_read_are_both_accounted_for() {
    let o = offline_keeper("oc-report");
    let lib = o.s.library();
    let mut ledger = MemoryLedger::new();
    let files = vec![facts_of(&o.keeper), facts_of(&o.copy), facts_of(&o.small)];
    let groups = vec![GroupFacts {
        members: vec![o.keeper.file, o.copy.file, o.small.file],
        keeper_set: vec![o.keeper.file],
        ..GroupFacts::default()
    }];
    let derive = |ledger: &MemoryLedger| {
        let rows = ledger.entries().expect("rows");
        let checks = check_library(&lib, &rows, true);
        let d = derive_dispositions(&DispositionFacts {
            files: &files,
            groups: &groups,
            ledger: &rows,
            checks: &checks,
        });
        let rep = report(&files, &d, &checks);
        (d, rep)
    };
    // Before the export everything is pending.
    let (d, _) = derive(&ledger);
    assert!(d.iter().all(|x| x.disposition == Disposition::Pending));

    let p = plan_of(&o.input, &lib, &ledger, google());
    let r = run_plan(&p, &o.input, &mut ledger);
    assert_eq!(r.copied, 1);
    let (d, rep) = derive(&ledger);
    let by: HashMap<FileId, _> = d.iter().map(|x| (x.file, x)).collect();
    let path = Some(rel("2019/2019-07-04/IMG_0001.JPG"));
    // By content (ADR-0023): the keeper's bytes are in the library, whatever file the ledger names.
    assert_eq!(by[&o.keeper.file].disposition, Disposition::Exported);
    assert_eq!(by[&o.copy.file].disposition, Disposition::Covered);
    assert_eq!(by[&o.small.file].disposition, Disposition::Covered);
    for f in [&o.keeper, &o.copy, &o.small] {
        assert_eq!(by[&f.file].library_path, path);
        assert!(!by[&f.file].better_than_keeper);
    }
    assert!(rep.mismatches.is_empty());
    for s in &rep.sources {
        assert!(s.counts.fully_accounted(), "source {}", s.source);
    }
}

/// A copy a cleanup run moved into the quarantine folder is read from there, after one at its own path.
#[test]
fn copy_in_quarantine_is_read_from_there_and_only_as_a_last_choice() {
    let mut s = Sources::new("oc-quarantine", 3);
    let data = bytes(71, 5_000);
    let keeper = s.add(0, "IMG_8.JPG", &data, 0, day(2020, 8, 8));
    // Catalogued at A/IMG_8.JPG, now in the quarantine folder.
    let moved = s.add(
        1,
        ".photosquirrel-quarantine/run-1/A/IMG_8.JPG",
        &data,
        0,
        day(2020, 8, 8),
    );
    let plain = s.add(2, "B/IMG_8.JPG", &data, 0, day(2020, 8, 8));
    unplug(&mut s, 0);
    let quarantined = CopyRef {
        file: moved.file,
        source: moved.source,
        rel_path: rel("A/IMG_8.JPG"),
        content: Some(moved.content),
        read_from: Some(moved.rel_path.clone()),
    };
    let mut u = group_unit(1, vec![keeper.clone()], &[]);
    u.copies.push(quarantined.clone());
    u.copies.push(copy_ref(&plain));
    let lib = s.library();
    let p = plan_of(&s.input(vec![u]), &lib, &MemoryLedger::new(), google());
    assert_eq!(p.files().next().expect("file").file, plain.file);

    let mut u = group_unit(1, vec![keeper], &[]);
    u.copies.push(quarantined);
    let input = s.input(vec![u]);
    let mut ledger = MemoryLedger::new();
    let p = plan_of(&input, &lib, &ledger, google());
    let f = p.files().next().expect("file");
    assert_eq!(f.file, moved.file);
    assert!(
        f.source_path
            .ends_with(".photosquirrel-quarantine/run-1/A/IMG_8.JPG")
    );
    let r = run_plan(&p, &input, &mut ledger);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(
        fs::read(lib.join("2020/2020-08-08/IMG_8.JPG")).expect("copy"),
        data
    );
}

//! Re-checking sources on the real engine (change `refresh-sources`): the Library's online marks follow a re-check.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ui_gallery::source::GallerySource as _;
use ui_workspace::library_backend::CatalogBackend;
use ui_workspace::scan_backend::ScanBackend as _;

fn tiny() -> ps_fixtures::Params {
    ps_fixtures::Params {
        standalone: 6,
        sets_per_kind: 1,
        burst_sets: 1,
        converted_raw_bursts: 0,
        videos: 0,
        scans: 0,
        icons: 0,
        ui_graphics: 0,
        tiny_web: 0,
        junk_videos: 0,
        raw_share: 0.0,
        dim_scale: (1, 2),
        twelve_mp: 0,
        backups: (1, 1),
    }
}

#[test]
fn scenario_scan_progress_library_marks_follow_a_recheck() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(base).unwrap();
    let tmp = tempfile::Builder::new()
        .prefix("ui-refresh-sources-")
        .tempdir_in(base)
        .unwrap();
    let root = tmp.path().join("corpus");
    let truth = ps_fixtures::generate_with(
        7,
        ps_fixtures::Preset::Small,
        tiny(),
        &ps_fixtures::DirWriter::new(&root).unwrap(),
    )
    .unwrap();
    let backend = CatalogBackend::open(&tmp.path().join("data")).unwrap();
    let drive = root.join(&truth.drives[0]);
    backend.add_source(&drive).unwrap();
    let scan = backend.scan().unwrap();
    scan.start(&[]).unwrap();
    scan.wait().unwrap();

    let offline_marks = |backend: &CatalogBackend| {
        let mut q = ui_workspace::views::library::default_query();
        q.stacks = false;
        let ids = backend.id_list(&q).unwrap().ids;
        assert!(!ids.is_empty(), "the corpus has photos");
        let items = backend.summaries(&ids).unwrap();
        (items.iter().filter(|i| i.offline).count(), items.len())
    };
    assert_eq!(offline_marks(&backend).0, 0, "online to begin with");

    // The drive is unplugged; the Library's cached marks still say online until a re-check.
    let away = tmp.path().join("away");
    std::fs::rename(&drive, &away).unwrap();
    let rows = backend.sources().unwrap();
    assert!(!rows[0].online);
    let (offline, all) = offline_marks(&backend);
    assert_eq!(offline, all, "every item reads offline after the re-check");

    // Plugged in again: the next re-check marks them online.
    std::fs::rename(&away, &drive).unwrap();
    let rows = backend.sources().unwrap();
    assert!(rows[0].online);
    assert_eq!(offline_marks(&backend).0, 0, "online again");
}

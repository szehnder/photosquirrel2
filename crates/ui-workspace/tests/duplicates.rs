//! Headless tests of the Duplicates view over a real catalog: the ps-fixtures small corpus scanned once with
//! the real scanner (spec `duplicate-review`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use ps_model::FileId;
use ps_service::groups::MemberEdge;
use ps_service::review::{ReviewDetail, ReviewFilter, ReviewSort, ReviewStore};
use support::*;
use ui_workspace::Shell;
use ui_workspace::library_backend::CatalogBackend;
use ui_workspace::views::ViewId;
use ui_workspace::views::duplicates::{self, DuplicatesView, Pending, Tab};

struct Template {
    dir: PathBuf,
}

fn template() -> &'static Template {
    static T: OnceLock<Template> = OnceLock::new();
    T.get_or_init(|| {
        let root = ps_fixtures::shared_dir(
            std::path::Path::new(env!("CARGO_TARGET_TMPDIR")),
            // Bump the name when what a scan stores changes (v2: groups record their runner-up, ADR-0074), so
            // a template built by an older build is not reused.
            "duplicates-template-v2",
            |root| {
                let corpus = root.join("corpus");
                let dir = root.join("data");
                ps_fixtures::generate(
                    42,
                    ps_fixtures::Preset::Small,
                    &ps_fixtures::DirWriter::new(&corpus).unwrap(),
                )
                .unwrap();
                {
                    let scan = ps_service::scan::ScanService::open(
                        &dir,
                        ps_service::scan::ScanOptions::default(),
                    )
                    .unwrap();
                    let s = scan.add_source(&corpus).unwrap();
                    scan.start(&[s.source.id]).unwrap();
                    scan.wait().unwrap();
                }
            },
        );
        Template {
            dir: root.join("data"),
        }
    })
}

fn catalog_copy() -> (tempfile::TempDir, PathBuf) {
    let t = template();
    let base = t.dir.parent().unwrap().to_path_buf();
    let tmp = tempfile::tempdir_in(base).unwrap();
    let dir = tmp.path().join("data");
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(&t.dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() && !p.to_string_lossy().ends_with(".lock") {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    (tmp, dir)
}

fn open_dups(
    cx: &mut TestAppContext,
    data: &Path,
) -> (
    Arc<CatalogBackend>,
    Entity<Shell>,
    Entity<DuplicatesView>,
    VisualTestContext,
) {
    let backend = Arc::new(CatalogBackend::open(data).unwrap());
    init_app(cx, backend.clone(), None);
    let (shell, mut vcx) = open(cx);
    wait_loaded(&shell, &mut vcx);
    {
        let shell = shell.clone();
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| s.show_view(ViewId::Duplicates, window, cx))
        });
    }
    wait_until(&mut vcx, "the duplicates view", |cx| {
        cx.update(|_, cx| duplicates::current(cx).is_some())
    });
    let view = vcx.update(|_, cx| duplicates::current(cx).unwrap());
    wait_detail(&view, &mut vcx);
    (backend, shell, view, vcx)
}

fn wait_detail(view: &Entity<DuplicatesView>, cx: &mut VisualTestContext) {
    let view = view.clone();
    wait_until(cx, "a group", move |cx| {
        cx.update(|_, cx| {
            let v = view.read(cx);
            v.list().is_some() && v.detail().is_some() && !v.is_busy()
        })
    });
}

/// Select the first listed group matching `pred`, and wait until it is open.
fn open_group(
    view: &Entity<DuplicatesView>,
    backend: &CatalogBackend,
    cx: &mut VisualTestContext,
    pred: impl Fn(&ReviewDetail) -> bool,
) -> ReviewDetail {
    let scan = backend.scan().unwrap();
    let store = ReviewStore::in_memory();
    let rows = cx.update(|_, cx| view.read(cx).list().unwrap().rows.clone());
    let (ix, d) = rows
        .iter()
        .enumerate()
        .find_map(|(ix, r)| {
            let d = ps_service::review::show(scan, &store, r.id).ok()?;
            pred(&d).then_some((ix, d))
        })
        .expect("a matching group in the corpus");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_index(ix, cx)));
    }
    let id = d.group.id;
    let v = view.clone();
    wait_until(cx, "the chosen group", move |cx| {
        cx.update(|_, cx| v.read(cx).detail().is_some_and(|x| x.group.id == id))
    });
    d
}

/// Rendered (perhaps scrolled out of the horizontal card strip).
fn present(id: &str, cx: &mut VisualTestContext) -> bool {
    use gpui_kit::test::TestWindowExt as _;
    let id = gpui_kit::SharedString::from(id.to_owned());
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn detail(view: &Entity<DuplicatesView>, cx: &mut VisualTestContext) -> ReviewDetail {
    cx.update(|_, cx| view.read(cx).detail().unwrap().clone())
}

fn settle(view: &Entity<DuplicatesView>, cx: &mut VisualTestContext) {
    let v = view.clone();
    wait_until(cx, "the view to settle", move |cx| {
        cx.update(|_, cx| !v.read(cx).is_busy())
    });
    for _ in 0..5 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn scenario_duplicate_review_groups_listed_with_counts(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let totals = backend.scan().unwrap().groups().totals().unwrap();
    let list = cx.update(|_, cx| view.read(cx).list().unwrap().clone());
    assert!(totals.groups > 5);
    assert_eq!(
        list.rows.len() as u64,
        totals.groups,
        "every group is listed"
    );
    let mut ids: Vec<FileId> = list.rows.iter().map(|r| r.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len() as u64, totals.groups, "each group once");
    assert!(list.rows.iter().all(|r| r.member_count >= 2));
    assert!(
        list.rows
            .windows(2)
            .all(|w| w[0].reclaimable_bytes >= w[1].reclaimable_bytes),
        "largest reclaimable first"
    );
    assert_eq!(view.read_with(&cx, |v, _| v.sort), ReviewSort::Reclaimable);
    assert!(exists("duplicates-progress", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_filter_unreviewed_groups(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let mut reviewed = Vec::new();
    for _ in 0..3 {
        let id = cx.update(|_, cx| view.read(cx).selected().unwrap());
        reviewed.push(id);
        cx.simulate_keystrokes("r");
        settle(&view, &mut cx);
        let v = view.clone();
        wait_until(&mut cx, "the next group", move |cx| {
            cx.update(|_, cx| v.read(cx).selected() != Some(id))
        });
    }
    {
        let view = view.clone();
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.set_filter(
                    ReviewFilter {
                        unreviewed: true,
                        ..ReviewFilter::default()
                    },
                    cx,
                )
            })
        });
    }
    settle(&view, &mut cx);
    let v = view.clone();
    wait_until(&mut cx, "the filtered list", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .list()
                .is_some_and(|l| l.rows.iter().all(|r| !r.reviewed))
        })
    });
    let list = cx.update(|_, cx| view.read(cx).list().unwrap().clone());
    assert_eq!(list.reviewed, 3, "progress shows 3 reviewed");
    for id in &reviewed {
        assert!(
            !list.rows.iter().any(|r| r.id == *id),
            "{id:?} is filtered out"
        );
    }
    assert_eq!(list.rows.len() as u64, list.groups - 3);
}

#[gpui_kit::test]
fn scenario_duplicate_review_members_compared_side_by_side(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() >= 3
            && d.members()
                .iter()
                .filter(|m| m.edge == MemberEdge::Derivative)
                .count()
                >= 2
    });
    for n in 1..=d.members().len() {
        assert!(
            present(&format!("duplicates-member-{n}"), &mut cx),
            "card {n}"
        );
    }
    let shown = detail(&view, &mut cx);
    for m in shown.members() {
        assert!(m.width.is_some() && m.height.is_some(), "dimensions");
        assert!(m.size > 0, "size");
        assert!(m.format.is_some(), "format");
        let card = shown.card(m.file).unwrap();
        if m.format.is_some_and(|f| f.label().contains("JPEG")) {
            assert!(
                card.quality.is_some(),
                "a JPEG card shows its quality estimate"
            );
        }
    }
}

#[gpui_kit::test]
fn scenario_duplicate_review_member_join_reason_shown(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members()
            .iter()
            .any(|m| m.edge == MemberEdge::Derivative && m.width.max(m.height) == Some(384))
    });
    let (n, m) = d
        .members()
        .iter()
        .enumerate()
        .find(|(_, m)| m.edge == MemberEdge::Derivative && m.width.max(m.height) == Some(384))
        .map(|(i, m)| (i + 1, m.clone()))
        .unwrap();
    assert!(
        m.phash_distance.is_some() && m.dhash_distance.is_some(),
        "two distances"
    );
    assert!(
        m.via.and_then(|v| d.number_of(v)).is_some(),
        "the matched member"
    );
    assert!(present(&format!("duplicates-distances-{n}"), &mut cx));
    assert!(m.reason.contains("pHash distance") && m.reason.contains("dHash distance"));
}

#[gpui_kit::test]
fn scenario_duplicate_review_why_this_copy_shown(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.group
            .keeper_reasons
            .iter()
            .any(|r| r.starts_with("more pixels"))
    });
    assert!(exists("duplicates-why", &mut cx));
    let reason = d
        .group
        .keeper_reasons
        .iter()
        .find(|r| r.starts_with("more pixels"))
        .unwrap();
    let keeper = d.group.member(d.group.keeper).unwrap();
    let (w, h) = (keeper.width.unwrap(), keeper.height.unwrap());
    assert!(
        reason.contains(&w.to_string()) && reason.contains(&h.to_string()),
        "{reason}"
    );
    let line = duplicates::why_compare_line(&d).unwrap();
    assert!(line.contains(&format!("{w}×{h}")), "{line}");
    assert!(exists("duplicates-why-compare", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_override_keeper(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() >= 2
            && !d.is_pair()
            && !d.members()[1].in_keeper_set
            && d.members()[1].edge == MemberEdge::Derivative
    });
    let second = d.members()[1].file;
    cx.simulate_keystrokes("2");
    settle(&view, &mut cx);
    let v = view.clone();
    wait_until(&mut cx, "the new keeper", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .detail()
                .is_some_and(|d| d.group.keeper == second)
        })
    });
    let now = detail(&view, &mut cx);
    assert!(now.group.chosen_by_you);
    assert!(
        now.group
            .keeper_reasons
            .iter()
            .any(|r| r == "chosen by you")
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_override_survives_restart(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    // Session one: press 2 in the UI, then quit the app and drop everything that holds the catalog.
    let (group_keeper, second) = {
        let mut app = cx.new_app();
        let (backend, shell, view, mut vcx) = open_dups(&mut app, &data);
        let d = open_group(&view, &backend, &mut vcx, |d| {
            d.members().len() >= 2
                && !d.is_pair()
                && !d.members()[1].in_keeper_set
                && d.members()[1].edge == MemberEdge::Derivative
        });
        let second = d.members()[1].file;
        vcx.simulate_keystrokes("2");
        settle(&view, &mut vcx);
        let v = view.clone();
        wait_until(&mut vcx, "the new keeper", move |cx| {
            cx.update(|_, cx| {
                v.read(cx)
                    .detail()
                    .is_some_and(|d| d.group.keeper == second)
            })
        });
        let lib = Arc::downgrade(backend.library());
        drop((backend, shell, view, vcx));
        app.quit();
        app.update(|cx| cx.clear_globals());
        app.run_until_parked();
        drop(app);
        // The service thread (and a startup-grace helper) are real threads: they drop their backend, and with
        // it the catalog, only after finishing the job in hand once the last handle is gone. Wait for that.
        let deadline =
            std::time::Instant::now() + ps_fixtures::ci_slack(std::time::Duration::from_secs(5));
        while lib.upgrade().is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            lib.upgrade().is_none(),
            "the first session still holds the catalog"
        );
        (d.group.keeper, second)
    };
    assert_ne!(group_keeper, second);
    // Session two: a new app on the same data shows the user's keeper.
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.group.member(second).is_some()
    });
    assert_eq!(d.group.keeper, second);
    let shown = detail(&view, &mut cx);
    assert_eq!(shown.group.keeper, second);
    assert!(
        shown.group.chosen_by_you,
        "shown as chosen by you after restart"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_separate_a_member(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() >= 3
            && d.members()
                .iter()
                .any(|m| !m.in_keeper_set && m.edge == MemberEdge::Derivative)
    });
    let ix = d
        .members()
        .iter()
        .position(|m| !m.in_keeper_set && m.edge == MemberEdge::Derivative)
        .unwrap();
    let file = d.members()[ix].file;
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.focus_member(ix, cx)));
    }
    cx.simulate_keystrokes("s");
    assert_eq!(
        view.read_with(&cx, |v, _| v.pending().cloned()),
        Some(Pending::Separate(file))
    );
    assert!(exists("duplicates-confirm-separate", &mut cx));
    cx.simulate_keystrokes("enter");
    settle(&view, &mut cx);
    let rest = d.group.keeper;
    let v = view.clone();
    wait_until(&mut cx, "the group without the member", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .detail()
                .is_some_and(|d| d.group.member(rest).is_some() && d.group.member(file).is_none())
        })
    });
    let scan = backend.scan().unwrap();
    let own = scan.groups().group_of(file).unwrap();
    let rest_group = scan.groups().group_of(rest).unwrap();
    assert_ne!(own, rest_group, "the member left the group");
    // In the Library it is its own item: a stack keeper of its own (or no stack at all).
    let gallery: Arc<dyn ui_gallery::source::GallerySource> = backend.clone();
    let item = ps_model::ItemId::try_from(file).unwrap();
    let members = gallery.stack_members(item).unwrap();
    assert_eq!(members.first(), Some(&item), "its own Library item");
    // A rescan keeps it separate.
    scan.start(&[]).unwrap();
    scan.wait().unwrap();
    assert_ne!(
        scan.groups().group_of(file).unwrap(),
        scan.groups().group_of(rest).unwrap()
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_merge_two_groups(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let a = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() >= 2 && !d.is_pair()
    });
    let scan = backend.scan().unwrap();
    let rows = cx.update(|_, cx| view.read(cx).list().unwrap().rows.clone());
    let b = rows
        .iter()
        .map(|r| scan.groups().show(r.id).unwrap())
        .find(|g| g.id != a.group.id && g.keeper_set.len() == 1)
        .expect("a second group");
    let (a_files, b_files): (Vec<FileId>, Vec<FileId>) = (
        a.group.members.iter().map(|m| m.file).collect(),
        b.members.iter().map(|m| m.file).collect(),
    );
    let groups_before = rows.len();
    {
        let view = view.clone();
        let other = b.id;
        cx.update(|_, cx| view.update(cx, |v, cx| v.merge_with(other, cx)));
    }
    settle(&view, &mut cx);
    let total = a_files.len() + b_files.len();
    let v = view.clone();
    wait_until(&mut cx, "the merged group", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .detail()
                .is_some_and(|d| d.members().len() == total)
        })
    });
    let merged = detail(&view, &mut cx);
    assert!(
        merged
            .members()
            .iter()
            .any(|m| m.edge == MemberEdge::UserMerge),
        "joined by the user's merge"
    );
    // The keeper is recomputed by the ranking over all members (not a user choice).
    assert!(!merged.group.chosen_by_you);
    assert!(!merged.group.keeper_reasons.is_empty());
    let g = scan.groups();
    g.regroup().unwrap();
    let again = g.group_of(merged.group.keeper).unwrap().unwrap();
    assert_eq!(g.show(again).unwrap().keeper, merged.group.keeper);
    let v = view.clone();
    wait_until(&mut cx, "one group fewer", move |cx| {
        cx.update(|_, cx| v.read(cx).list().unwrap().rows.len() == groups_before - 1)
    });
    // A rescan keeps the merge (a persisted user decision).
    scan.start(&[]).unwrap();
    scan.wait().unwrap();
    let ga = g.group_of(a_files[0]).unwrap();
    assert!(ga.is_some());
    assert!(b_files.iter().all(|f| g.group_of(*f).unwrap() == ga));
    // Undo splits it back into the two automatic groups.
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.undo_merge(cx)));
    }
    settle(&view, &mut cx);
    let v = view.clone();
    let (na, nb) = (a_files.len(), b_files.len());
    wait_until(&mut cx, "the split group", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .detail()
                .is_some_and(|d| [na, nb].contains(&d.members().len()))
        })
    });
    let ga = g.group_of(a_files[0]).unwrap();
    let gb = g.group_of(b_files[0]).unwrap();
    assert_ne!(ga, gb, "separate groups again");
    assert!(a_files.iter().all(|f| g.group_of(*f).unwrap() == ga));
    assert!(b_files.iter().all(|f| g.group_of(*f).unwrap() == gb));
}

#[gpui_kit::test]
fn scenario_duplicate_review_keeper_set_shown_as_pair(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| d.is_pair());
    let formats: Vec<String> = d
        .group
        .keeper_set
        .iter()
        .filter_map(|f| {
            d.group
                .member(*f)
                .and_then(|m| m.format)
                .map(|x| x.label().to_owned())
        })
        .collect();
    assert_eq!(formats.len(), 2, "{formats:?}");
    assert!(
        exists("duplicates-keeper-pair", &mut cx),
        "one paired keeper card"
    );
    assert!(!exists("duplicates-keeper", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_keyboard_review_flow(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let first = cx.update(|_, cx| view.read(cx).selected().unwrap());
    cx.simulate_keystrokes("j");
    let v = view.clone();
    wait_until(&mut cx, "J opens the next group", move |cx| {
        cx.update(|_, cx| v.read(cx).selected() != Some(first))
    });
    cx.simulate_keystrokes("k");
    let v = view.clone();
    wait_until(&mut cx, "K goes back", move |cx| {
        cx.update(|_, cx| {
            v.read(cx).selected() == Some(first)
                && v.read(cx).detail().is_some_and(|d| d.group.id == first)
        })
    });
    cx.simulate_keystrokes("r");
    settle(&view, &mut cx);
    let v = view.clone();
    wait_until(&mut cx, "the next unreviewed group", move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            v.selected() != Some(first) && v.detail().is_some_and(|d| !d.reviewed)
        })
    });
    let list = cx.update(|_, cx| view.read(cx).list().unwrap().clone());
    assert!(list.rows.iter().find(|r| r.id == first).unwrap().reviewed);
}

#[gpui_kit::test]
fn scenario_duplicate_review_suggestions_not_collapsed(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    cx.simulate_keystrokes("b");
    let v = view.clone();
    wait_until(&mut cx, "the suggestions", move |cx| {
        cx.update(|_, cx| {
            v.read(cx).tab == Tab::Suggestions
                && v.read(cx).suggestions().is_some_and(|s| !s.is_empty())
        })
    });
    let all = cx.update(|_, cx| view.read(cx).suggestions().unwrap().to_vec());
    let ix = all
        .iter()
        .position(|s| s.time_delta_ms.is_some_and(|d| d >= 1_000))
        .expect("a burst pair taken seconds apart");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_suggestion(ix, cx)));
    }
    let s = &all[ix];
    let secs = s.time_delta_ms.unwrap() / 1000;
    assert_eq!(s.delta_label().unwrap(), format!("{secs} s apart"));
    assert!(exists("duplicates-suggestion-delta", &mut cx));
    assert!(
        exists("duplicates-suggestion-a", &mut cx) && exists("duplicates-suggestion-b", &mut cx)
    );
    // Both shots are separate Library items: no group holds both.
    let g = backend.scan().unwrap().groups();
    let (ga, gb) = (
        g.group_of(s.info.file_a).unwrap(),
        g.group_of(s.info.file_b).unwrap(),
    );
    assert!(ga.is_none() || ga != gb, "never collapsed");
    // No action of the view merges them: comparing and explaining leaves groups unchanged.
    let before = g.named().unwrap();
    cx.simulate_keystrokes("space");
    cx.simulate_keystrokes("escape");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.explain_suggestion(ix, cx)));
    }
    settle(&view, &mut cx);
    assert_eq!(g.named().unwrap(), before);
}

#[gpui_kit::test]
fn scenario_duplicate_review_dismiss_a_suggestion(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    cx.simulate_keystrokes("b");
    let v = view.clone();
    wait_until(&mut cx, "the suggestions", move |cx| {
        cx.update(|_, cx| v.read(cx).suggestions().is_some_and(|s| !s.is_empty()))
    });
    let first = cx.update(|_, cx| view.read(cx).suggestions().unwrap()[0].clone());
    let scan = backend.scan().unwrap();
    let stat = |f: FileId| {
        let rec = scan
            .engine()
            .catalog()
            .read()
            .file_by_id(f)
            .unwrap()
            .unwrap();
        (rec.stat.size, rec.stat.mtime_ns)
    };
    let before = (stat(first.info.file_a), stat(first.info.file_b));
    let paths = (first.a.card.name.clone(), first.b.card.name.clone());
    cx.simulate_keystrokes("x");
    settle(&view, &mut cx);
    let v = view.clone();
    let pair = (first.info.file_a, first.info.file_b);
    wait_until(&mut cx, "the suggestion gone", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .suggestions()
                .is_some_and(|s| !s.iter().any(|x| (x.info.file_a, x.info.file_b) == pair))
        })
    });
    // After a restart (a fresh store read from disk) it is still gone.
    let store = ReviewStore::open(&data);
    let again = ps_service::review::suggestions(scan, &store, 10_000).unwrap();
    assert!(!again.iter().any(|x| (x.info.file_a, x.info.file_b) == pair));
    assert_eq!(
        (stat(first.info.file_a), stat(first.info.file_b)),
        before,
        "files unchanged"
    );
    assert!(!paths.0.is_empty());
}

/// "Why this copy" never claims an export happened (none may have yet) and next to "Nothing is deleted" it
/// does not call the other copies "reclaimable": they are simply not copied again.
#[gpui_kit::test]
fn group_composition_wording_promises_no_export_or_deletion(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = detail(&view, &mut cx);
    let rows = duplicates::group_composition(&d);
    let text: Vec<&str> = rows.iter().map(|(_, what)| what.as_str()).collect();
    assert!(text[0].contains("the copy export takes") || text[0].contains("export takes both"));
    assert!(
        text.iter()
            .all(|t| !t.contains("exported") && !t.contains("reclaimable")),
        "{text:?}"
    );
    assert!(
        text.last().unwrap().contains("not copied again"),
        "{text:?}"
    );
}

/// "Next best" names the best copy that differs from the keeper, not a byte-identical copy of it.
#[gpui_kit::test]
fn why_compare_line_skips_byte_identical_copies(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let identical = |d: &ReviewDetail, m: &ps_service::groups::GroupMember| {
        m.edge == MemberEdge::Exact && d.matched_against(m.file) == Some(d.group.keeper)
    };
    let d = open_group(&view, &backend, &mut cx, |d| {
        let others: Vec<_> = d
            .members()
            .iter()
            .filter(|m| !m.keeper && !m.in_keeper_set)
            .collect();
        others.first().is_some_and(|m| identical(d, m)) && others.iter().any(|m| !identical(d, m))
    });
    let line = duplicates::why_compare_line(&d).unwrap();
    let n: usize = line
        .split("Next best #")
        .nth(1)
        .and_then(|r| r.split(':').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{line}"));
    let m = &d.members()[n - 1];
    assert!(!identical(&d, m), "{line} names an identical copy");
}

/// The copy badge fits its card: short wording ("Resized copy of the keeper"), and at any font size it is cut
/// with an ellipsis inside the card's content area instead of running past the card's border.
#[gpui_kit::test]
fn scenario_duplicate_review_copy_badge_stays_within_its_card(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let resized_of_keeper = |d: &ReviewDetail| {
        d.members().get(1).is_some_and(|m| {
            m.edge == MemberEdge::Derivative && d.matched_label(m.file) == " of the keeper"
        })
    };
    let d = open_group(&view, &backend, &mut cx, resized_of_keeper);
    let (label, tip) = duplicates::edge_label(&d, &d.members()[1]);
    assert_eq!(label, "Resized copy of the keeper");
    assert_eq!(
        tip,
        "Same image, resized or recompressed, matched against the keeper"
    );
    for size in [
        ps_model::settings::DEFAULT_UI_FONT_SIZE,
        ps_model::settings::MAX_UI_FONT_SIZE,
    ] {
        cx.update(|_, cx| {
            ui_workspace::settings::AppSettings::update(cx, |s| s.appearance.ui_font_size = size)
                .unwrap();
        });
        settle(&view, &mut cx);
        let card = bounds("duplicates-member-2", &mut cx);
        // The card's padding: the chip starts that far from the card's left border.
        let pad = bounds("duplicates-edge-2", &mut cx).left() - card.left();
        assert!(
            pad > gpui_kit::px(0.0),
            "{size} px: the badge starts at the card's border"
        );
        // The label, not just the chip's box: a label wider than its chip spills over it, and the card clips it
        // at its border.
        for id in ["duplicates-edge-2", "duplicates-edge-2-label"] {
            let badge = bounds(id, &mut cx);
            assert!(
                badge.left() >= card.left() + pad
                    && badge.right() <= card.right() - pad
                    && badge.top() >= card.top()
                    && badge.bottom() <= card.bottom()
                    && badge.size.width > gpui_kit::px(0.0),
                "{size} px: {id} is not inside the card's content area ({badge:?} in {card:?}, padding {pad:?})"
            );
        }
    }
}

fn identical(d: &ReviewDetail, m: &ps_service::groups::GroupMember) -> bool {
    m.edge == MemberEdge::Exact && d.matched_against(m.file) == Some(d.group.keeper)
}

/// A group whose second-ranked copy is byte-identical to the keeper and which also holds a smaller, different copy
/// (the one "Why this copy" compares against).
fn open_identical_second_group(
    view: &Entity<DuplicatesView>,
    backend: &Arc<CatalogBackend>,
    cx: &mut VisualTestContext,
) -> ReviewDetail {
    let smaller = |d: &ReviewDetail, m: &ps_service::groups::GroupMember| {
        let px = |m: &ps_service::groups::GroupMember| {
            u64::from(m.width.unwrap_or(0)) * u64::from(m.height.unwrap_or(0))
        };
        d.group
            .member(d.group.keeper)
            .is_some_and(|k| px(m) < px(k))
    };
    open_group(view, backend, cx, |d| {
        let others: Vec<_> = d
            .members()
            .iter()
            .filter(|m| !m.keeper && !m.in_keeper_set)
            .collect();
        others.first().is_some_and(|m| identical(d, m))
            && others.iter().any(|m| !identical(d, m) && smaller(d, m))
            && d.group
                .keeper_reasons
                .first()
                .is_some_and(|r| r.starts_with("more pixels"))
    })
}

/// "Why this copy" and "Next best" compare the keeper with the same member: the best copy that differs from it,
/// not a byte-identical copy that ranks second (ADR-0074).
#[gpui_kit::test]
fn scenario_duplicate_review_why_this_copy_and_next_best_name_the_same_copy(
    cx: &mut TestAppContext,
) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_identical_second_group(&view, &backend, &mut cx);
    let others: Vec<_> = d
        .members()
        .iter()
        .filter(|m| !m.keeper && !m.in_keeper_set)
        .collect();
    let copy = others.iter().find(|m| !identical(&d, m)).unwrap();
    assert!(identical(&d, others[0]), "an identical copy ranks second");
    assert_eq!(
        d.group.runner_up,
        Some(copy.file),
        "the group records its runner-up"
    );
    let (w, h) = (copy.width.unwrap(), copy.height.unwrap());
    let reason = &d.group.keeper_reasons[0];
    assert!(
        reason.contains(&format!("{w}x{h}")),
        "{reason} does not name the resized copy"
    );
    let line = duplicates::why_compare_line(&d).unwrap();
    let n = d.number_of(copy.file).unwrap();
    assert!(line.contains(&format!("Next best #{n}: {w}×{h}")), "{line}");
    assert_ne!(d.number_of(others[0].file), Some(n));
    assert!(exists("duplicates-why-compare", &mut cx));
}

/// A group row stored before groups recorded their runner-up (ADR-0074: `runner_up` defaults to none) still
/// compares the keeper with the best different copy, not the identical copy ranked second; a group whose other
/// copies are all identical says so.
#[gpui_kit::test]
fn why_compare_line_falls_back_for_rows_without_a_runner_up(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_identical_second_group(&view, &backend, &mut cx);
    let current = duplicates::why_compare_line(&d).expect("compare line");
    // The stored row as an older build wrote it: no `runner_up` field.
    let mut row = serde_json::to_value(&d.group).expect("group json");
    assert!(
        row.as_object_mut()
            .expect("object")
            .remove("runner_up")
            .is_some()
    );
    let mut old = d.clone();
    old.group = serde_json::from_value(row).expect("an old row still loads");
    assert_eq!(old.group.runner_up, None);
    let line = duplicates::why_compare_line(&old).expect("compare line");
    assert_eq!(line, current, "the fallback names the same copy");
    let copy = d
        .members()
        .iter()
        .find(|m| !m.keeper && !m.in_keeper_set && !identical(&d, m))
        .expect("a different copy");
    let n = d.number_of(copy.file).expect("its number");
    assert!(line.contains(&format!("Next best #{n}: ")), "{line}");
    // With every other copy identical, there is no next best to name: the line says they are identical.
    let mut same = old.clone();
    same.group
        .members
        .retain(|m| m.keeper || m.in_keeper_set || identical(&d, m));
    let others = same
        .members()
        .iter()
        .filter(|m| !m.keeper && !m.in_keeper_set)
        .count();
    assert!(others >= 1);
    let line = duplicates::why_compare_line(&same).expect("compare line");
    let rest = if others == 1 {
        "The other copy is identical, byte for byte".to_owned()
    } else {
        format!("The other {others} copies are identical, byte for byte")
    };
    assert!(line.ends_with(&rest), "{line}");
    assert!(!line.contains("Next best"), "{line}");
}

/// While a cleanup run holds the operation slot, the Duplicates view offers no keeper, separate or merge edit,
/// says why, and refuses the keyboard shortcuts; the edits come back when the run ends (ADR-0099). The run is
/// stood in for by taking its slot through the service.
#[gpui_kit::test]
fn scenario_cleanup_app_refuses_edits_during_a_cleanup_run(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() >= 2 && !d.is_pair() && !d.members()[1].in_keeper_set
    });
    let keeper = d.group.keeper;
    assert!(present("duplicates-keep-2", &mut cx));
    assert!(exists("duplicates-merge", &mut cx));
    let scan = backend.scan().unwrap();
    let slot = scan
        .begin(ps_service::ops::Operation::CleanupRun(42))
        .unwrap();
    assert!(view.read_with(&cx, |v, _| v.edits_blocked()));
    assert!(exists("duplicates-cleanup-running", &mut cx));
    assert!(!present("duplicates-keep-2", &mut cx), "no keeper edit");
    assert!(!present("duplicates-separate-2", &mut cx), "no separate");
    assert!(!exists("duplicates-merge", &mut cx), "no merge");
    // The shortcut is refused with the reason; nothing changed.
    cx.simulate_keystrokes("2");
    settle(&view, &mut cx);
    assert_eq!(detail(&view, &mut cx).group.keeper, keeper);
    assert_eq!(
        view.read_with(&cx, |v, _| v.error().map(str::to_owned)),
        Some(duplicates::CLEANUP_RUNNING.to_owned())
    );
    assert!(exists("duplicates-cleanup-running", &mut cx));
    // The service refuses the same edit from anywhere else.
    let err = scan.groups().set_keeper(d.group.id, d.members()[1].file);
    assert!(
        err.unwrap_err()
            .to_string()
            .contains("a cleanup is running"),
        "the service refuses it too"
    );
    drop(slot);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    assert!(!exists("duplicates-cleanup-running", &mut cx));
    assert!(present("duplicates-keep-2", &mut cx), "the edits are back");
}

/// The "Why this copy" panel's content area: its bounds less the padding its first reason row starts at.
fn why_content(cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let panel = bounds("duplicates-why", cx);
    let pad = bounds("duplicates-why-group-0-n", cx).left() - panel.left();
    assert!(
        pad > gpui_kit::px(0.0),
        "the count column starts at the panel's border"
    );
    gpui_kit::Bounds {
        origin: gpui_kit::point(panel.left() + pad, panel.top()),
        size: gpui_kit::size(panel.size.width - pad - pad, panel.size.height),
    }
}

/// Every composition line of the open group lies inside the panel's content area.
fn assert_composition_inside(d: &ReviewDetail, what: &str, cx: &mut VisualTestContext) {
    let area = why_content(cx);
    let lines = duplicates::group_composition(d).len();
    assert!(lines > 0);
    for i in 0..lines {
        for id in [
            format!("duplicates-why-group-{i}"),
            format!("duplicates-why-group-{i}-text"),
        ] {
            let b = bounds(&id, cx);
            assert!(
                b.left() >= area.left()
                    && b.right() <= area.right() + gpui_kit::px(0.5)
                    && b.size.width > gpui_kit::px(0.0),
                "{what}: {id} is not inside the panel's content area ({b:?} in {area:?})"
            );
        }
    }
}

#[gpui_kit::test]
fn scenario_duplicate_review_pair_keeper_composition_wraps_inside_the_panel(
    cx: &mut TestAppContext,
) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    // The app's minimum window width.
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.0), gpui_kit::px(1400.0)));
    let d = open_group(&view, &backend, &mut cx, |d| d.is_pair());
    let rows = duplicates::group_composition(&d);
    assert_eq!(
        rows[0].1, "keepers (RAW+JPEG pair): export takes both together",
        "the pair line is the first composition line"
    );
    cx.update(|_, cx| {
        ui_workspace::settings::AppSettings::update(cx, |s| {
            s.appearance.ui_font_size = ps_model::settings::MAX_UI_FONT_SIZE
        })
        .unwrap();
    });
    settle(&view, &mut cx);
    assert_composition_inside(&d, "largest font, narrowest window", &mut cx);
    let count = bounds("duplicates-why-group-0-n", &mut cx);
    let text = bounds("duplicates-why-group-0-text", &mut cx);
    assert!(
        text.size.height > count.size.height * 1.5,
        "the pair line wraps onto more than one row ({text:?}, one row is {count:?})"
    );
    assert_eq!(
        text.top(),
        count.top(),
        "the count stays level with the first row of its line"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_composition_lines_fit_at_the_default_size(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        let n = |e: MemberEdge| d.members().iter().filter(|m| m.edge == e).count();
        n(MemberEdge::Exact) >= 1 && n(MemberEdge::Derivative) >= 2
    });
    settle(&view, &mut cx);
    assert_composition_inside(&d, "default size", &mut cx);
}

/// Press R `n` times, each on the group it opened (the next unreviewed one), and wait for each to land.
fn review_n(view: &Entity<DuplicatesView>, n: usize, cx: &mut VisualTestContext) {
    for _ in 0..n {
        let before = cx.update(|_, cx| view.read(cx).list().unwrap().reviewed);
        cx.simulate_keystrokes("r");
        settle(view, cx);
        let v = view.clone();
        wait_until(cx, "the group reviewed", move |cx| {
            cx.update(|_, cx| v.read(cx).list().is_some_and(|l| l.reviewed == before + 1))
        });
    }
    settle(view, cx);
}

fn total_groups(view: &Entity<DuplicatesView>, cx: &mut VisualTestContext) -> u64 {
    cx.update(|_, cx| view.read(cx).list().unwrap().groups)
}

#[gpui_kit::test]
fn scenario_duplicate_review_card_shows_groups_left(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    assert!(exists("duplicates-progress-card", &mut cx));
    assert_eq!(
        label("duplicates-progress-left", &mut cx).as_deref(),
        Some(format!("{groups} left").as_str())
    );
    review_n(&view, 3, &mut cx);
    assert_eq!(
        label("duplicates-progress-left", &mut cx).as_deref(),
        Some(format!("{} left", groups - 3).as_str())
    );
    assert_eq!(
        label("duplicates-progress", &mut cx).as_deref(),
        Some(format!("3 of {groups} reviewed").as_str())
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_card_shows_all_reviewed(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    review_n(&view, groups as usize, &mut cx);
    assert_eq!(
        label("duplicates-progress-left", &mut cx).as_deref(),
        Some(format!("All {groups} groups reviewed").as_str())
    );
    assert_eq!(
        duplicates::progress_card_text(groups, groups).0,
        format!("All {groups} groups reviewed")
    );
    let list = cx.update(|_, cx| view.read(cx).list().unwrap().clone());
    assert_eq!(list.reviewed, list.groups, "the bar is full");
}

#[gpui_kit::test]
fn scenario_duplicate_review_card_ignores_the_list_filter(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    review_n(&view, 2, &mut cx);
    {
        let view = view.clone();
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.set_filter(
                    ReviewFilter {
                        unreviewed: true,
                        ..ReviewFilter::default()
                    },
                    cx,
                )
            })
        });
    }
    settle(&view, &mut cx);
    let v = view.clone();
    wait_until(&mut cx, "the filtered list", move |cx| {
        cx.update(|_, cx| {
            v.read(cx)
                .list()
                .is_some_and(|l| l.rows.len() as u64 == l.groups - 2)
        })
    });
    assert_eq!(
        label("duplicates-progress", &mut cx).as_deref(),
        Some(format!("2 of {groups} reviewed").as_str())
    );
    assert_eq!(
        label("duplicates-progress-left", &mut cx).as_deref(),
        Some(format!("{} left", groups - 2).as_str())
    );
}

// ---- app-shell: the navigator's Duplicates count ------------------------------------------------------------

fn nav_duplicates(cx: &mut VisualTestContext) -> Option<String> {
    label("nav-duplicates-count", cx)
}

#[gpui_kit::test]
fn scenario_app_shell_count_goes_down_as_groups_are_reviewed(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    assert_eq!(
        nav_duplicates(&mut cx).as_deref(),
        Some(format!("{groups} left to review of {groups} groups").as_str())
    );
    review_n(&view, 3, &mut cx);
    let left = groups - 3;
    assert_eq!(
        nav_duplicates(&mut cx).as_deref(),
        Some(format!("{left} left to review of {groups} groups").as_str()),
        "the count is groups minus reviewed, without reopening a view"
    );
    let p = cx.update(|_, cx| duplicates::DuplicatesProgress::get(cx).unwrap());
    assert_eq!((p.groups, p.reviewed, p.left()), (groups, 3, left));
}

#[gpui_kit::test]
fn scenario_app_shell_check_mark_when_every_group_is_reviewed(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    review_n(&view, groups as usize, &mut cx);
    assert_eq!(
        nav_duplicates(&mut cx).as_deref(),
        Some(format!("All {groups} groups reviewed").as_str()),
        "a check mark (its label) instead of a count"
    );
    assert!(exists("nav-duplicates", &mut cx), "the item stays");
}

#[gpui_kit::test]
fn scenario_app_shell_count_rises_again_when_a_reviewed_group_changes(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    review_n(&view, groups as usize, &mut cx);
    // Another copy of a reviewed group's keeper, on a new source.
    let d = detail(&view, &mut cx);
    let original = d.group.member(d.group.keeper).unwrap().path.clone();
    assert!(original.is_file(), "{original:?}");
    let extra = tempfile::tempdir_in(data.parent().unwrap()).unwrap();
    std::fs::copy(&original, extra.path().join(original.file_name().unwrap())).unwrap();
    {
        let scan = backend.scan().unwrap();
        let s = scan.add_source(extra.path()).unwrap();
        scan.start(&[s.source.id]).unwrap();
        scan.wait().unwrap();
    }
    // What the shell does when a run ends.
    {
        let shell = shell.clone();
        cx.update(|window, cx| shell.update(cx, |s, cx| s.refresh(window, cx)));
    }
    wait_until(&mut cx, "the changed group counted again", |cx| {
        cx.update(|_, cx| duplicates::DuplicatesProgress::get(cx).is_some_and(|p| p.left() == 1))
    });
    let p = cx.update(|_, cx| duplicates::DuplicatesProgress::get(cx).unwrap());
    assert_eq!(
        nav_duplicates(&mut cx).as_deref(),
        Some(format!("1 left to review of {} groups", p.groups).as_str())
    );
}

// ---- ai-filtered-duplicates: AI filters on the Duplicates list -------------------------------------------------

use ps_model::library::InsightCriteria;

/// Store an AI result for `file`'s content, as the AI queue does.
fn describe_file(
    backend: &CatalogBackend,
    file: FileId,
    category: &str,
    children: u32,
    pets: &[&str],
) {
    let cat = backend.catalog().unwrap();
    let content = cat
        .read()
        .file_by_id(file)
        .unwrap()
        .and_then(|r| r.identity)
        .unwrap();
    let people = children + u32::from(category == "people");
    cat.writer()
        .ai_complete(ps_catalog::AiResultRow {
            content,
            provider: "test".into(),
            model: "test".into(),
            schema_version: ps_model::INSIGHT_SCHEMA_VERSION,
            prompt_version: 1,
            insight: serde_json::json!({
                "subject": "test", "category": category, "is_photo": true,
                "people": {"total": people, "adults": people - children, "children": children},
                "pets": pets, "confidence": 0.9
            })
            .to_string(),
            latency_ms: 1,
            requests: 1,
            at_ms: 1,
        })
        .unwrap();
    cat.writer().flush().unwrap();
}

/// The listed groups, in id order (`ids()` of the review rows).
fn group_ids(view: &Entity<DuplicatesView>, cx: &mut VisualTestContext) -> Vec<FileId> {
    let mut v: Vec<FileId> = cx.update(|_, cx| {
        view.read(cx)
            .list()
            .unwrap()
            .rows
            .iter()
            .map(|r| r.id)
            .collect()
    });
    v.sort();
    v
}

/// A group's keeper and one copy that is not the keeper.
fn keeper_and_copy(backend: &CatalogBackend, group: FileId) -> (FileId, FileId) {
    let d = ps_service::review::show(backend.scan().unwrap(), &ReviewStore::in_memory(), group)
        .unwrap();
    let copy = d.group.members.iter().find(|m| !m.keeper).unwrap().file;
    (d.group.keeper, copy)
}

fn set_filter_and_wait(
    view: &Entity<DuplicatesView>,
    filter: ReviewFilter,
    cx: &mut VisualTestContext,
) {
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.set_filter(filter, cx)));
    }
    settle(view, cx);
    let v = view.clone();
    wait_until(cx, "the filtered list", move |cx| {
        cx.update(|_, cx| v.read(cx).list().is_some() && !v.read(cx).is_busy())
    });
    settle(view, cx);
}

fn ai(c: InsightCriteria) -> ReviewFilter {
    ReviewFilter {
        insight: Some(c),
        ..ReviewFilter::default()
    }
}

fn children() -> InsightCriteria {
    InsightCriteria {
        children: true,
        ..InsightCriteria::default()
    }
}

fn pets() -> InsightCriteria {
    InsightCriteria {
        pets: true,
        ..InsightCriteria::default()
    }
}

/// The first `n` groups of the list, in id order.
fn some_groups(view: &Entity<DuplicatesView>, n: usize, cx: &mut VisualTestContext) -> Vec<FileId> {
    let ids = group_ids(view, cx);
    assert!(ids.len() >= n);
    ids[..n].to_vec()
}

#[gpui_kit::test]
fn scenario_duplicate_review_filter_groups_with_children(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let g = some_groups(&view, 3, &mut cx);
    let (k0, _) = keeper_and_copy(&backend, g[0]);
    let (_, c1) = keeper_and_copy(&backend, g[1]);
    let (k2, _) = keeper_and_copy(&backend, g[2]);
    describe_file(&backend, k0, "people", 1, &[]);
    describe_file(&backend, c1, "people", 2, &[]); // a copy, not the keeper
    describe_file(&backend, k2, "people", 0, &[]); // adults only
    set_filter_and_wait(&view, ai(children()), &mut cx);
    assert_eq!(group_ids(&view, &mut cx), vec![g[0], g[1]]);
    assert!(
        exists("duplicates-ai-chip-children", &mut cx),
        "a removable chip"
    );
    click("duplicates-ai-chip-children", &mut cx);
    settle(&view, &mut cx);
    assert!(
        cx.update(|_, cx| view.read(cx).filter.insight.is_none()),
        "the chip removes the filter"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_a_user_correction_decides_the_match(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let g = some_groups(&view, 1, &mut cx);
    let (k, _) = keeper_and_copy(&backend, g[0]);
    describe_file(&backend, k, "nature", 0, &[]);
    let pets_category = ai(InsightCriteria {
        category: Some(ps_model::SceneCategory::Pets),
        ..InsightCriteria::default()
    });
    set_filter_and_wait(&view, pets_category, &mut cx);
    assert!(!group_ids(&view, &mut cx).contains(&g[0]));
    let cat = backend.catalog().unwrap();
    let content = cat
        .read()
        .file_by_id(k)
        .unwrap()
        .and_then(|r| r.identity)
        .unwrap();
    ps_service::insights::correct(
        cat,
        backend.insight_store().unwrap(),
        &content.to_hex(),
        ps_service::insights::Correction {
            category: Some(ps_model::SceneCategory::Pets),
            ..Default::default()
        },
    )
    .unwrap();
    set_filter_and_wait(&view, pets_category, &mut cx);
    assert!(
        group_ids(&view, &mut cx).contains(&g[0]),
        "the correction wins"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_groups_not_described_yet(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let all = group_ids(&view, &mut cx);
    let g = some_groups(&view, 3, &mut cx);
    for id in &g {
        let (k, _) = keeper_and_copy(&backend, *id);
        describe_file(&backend, k, "travel", 0, &[]);
    }
    set_filter_and_wait(
        &view,
        ReviewFilter {
            undescribed: true,
            ..ReviewFilter::default()
        },
        &mut cx,
    );
    let expected: Vec<FileId> = all.into_iter().filter(|id| !g.contains(id)).collect();
    assert_eq!(group_ids(&view, &mut cx), expected);
    assert!(exists("duplicates-ai-chip-undescribed", &mut cx));
}

/// Describe the first `n` groups' keepers with a dog.
fn pet_groups(
    backend: &CatalogBackend,
    view: &Entity<DuplicatesView>,
    n: usize,
    cx: &mut VisualTestContext,
) -> Vec<FileId> {
    let g = some_groups(view, n, cx);
    for id in &g {
        let (k, _) = keeper_and_copy(backend, *id);
        describe_file(backend, k, "pets", 0, &["dog"]);
    }
    g
}

fn mark_reviewed(id: FileId, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        ui_workspace::review_source::ReviewGlobal::get(cx)
            .unwrap()
            .set_reviewed(id, true)
            .unwrap();
    });
}

#[gpui_kit::test]
fn scenario_duplicate_review_ai_filter_combines_with_unreviewed(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let g = pet_groups(&backend, &view, 4, &mut cx);
    mark_reviewed(g[0], &mut cx);
    mark_reviewed(g[1], &mut cx);
    set_filter_and_wait(
        &view,
        ReviewFilter {
            unreviewed: true,
            ..ai(pets())
        },
        &mut cx,
    );
    assert_eq!(group_ids(&view, &mut cx), vec![g[2], g[3]]);
}

#[gpui_kit::test]
fn scenario_duplicate_review_matching_progress_shown(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let groups = total_groups(&view, &mut cx);
    let g = pet_groups(&backend, &view, 5, &mut cx);
    mark_reviewed(g[0], &mut cx);
    mark_reviewed(g[1], &mut cx);
    set_filter_and_wait(&view, ai(pets()), &mut cx);
    assert_eq!(
        label("duplicates-progress-matching", &mut cx).as_deref(),
        Some("Matching: 2 of 5 reviewed")
    );
    assert_eq!(
        label("duplicates-progress-left", &mut cx).as_deref(),
        Some(format!("{} left", groups - 2).as_str()),
        "the main figure still counts every group"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_review_advances_within_the_filter(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let g = pet_groups(&backend, &view, 3, &mut cx);
    set_filter_and_wait(&view, ai(pets()), &mut cx);
    let rows: Vec<FileId> = cx.update(|_, cx| {
        view.read(cx)
            .list()
            .unwrap()
            .rows
            .iter()
            .map(|r| r.id)
            .collect()
    });
    assert_eq!(rows.len(), 3);
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_index(0, cx)));
    }
    settle(&view, &mut cx);
    cx.simulate_keystrokes("r");
    settle(&view, &mut cx);
    let v = view.clone();
    let first = rows[0];
    wait_until(&mut cx, "the next group", move |cx| {
        cx.update(|_, cx| v.read(cx).selected().is_some_and(|s| s != first))
    });
    let now = cx.update(|_, cx| view.read(cx).selected().unwrap());
    assert!(g.contains(&now), "the next group opened has pets too");
    assert_eq!(now, rows[1]);
}

#[gpui_kit::test]
fn scenario_duplicate_review_newly_described_group_joins_the_list(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let g = some_groups(&view, 2, &mut cx);
    let (k0, _) = keeper_and_copy(&backend, g[0]);
    let (k1, _) = keeper_and_copy(&backend, g[1]);
    describe_file(&backend, k0, "people", 1, &[]);
    set_filter_and_wait(&view, ai(children()), &mut cx);
    assert_eq!(group_ids(&view, &mut cx), vec![g[0]]);
    assert!(cx.update(|_, cx| view.read(cx).watching_insights()));
    let selected = cx.update(|_, cx| view.read(cx).selected());
    // The AI queue describes another keeper with a child.
    describe_file(&backend, k1, "people", 1, &[]);
    let start = std::time::Instant::now();
    let v = view.clone();
    let mut simulated = std::time::Duration::ZERO;
    while !cx.update(|_, cx| {
        v.read(cx)
            .list()
            .is_some_and(|l| l.rows.iter().any(|r| r.id == g[1]))
    }) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        simulated += std::time::Duration::from_millis(100);
        cx.run_until_parked();
        assert!(
            simulated <= std::time::Duration::from_secs(1),
            "joined within 1 s of storage"
        );
        assert!(start.elapsed() < std::time::Duration::from_secs(30));
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).selected()),
        selected,
        "the selection stays"
    );
    // No AI filter, no polling.
    set_filter_and_wait(&view, ReviewFilter::default(), &mut cx);
    assert!(!cx.update(|_, cx| view.read(cx).watching_insights()));
}

#[gpui_kit::test]
fn scenario_duplicate_review_filter_kept_across_restarts(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    {
        let t = template();
        std::fs::create_dir_all(dirs.data()).unwrap();
        for entry in std::fs::read_dir(&t.dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_file() && !p.to_string_lossy().ends_with(".lock") {
                std::fs::copy(&p, dirs.data().join(p.file_name().unwrap())).unwrap();
            }
        }
    }
    let people = ai(InsightCriteria {
        people: true,
        ..InsightCriteria::default()
    });
    {
        let backend = Arc::new(CatalogBackend::open(&dirs.data()).unwrap());
        init_app(cx, backend, Some(&dirs));
        let (shell, mut vcx) = open(cx);
        wait_loaded(&shell, &mut vcx);
        shell.update_in(&mut vcx, |s, w, cx| s.show_view(ViewId::Duplicates, w, cx));
        wait_until(&mut vcx, "the duplicates view", |cx| {
            cx.update(|_, cx| duplicates::current(cx).is_some())
        });
        let view = vcx.update(|_, cx| duplicates::current(cx).unwrap());
        set_filter_and_wait(&view, people, &mut vcx);
        // The app quits (the layout is written when the window closes).
        shell.update_in(&mut vcx, |s, w, cx| s.save_now(w, cx));
    }
    let saved = ui_workspace::persist::UiStateFile::in_dir(&dirs.data())
        .load()
        .unwrap();
    assert_eq!(saved.duplicates.filter, people);
    // A restart: a new shell reads the layout and opens the Duplicates list filtered by "contains people".
    let (shell, mut vcx) = open(cx);
    wait_loaded(&shell, &mut vcx);
    shell.update_in(&mut vcx, |s, w, cx| s.show_view(ViewId::Duplicates, w, cx));
    wait_until(&mut vcx, "the duplicates view", |cx| {
        cx.update(|_, cx| duplicates::current(cx).is_some_and(|v| v.read(cx).list().is_some()))
    });
    let view = vcx.update(|_, cx| duplicates::current(cx).unwrap());
    assert_eq!(vcx.update(|_, cx| view.read(cx).filter), people);
    assert!(exists("duplicates-ai-chip-people", &mut vcx));
}

// ---- similar-shot-explained -----------------------------------------------------------------------------------

/// Switch to the similar shots and wait for them.
fn open_similar(
    view: &Entity<DuplicatesView>,
    cx: &mut VisualTestContext,
) -> Vec<ps_service::review::SuggestionCard> {
    cx.simulate_keystrokes("b");
    let v = view.clone();
    wait_until(cx, "the suggestions", move |cx| {
        cx.update(|_, cx| {
            v.read(cx).tab == Tab::Suggestions
                && v.read(cx).suggestions().is_some_and(|s| !s.is_empty())
        })
    });
    cx.update(|_, cx| view.read(cx).suggestions().unwrap().to_vec())
}

#[gpui_kit::test]
fn scenario_duplicate_review_explainer_shown_the_first_time(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    assert!(
        !exists("duplicates-similar-explainer", &mut cx),
        "not on the groups tab"
    );
    open_similar(&view, &mut cx);
    assert!(exists("duplicates-similar-explainer", &mut cx));
    let text = label("duplicates-similar-explainer-text", &mut cx).unwrap();
    for needle in [
        "pHash within 6",
        "dHash within 8",
        "shape within 2%",
        "never merges",
        "are not listed here",
    ] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
}

#[gpui_kit::test]
fn scenario_duplicate_review_explainer_thresholds_follow_the_grouping(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    open_similar(&view, &mut cx);
    let l = ps_service::groups::similar_shot_limits();
    let text = label("duplicates-similar-explainer-text", &mut cx).unwrap();
    assert!(
        text.contains(&format!("pHash within {}", l.phash)),
        "{text}"
    );
    assert!(
        text.contains(&format!("dHash within {}", l.dhash)),
        "{text}"
    );
    assert!(
        text.contains(&format!("shape within {}%", l.aspect_percent.round())),
        "{text}"
    );
    assert_eq!(text, duplicates::explainer_text());
}

#[gpui_kit::test]
fn scenario_duplicate_review_explainer_from_a_group(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    // Tall enough that the group's "similar shots nearby" line is on screen.
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(2400.0)));
    // A group with similar shots nearby, then its "Show similar shots".
    open_group(&view, &backend, &mut cx, |d| {
        !d.group.suggestions.is_empty()
    });
    settle(&view, &mut cx);
    assert!(
        present("duplicates-related-info", &mut cx),
        "an info button on the line"
    );
    click("duplicates-open-suggestions", &mut cx);
    settle(&view, &mut cx);
    assert!(cx.update(|_, cx| view.read(cx).explainer_shown()));
    assert!(exists("duplicates-similar-explainer", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_explainer_stays_dismissed(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    {
        let t = template();
        std::fs::create_dir_all(dirs.data()).unwrap();
        for entry in std::fs::read_dir(&t.dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_file() && !p.to_string_lossy().ends_with(".lock") {
                std::fs::copy(&p, dirs.data().join(p.file_name().unwrap())).unwrap();
            }
        }
    }
    let show = |shell: &Entity<Shell>, vcx: &mut VisualTestContext| {
        shell.update_in(vcx, |s, w, cx| s.show_view(ViewId::Duplicates, w, cx));
        wait_until(vcx, "the duplicates view", |cx| {
            cx.update(|_, cx| duplicates::current(cx).is_some_and(|v| v.read(cx).list().is_some()))
        });
        vcx.update(|_, cx| duplicates::current(cx).unwrap())
    };
    {
        let backend = Arc::new(CatalogBackend::open(&dirs.data()).unwrap());
        init_app(cx, backend, Some(&dirs));
        let (shell, mut vcx) = open(cx);
        wait_loaded(&shell, &mut vcx);
        let view = show(&shell, &mut vcx);
        open_similar(&view, &mut vcx);
        click("duplicates-similar-explainer-ok", &mut vcx);
        assert!(!exists("duplicates-similar-explainer", &mut vcx));
        shell.update_in(&mut vcx, |s, w, cx| s.save_now(w, cx));
    }
    // A restart: the explainer stays dismissed, and the tab's info button shows it again.
    let (shell, mut vcx) = open(cx);
    wait_loaded(&shell, &mut vcx);
    let view = show(&shell, &mut vcx);
    open_similar(&view, &mut vcx);
    assert!(
        !exists("duplicates-similar-explainer", &mut vcx),
        "stays dismissed after a restart"
    );
    click("duplicates-similar-info", &mut vcx);
    assert!(
        exists("duplicates-similar-explainer", &mut vcx),
        "the info button shows it"
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_burst_pair_reason(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let all = open_similar(&view, &mut cx);
    let ix = all
        .iter()
        .position(|s| {
            s.info.reason_kind() == Some(ps_service::groups::ReasonKind::CaptureTime)
                && s.time_delta_ms
                    .is_some_and(|d| (1_000..120_000).contains(&d))
        })
        .expect("a corpus burst pair taken seconds apart");
    let secs = all[ix].time_delta_ms.unwrap() / 1000;
    let want = format!("Look the same, but taken {secs} s apart");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_suggestion(ix, cx)));
    }
    assert_eq!(
        label(&format!("duplicates-suggestion-reason-{ix}"), &mut cx).as_deref(),
        Some(want.as_str()),
        "the row"
    );
    assert_eq!(
        label("duplicates-suggestion-delta", &mut cx).as_deref(),
        Some(want.as_str()),
        "the pair's headline"
    );
    assert_eq!(
        label("duplicates-suggestion-reason-line", &mut cx),
        Some(all[ix].info.explanation_detail()),
        "the distances and the rule under it"
    );
    // Its tooltip: both distances against the limits 6 and 8.
    let s = &all[ix].info;
    assert_eq!(
        s.explanation_detail(),
        format!(
            "pHash {} of 6, dHash {} of 8; a different capture time means a different shot, so they are kept separate",
            s.phash_distance, s.dhash_distance
        )
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_different_frames_reason(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let all = open_similar(&view, &mut cx);
    let ix = all
        .iter()
        .position(|s| s.info.reason_kind() == Some(ps_service::groups::ReasonKind::Frame))
        .expect("two converted burst frames that record different frame numbers");
    let Some(ps_service::groups::Contradiction::FrameId { a, b }) =
        all[ix].info.contradiction.clone()
    else {
        unreachable!()
    };
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_suggestion(ix, cx)));
    }
    let line = label(&format!("duplicates-suggestion-reason-{ix}"), &mut cx).unwrap();
    assert_eq!(
        label("duplicates-suggestion-delta", &mut cx).as_deref(),
        Some(line.as_str())
    );
    assert!(
        line.contains(&a) && line.contains(&b),
        "{line} names {a} and {b}"
    );
}

// ---- keep none: excluding a group (exclude-group-in-review) ------------------------------------------------

/// Members of `d` the catalog records as excluded by a user decision.
fn excluded_members(backend: &CatalogBackend, d: &ReviewDetail) -> Vec<FileId> {
    let scan = backend.scan().unwrap();
    ps_service::review::show(scan, &ReviewStore::in_memory(), d.group.id)
        .unwrap()
        .excluded
}

/// Size and modification time of every file under the template's corpus.
fn corpus_stamps() -> std::collections::BTreeMap<PathBuf, (u64, std::time::SystemTime)> {
    let root = template().dir.parent().unwrap().join("corpus");
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p);
            } else {
                out.insert(p, (m.len(), m.modified().unwrap()));
            }
        }
    }
    out
}

fn wait_row(
    view: &Entity<DuplicatesView>,
    cx: &mut VisualTestContext,
    what: &str,
    group: FileId,
    pred: impl Fn(&ps_service::review::ReviewRow) -> bool + 'static,
) {
    let v = view.clone();
    wait_until(cx, what, move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            !v.is_busy()
                && v.list()
                    .and_then(|l| l.rows.iter().find(|r| r.id == group))
                    .is_some_and(&pred)
        })
    });
}

#[gpui_kit::test]
fn scenario_duplicate_review_exclude_a_group_with_e(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        d.members().len() == 3 && !d.reviewed
    });
    let group = d.group.id;
    let before = corpus_stamps();
    cx.simulate_keystrokes("e");
    wait_row(&view, &mut cx, "the group excluded", group, |r| {
        r.keeper_excluded && r.reviewed && r.excluded == 3
    });
    let v = view.clone();
    wait_until(&mut cx, "the next unreviewed group", move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            v.selected() != Some(group) && v.detail().is_some_and(|d| !d.reviewed)
        })
    });
    let members: Vec<FileId> = d.members().iter().map(|m| m.file).collect();
    assert_eq!(excluded_members(&backend, &d), members);
    assert!(cx.update(|_, cx| view.read(cx).undo_available()));
    assert_eq!(corpus_stamps(), before, "no file changed");
}

#[gpui_kit::test]
fn scenario_duplicate_review_excluded_group_with_a_reason(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| d.members().len() >= 2);
    {
        let view = view.clone();
        cx.update(|window, cx| view.update(cx, |v, cx| v.ask_exclude(window, cx)));
    }
    assert!(present("duplicates-confirm-exclude", &mut cx));
    cx.simulate_input("not ours");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.confirm(cx)));
    }
    wait_row(&view, &mut cx, "the group excluded", d.group.id, |r| {
        r.keeper_excluded
    });
    let ids: Vec<ps_model::ItemId> = d
        .members()
        .iter()
        .map(|m| ps_model::ItemId::try_from(m.file).unwrap())
        .collect();
    let rows = backend.library().excluded_page(&ids).unwrap();
    assert_eq!(rows.len(), ids.len());
    for r in &rows {
        assert!(
            r.reasons.iter().any(|x| x == "excluded by you: not ours"),
            "{:?}",
            r.reasons
        );
    }
}

#[gpui_kit::test]
fn scenario_duplicate_review_excluded_group_listed_and_counted(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| !d.reviewed);
    let group = d.group.id;
    cx.simulate_keystrokes("e");
    wait_row(&view, &mut cx, "the group excluded", group, |r| {
        r.keeper_excluded
    });
    for _ in 0..2 {
        settle(&view, &mut cx);
        cx.simulate_keystrokes("r");
        settle(&view, &mut cx);
    }
    let v = view.clone();
    wait_until(&mut cx, "3 reviewed", move |cx| {
        cx.update(|_, cx| v.read(cx).list().is_some_and(|l| l.reviewed == 3))
    });
    let list = cx.update(|_, cx| view.read(cx).list().unwrap().clone());
    let (_, sub) = duplicates::progress_card_text(list.groups, list.reviewed);
    assert!(sub.starts_with("3 of"), "{sub}");
    assert!(
        list.rows
            .iter()
            .find(|r| r.id == group)
            .unwrap()
            .keeper_excluded
    );
}

#[gpui_kit::test]
fn scenario_duplicate_review_include_the_group_again(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| d.members().len() >= 2);
    let (group, keeper) = (d.group.id, d.group.keeper);
    cx.simulate_keystrokes("e");
    wait_row(&view, &mut cx, "the group excluded", group, |r| {
        r.keeper_excluded
    });
    // Back to the excluded group, then Include again.
    let d = open_group(&view, &backend, &mut cx, move |d| d.group.id == group);
    assert!(d.keeper_excluded());
    assert!(present("duplicates-excluded-chip", &mut cx));
    // The body agrees: no keeper is exported, and no copy is "of the keeper".
    assert!(present("duplicates-why-excluded", &mut cx));
    assert!(!present("duplicates-why", &mut cx));
    let shown = detail(&view, &mut cx);
    for m in shown.members() {
        let (label, _) = duplicates::edge_label(&shown, m);
        assert!(!label.contains("eeper"), "{label}");
    }
    assert_eq!(
        duplicates::edge_label(&shown, &shown.members()[0]).0,
        "Not exported"
    );
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.include_group(cx)));
    }
    wait_row(&view, &mut cx, "the group back", group, |r| {
        !r.keeper_excluded && r.excluded == 0
    });
    let now = detail(&view, &mut cx);
    assert!(now.excluded.is_empty());
    assert_eq!(now.group.keeper, keeper);
    assert!(excluded_members(&backend, &now).is_empty());
    assert!(!present("duplicates-excluded-chip", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_undo_an_exclusion(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = open_group(&view, &backend, &mut cx, |d| {
        !d.reviewed && d.members().len() >= 2
    });
    let group = d.group.id;
    cx.simulate_keystrokes("e");
    wait_row(&view, &mut cx, "the group excluded", group, |r| {
        r.keeper_excluded
    });
    assert!(present("duplicates-undo-exclude", &mut cx));
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.undo_exclude(cx)));
    }
    wait_row(&view, &mut cx, "the group as before", group, |r| {
        !r.keeper_excluded && r.excluded == 0 && !r.reviewed
    });
    assert!(excluded_members(&backend, &d).is_empty());
    assert!(!cx.update(|_, cx| view.read(cx).undo_available()));
}

#[gpui_kit::test]
fn exclude_and_include_are_in_the_palette(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, shell, _view, mut cx) = open_dups(cx, &data);
    let titles: Vec<&str> = cx.update(|_, cx| {
        ui_workspace::palette::CommandRegistry::commands(cx)
            .iter()
            .map(|c| c.title)
            .collect()
    });
    assert!(titles.contains(&"Exclude Group (Keep None)"));
    assert!(titles.contains(&"Include Group Again"));
    cx.simulate_keystrokes("secondary-k");
    cx.simulate_input("keep none");
    cx.run_until_parked();
    let rows = cx.update(|_, cx| shell.read(cx).palette().unwrap().read(cx).rows().to_vec());
    let first = rows.first().expect("a match");
    assert_eq!(first.title, "Exclude Group (Keep None)");
    // Its key, E, works only in the Duplicates view (`Duplicates && !Input`), like R and S, so the palette lists
    // no shortcut for it; `scenario_duplicate_review_exclude_a_group_with_e` presses it.
}

// ---- best-of-stacks: the Stacks tab ---------------------------------------------------------------------------

fn open_stacks(
    view: &Entity<DuplicatesView>,
    cx: &mut VisualTestContext,
) -> std::sync::Arc<ps_service::stacks::StacksView> {
    cx.simulate_keystrokes("t");
    let v = view.clone();
    wait_until(cx, "the stacks", move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            v.tab == Tab::Stacks
                && !v.is_busy()
                && !v.stacks_tab().loading
                && v.stacks_tab()
                    .view
                    .as_ref()
                    .is_some_and(|x| !x.stacks.stacks.is_empty())
        })
    });
    cx.update(|_, cx| view.read(cx).stacks_tab().view.clone().unwrap())
}

fn wait_stacks_reloaded(
    view: &Entity<DuplicatesView>,
    cx: &mut VisualTestContext,
    what: &str,
    pred: impl Fn(&ps_service::stacks::StacksView, &DuplicatesView) -> bool + 'static,
) {
    let v = view.clone();
    wait_until(cx, what, move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            !v.is_busy()
                && !v.stacks_tab().loading
                && v.stacks_tab().view.as_ref().is_some_and(|x| pred(x, v))
        })
    });
}

#[gpui_kit::test]
fn scenario_duplicate_review_open_a_stack(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    let s = &stacks.stacks.stacks[0];
    assert!(s.shots.len() >= 2);
    assert!(present("stacks-shots", &mut cx));
    let pick_ix = s.shots.iter().position(|f| *f == s.pick).unwrap();
    assert!(
        present(&format!("stacks-best-of-{pick_ix}"), &mut cx),
        "the pick is marked Best of"
    );
    assert!(present("stacks-why", &mut cx), "with its reasons");
    assert!(present("stacks-progress", &mut cx));
    let (main, _) = duplicates::stacks_progress_text(stacks.stacks.stacks.len() as u64, 0);
    assert_eq!(main, format!("{} left", stacks.stacks.stacks.len()));
}

#[gpui_kit::test]
fn scenario_duplicate_review_pick_with_a_number_key(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    let s = stacks.stacks.stacks[0].clone();
    let n = s.shots.iter().position(|f| *f != s.pick).unwrap() + 1;
    let chosen = s.shots[n - 1];
    let before = corpus_stamps();
    cx.simulate_keystrokes(&n.to_string());
    wait_stacks_reloaded(&view, &mut cx, "the new pick", move |v, _| {
        v.stack_of(chosen).is_some_and(|x| {
            x.pick == chosen && x.reason == ps_service::stacks::PickReason::PickedByYou
        })
    });
    assert_eq!(corpus_stamps(), before, "no file changed");
}

#[gpui_kit::test]
fn scenario_duplicate_review_review_stacks_with_r(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    assert!(stacks.stacks.stacks.len() >= 2);
    let first = stacks.anchor(&stacks.stacks.stacks[0]).unwrap();
    cx.simulate_keystrokes("r");
    let v = view.clone();
    wait_until(&mut cx, "reviewed and the next stack open", move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            !v.is_busy() && v.stacks_tab().reviewed.contains(&first) && v.stacks_tab().selected == 1
        })
    });
    let n = stacks.stacks.stacks.len() as u64;
    let (main, sub) = duplicates::stacks_progress_text(n, 1);
    assert_eq!(main, format!("{} left", n - 1));
    assert!(sub.starts_with("1 of"));
}

#[gpui_kit::test]
fn scenario_duplicate_review_take_out_with_s(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    let (i, s) = stacks
        .stacks
        .stacks
        .iter()
        .enumerate()
        .find(|(_, s)| s.shots.len() >= 3)
        .map(|(i, s)| (i, s.clone()))
        .expect("a stack of three");
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_stack(i, cx)));
    }
    cx.simulate_keystrokes("right");
    let out = s.shots[1];
    let rest = s.shots[0];
    cx.simulate_keystrokes("s");
    wait_stacks_reloaded(&view, &mut cx, "the shot taken out", move |v, _| {
        v.index.contains_key(&rest) && v.index.get(&out) != v.index.get(&rest)
    });
    let after = cx.update(|_, cx| view.read(cx).stacks_tab().view.clone().unwrap());
    assert_eq!(after.stack_of(rest).unwrap().shots.len(), s.shots.len() - 1);
}

#[gpui_kit::test]
fn scenario_duplicate_review_retune_from_the_header(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    open_stacks(&view, &mut cx);
    {
        let view = view.clone();
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                let t = ps_model::StackThresholds {
                    similarity: ps_model::StackSimilarity::Strict,
                    ..v.stack_thresholds(cx)
                };
                v.set_stack_thresholds(t, cx)
            })
        });
    }
    wait_stacks_reloaded(&view, &mut cx, "the strict stacks", |v, _| {
        v.thresholds.similarity == ps_model::StackSimilarity::Strict
    });
    let saved = cx.update(|_, cx| {
        ui_workspace::settings::AppSettings::get(cx)
            .review
            .stack_similarity
    });
    assert_eq!(
        saved,
        ps_model::StackSimilarity::Strict,
        "the setting is saved"
    );
    assert!(present("stacks-count", &mut cx));
}

#[gpui_kit::test]
fn scenario_duplicate_review_exclude_a_stack_with_e(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    let s = stacks.stacks.stacks[0].clone();
    let first = s.shots[0];
    let n = stacks.stacks.stacks.len();
    let before = corpus_stamps();
    cx.simulate_keystrokes("e");
    wait_stacks_reloaded(&view, &mut cx, "the stack excluded", move |v, _| {
        v.stack_of(first).is_none() && v.stacks.stacks.len() == n - 1
    });
    let files = stacks.files_of(&s);
    let d = backend
        .scan()
        .unwrap()
        .engine()
        .catalog()
        .read()
        .user_decisions_of(&files)
        .unwrap();
    assert!(
        files.iter().all(|f| d.contains_key(f)),
        "every copy of every shot is excluded"
    );
    assert_eq!(corpus_stamps(), before, "no file changed");
    assert!(present("stacks-undo-exclude", &mut cx));
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.stack_undo_exclude(cx)));
    }
    wait_stacks_reloaded(&view, &mut cx, "the stack back", move |v, _| {
        v.stack_of(first).is_some()
    });
}

#[gpui_kit::test]
fn scenario_duplicate_review_a_duplicate_group_in_a_stack(cx: &mut TestAppContext) {
    let (_tmp, data) = catalog_copy();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let stacks = open_stacks(&view, &mut cx);
    // The list draws every stack as a small pile.
    assert!(cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        window
            .try_find(gpui_kit::ElementId::from(("stacks-row-pile", 0usize)))
            .is_some()
    }));
    let Some((i, shot)) = stacks.stacks.stacks.iter().enumerate().find_map(|(i, s)| {
        s.shots
            .iter()
            .find(|f| stacks.copies.contains_key(f))
            .map(|f| (i, *f))
    }) else {
        return; // no stacked duplicate group in this corpus
    };
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.select_stack(i, cx)));
    }
    {
        let view = view.clone();
        cx.update(|_, cx| view.update(cx, |v, cx| v.open_group_of(shot, cx)));
    }
    let v = view.clone();
    wait_until(&mut cx, "the shot's group open", move |cx| {
        cx.update(|_, cx| {
            let v = v.read(cx);
            v.tab == Tab::Groups && v.detail().is_some_and(|d| d.group.keeper == shot)
        })
    });
}

/// Two drives holding the same photo, scanned; the keeper's drive is then labelled "Backup 2014", unplugged and
/// found offline by a refresh. Returns the scratch folder and the data folder.
fn offline_keeper_catalog() -> (tempfile::TempDir, PathBuf) {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(base).unwrap();
    let tmp = tempfile::tempdir_in(base).unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let rgb = ps_fixtures::media::photo_rgb(900, 600, 2014);
    let jpeg = ps_fixtures::media::encode_jpeg(&rgb, 900, 600, 90);
    for (d, folder) in [("drive-a", "DCIM"), ("drive-b", "Backup")] {
        std::fs::create_dir_all(root.join(d).join(folder)).unwrap();
        std::fs::write(root.join(d).join(folder).join("IMG_2014.JPG"), &jpeg).unwrap();
    }
    let data = root.join("data");
    let keeper_source = {
        let scan =
            ps_service::scan::ScanService::open(&data, ps_service::scan::ScanOptions::default())
                .unwrap();
        scan.add_source(&root.join("drive-a")).unwrap();
        scan.add_source(&root.join("drive-b")).unwrap();
        scan.start(&[]).unwrap();
        scan.wait().unwrap();
        let groups = scan.engine().catalog().read().group_memberships().unwrap();
        assert_eq!(groups.len(), 1, "{groups:?}");
        let keeper = groups[0].2[0];
        let rec = scan
            .engine()
            .catalog()
            .read()
            .file_by_id(keeper)
            .unwrap()
            .unwrap();
        let source = rec.key.source;
        let drive = if source.0 == 1 { "drive-a" } else { "drive-b" };
        std::fs::rename(root.join(drive), root.join("unplugged")).unwrap();
        let sources = scan.refresh_sources().unwrap();
        assert!(
            sources
                .iter()
                .any(|s| s.id == source && s.status != ps_model::SourceStatus::Online)
        );
        source
    };
    let c = rusqlite::Connection::open(data.join("catalog.db")).unwrap();
    let n = c
        .execute(
            "UPDATE source SET device_hint = 'class=rotational;label=Backup 2014' WHERE id = ?1",
            [keeper_source.0],
        )
        .unwrap();
    assert_eq!(n, 1);
    drop(c);
    (tmp, data)
}

#[gpui_kit::test]
fn scenario_duplicate_review_offline_member_and_keeper_are_marked(cx: &mut TestAppContext) {
    let (_tmp, data) = offline_keeper_catalog();
    let (_backend, _shell, view, mut cx) = open_dups(cx, &data);
    let d = detail(&view, &mut cx);
    let keeper = d.card(d.group.keeper).unwrap().clone();
    assert!(keeper.offline);
    assert_eq!(keeper.volume_label.as_deref(), Some("Backup 2014"));
    assert_eq!(keeper.drive(), "Backup 2014");
    // The keeper tile says it is offline and what to connect.
    assert_eq!(
        label("duplicates-keeper-offline", &mut cx).as_deref(),
        Some("Offline · connect “Backup 2014”")
    );
    // Its member card is marked; the copy on the connected drive is not.
    let n_of = |f: FileId| d.members().iter().position(|m| m.file == f).unwrap() + 1;
    let other = d
        .members()
        .iter()
        .find(|m| m.file != d.group.keeper)
        .unwrap()
        .file;
    assert!(!d.card(other).unwrap().offline);
    assert_eq!(
        label(
            &format!("duplicates-offline-{}", n_of(d.group.keeper)),
            &mut cx
        )
        .as_deref(),
        Some("Offline · “Backup 2014”")
    );
    assert!(!present(
        &format!("duplicates-offline-{}", n_of(other)),
        &mut cx
    ));
    // Without a label the source's name stands in; an online copy says nothing.
    let mut plain = keeper.clone();
    plain.volume_label = None;
    assert_eq!(
        duplicates::offline_text(&plain, true),
        format!("Offline · connect “{}”", plain.source)
    );
}

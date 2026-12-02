//! Spec `telemetry` "Published statement of what is sent": the README and the public schema page say it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

fn read(rel: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
    .unwrap()
}

#[test]
fn scenario_telemetry_readme_states_the_default_and_the_opt_ins() {
    let readme = read("README.md");
    let bullet = readme
        .split("- **No telemetry")
        .nth(1)
        .expect("the privacy bullet")
        .split("\n- **")
        .next()
        .unwrap()
        .replace('\n', " ");
    assert!(bullet.contains("unless you turn it on"));
    assert!(bullet.contains("By default the app sends nothing about you or your photos"));
    assert!(bullet.contains("health reports") && bullet.contains("crash reports"));
    assert!(bullet.contains("docs/telemetry.md"));
    let page = read("docs/telemetry.md")
        .replace("**", "")
        .replace('\n', " ");
    for needed in [
        "off until you turn them on",
        "Settings > General > Privacy",
        "PHOTOSQUIRREL_TELEMETRY=0",
        "DO_NOT_TRACK=1",
        "IP address",
        "daily counts",
    ] {
        assert!(page.contains(needed), "docs/telemetry.md lacks {needed:?}");
    }
    let notes = read("packaging/release-notes.md")
        .replace("**", "")
        .replace('\n', " ");
    assert!(
        notes.contains("off unless you turn it on"),
        "the release notes say so"
    );
}

//! `cargo xtask release-stats`: adoption from GitHub's public release data, with no change to the application and
//! nothing from any installation (spec `telemetry` "Adoption report from public data"; design D2).
//!
//! GitHub publishes only running download totals, so a series exists only if someone writes them down daily.
//! `--out <csv>` appends one dated row per asset (`date,tag,asset,download_count`), writing the file atomically
//! and leaving it untouched on any error. `--summary` prints the totals. A download is not an installation.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

const API: &str = "https://api.github.com/repos/szehnder/photosquirrel2/releases?per_page=100";

/// What the report is and is not, first in the file (and in the README of the `stats` branch).
pub const LIMITS: &str = "\
# PhotoSquirrel release download counts, read daily from GitHub's public release data.
# Limits: a download is not an installation, and an installation is not a successful update or a working app.
# Counts include bots, mirrors, CI and repeated downloads; GitHub does not document how it counts.
# update-manifest.json: its daily increase approximates installations with updates on that checked that day,
# as an upper bound (manual checks, the release round trip and bots fetch it too). Whether fetches through
# releases/latest/download/ are counted at all was checked once (see the update-telemetry change, task 2.1).
# The macOS .app.tar.gz is fetched only by the updater. AppImage, -setup.exe and .deb mix first installs and updates.
# Nothing here shows a failure, an operating system version or a rollback.
# GitHub disables scheduled workflows after 60 days without repository activity; a gap only loses resolution,
# because the counts are running totals.
date,tag,asset,download_count
";

/// One row of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub date: String,
    pub tag: String,
    pub asset: String,
    pub count: u64,
}

/// The rows of one GitHub `releases` response, dated `date`.
pub fn rows_from(releases: &Value, date: &str) -> Result<Vec<Row>> {
    let list = releases
        .as_array()
        .context("GitHub's answer is not a list of releases")?;
    let mut rows = Vec::new();
    for release in list {
        let tag = release["tag_name"]
            .as_str()
            .context("a release without a tag")?;
        for asset in release["assets"].as_array().into_iter().flatten() {
            rows.push(Row {
                date: date.to_owned(),
                tag: tag.to_owned(),
                asset: asset["name"]
                    .as_str()
                    .context("an asset without a name")?
                    .to_owned(),
                count: asset["download_count"]
                    .as_u64()
                    .context("an asset without a download_count")?,
            });
        }
    }
    Ok(rows)
}

/// The existing report text with `rows` appended (the header is written when the file is new).
pub fn append(existing: Option<&str>, rows: &[Row]) -> String {
    let mut text = existing.map_or_else(|| LIMITS.to_owned(), str::to_owned);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for r in rows {
        text.push_str(&format!("{},{},{},{}\n", r.date, r.tag, r.asset, r.count));
    }
    text
}

/// Write `text` to `path` atomically (a temporary file in the same folder, then a rename).
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("csv.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Fetch GitHub's releases. `GITHUB_TOKEN` is sent when it is set (in Actions) and nothing otherwise.
fn fetch() -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "photosquirrel-release-stats");
    if let Some(token) = std::env::var("GITHUB_TOKEN").ok().filter(|t| !t.is_empty()) {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    let mut resp = req.call().context("could not reach GitHub")?;
    let status = resp.status().as_u16();
    let limited = resp
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        == Some("0");
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if status != 200 {
        bail!(
            "GitHub answered {status}{}: the report was not changed",
            if limited { " (rate limit reached)" } else { "" }
        );
    }
    Ok(body)
}

/// Append today's rows to `out`, with `response` as GitHub's answer (a closure, so tests need no network).
pub fn snapshot(
    out: &Path,
    date: &str,
    response: impl FnOnce() -> Result<String>,
) -> Result<usize> {
    let body = response()?;
    let json: Value = serde_json::from_str(&body).context("GitHub's answer is not JSON")?;
    let rows = rows_from(&json, date)?;
    let existing = std::fs::read_to_string(out).ok();
    write_atomic(out, &append(existing.as_deref(), &rows))?;
    Ok(rows.len())
}

/// `cargo xtask release-stats`.
pub fn run(
    out: &Path,
    summary: bool,
    releases_json: Option<&Path>,
    date: Option<&str>,
) -> Result<()> {
    if summary {
        print!(
            "{}",
            summarize(
                &std::fs::read_to_string(out)
                    .with_context(|| format!("reading {}", out.display()))?
            )
        );
        return Ok(());
    }
    let today = date.map_or_else(crate::update_manifest::now_rfc3339, str::to_owned);
    let today = today.get(..10).unwrap_or(&today).to_owned();
    let n = snapshot(out, &today, || match releases_json {
        Some(p) => std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display())),
        None => fetch(),
    })?;
    println!(
        "release-stats: {n} rows for {today} appended to {}",
        out.display()
    );
    Ok(())
}

/// The package kind of an asset, for the summary.
pub fn kind_of(asset: &str) -> &'static str {
    if asset == "update-manifest.json" {
        "update manifest fetches"
    } else if asset.ends_with(".app.tar.gz") {
        "macOS updater payload (only the updater fetches it)"
    } else if asset.ends_with(".dmg") {
        "macOS .dmg (first installs)"
    } else if asset.ends_with(".AppImage") {
        "Linux AppImage (installs and updates)"
    } else if asset.ends_with("-setup.exe") {
        "Windows installer (installs and updates)"
    } else if asset.ends_with(".deb") {
        "Debian package (installs and updates)"
    } else if asset.ends_with(".tar.gz") || asset.ends_with(".zip") {
        "archives (manual downloads)"
    } else {
        "other files"
    }
}

fn parse(text: &str) -> Vec<Row> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with("date,"))
        .filter_map(|l| {
            let mut p = l.split(',');
            Some(Row {
                date: p.next()?.to_owned(),
                tag: p.next()?.to_owned(),
                asset: p.next()?.to_owned(),
                count: p.next()?.parse().ok()?,
            })
        })
        .collect()
}

/// Per release: downloads per package kind at the latest date, and the manifest's daily increases.
pub fn summarize(csv: &str) -> String {
    let rows = parse(csv);
    let mut out = String::from(
        "Downloads are not installations; manifest increases are an upper bound (see the file header).\n",
    );
    let tags: Vec<&str> = {
        let mut t: Vec<&str> = rows.iter().map(|r| r.tag.as_str()).collect();
        t.sort_unstable();
        t.dedup();
        t
    };
    for tag in tags {
        let of_tag: Vec<&Row> = rows.iter().filter(|r| r.tag == tag).collect();
        let Some(latest) = of_tag.iter().map(|r| r.date.as_str()).max() else {
            continue;
        };
        out.push_str(&format!("\n{tag} (as of {latest})\n"));
        let mut by_kind: BTreeMap<&str, u64> = BTreeMap::new();
        for r in of_tag.iter().filter(|r| r.date == latest) {
            *by_kind.entry(kind_of(&r.asset)).or_default() += r.count;
        }
        for (kind, n) in &by_kind {
            out.push_str(&format!("  {kind}: {n}\n"));
        }
        let mut manifest: Vec<(&str, u64)> = of_tag
            .iter()
            .filter(|r| r.asset == "update-manifest.json")
            .map(|r| (r.date.as_str(), r.count))
            .collect();
        manifest.sort_unstable();
        for w in manifest.windows(2) {
            out.push_str(&format!(
                "  manifest fetches {}: {}\n",
                w[1].0,
                w[1].1.saturating_sub(w[0].1)
            ));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn response(manifest: u64, appimage: u64) -> String {
        format!(
            r#"[{{"tag_name":"v0.6.0","assets":[
              {{"name":"update-manifest.json","download_count":{manifest}}},
              {{"name":"PhotoSquirrel-0.6.0-linux-x86_64.AppImage","download_count":{appimage}}},
              {{"name":"PhotoSquirrel-0.6.0-macos-universal.app.tar.gz","download_count":4}}]}}]"#
        )
    }

    #[test]
    fn scenario_telemetry_snapshot_appended() {
        let tmp = tempfile::tempdir().unwrap();
        let csv = tmp.path().join("stats/release-stats.csv");
        snapshot(&csv, "2027-03-02", || Ok(response(10, 5))).unwrap();
        snapshot(&csv, "2027-03-03", || Ok(response(25, 6))).unwrap();
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(
            text.starts_with(LIMITS),
            "the header carries the limits text"
        );
        assert!(text.contains("a download is not an installation"));
        let rows = parse(&text);
        assert_eq!(rows.len(), 6, "two dated rows per asset");
        let summary = summarize(&text);
        assert!(
            summary.contains("manifest fetches 2027-03-03: 15"),
            "{summary}"
        );
        assert!(
            summary.contains("Linux AppImage (installs and updates): 6"),
            "{summary}"
        );
        assert!(summary.contains("macOS updater payload"), "{summary}");
    }

    #[test]
    fn scenario_telemetry_github_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let csv = tmp.path().join("release-stats.csv");
        snapshot(&csv, "2027-03-02", || Ok(response(10, 5))).unwrap();
        let before = std::fs::read(&csv).unwrap();
        let e = snapshot(&csv, "2027-03-03", || {
            bail!("GitHub answered 403 (rate limit reached): the report was not changed")
        })
        .unwrap_err();
        assert!(e.to_string().contains("rate limit"));
        assert_eq!(std::fs::read(&csv).unwrap(), before, "unchanged");
        // An answer that is not a list of releases changes nothing either.
        assert!(snapshot(&csv, "2027-03-03", || Ok("{\"message\":\"x\"}".into())).is_err());
        assert_eq!(std::fs::read(&csv).unwrap(), before);
    }

    #[test]
    fn scenario_telemetry_stats_branch_absent_is_a_no_op() {
        let root = crate::workspace_root();
        let text = std::fs::read_to_string(root.join(".github/workflows/stats.yml")).unwrap();
        let (_, write) = text.split_once("\n  publish:").expect("a publish job");
        assert!(
            !write.contains("cargo"),
            "the job that can write compiles nothing"
        );
        assert!(write.contains("contents: write"));
        assert!(write.contains("git ls-remote --exit-code --heads origin stats"));
        let absent = write
            .find("stats branch does not exist")
            .expect("the notice");
        let push = write.find("git push").expect("a push");
        assert!(
            absent < push,
            "the absent-branch exit comes before any push"
        );
        // The read-only job that builds xtask holds no write permission.
        let read = text.split("\n  publish:").next().unwrap();
        assert!(!read.contains("contents: write"));
    }
}

//! `sources add|list|relink|remove`.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Serialize;

use ps_model::{SourceId, SourceStatus, Stage};
use ps_service::scan::{Confirmation, SourceInfo};

use super::{Ctx, table};
use crate::out::{bytes, emit};

#[derive(Serialize)]
pub struct SourceRow {
    pub id: SourceId,
    pub root: PathBuf,
    pub status: SourceStatus,
    pub device: String,
    pub volume_uuid: Option<String>,
    /// The filesystem keeps file ids across mounts (ADR-0112): `false` on FAT and exFAT, `null` when not recorded.
    pub stable_file_ids: Option<bool>,
    /// The volume's label, when it has one (ADR-0139).
    pub volume_label: Option<String>,
    /// When the root was last found online, Unix ms (ADR-0139); `null` when never recorded.
    pub last_seen_ms: Option<i64>,
    /// Another drive is mounted at the root (ADR-0139): offline; `sources relink` if the drive moved.
    pub other_volume: bool,
    pub total_bytes: Option<u64>,
    pub files: u64,
    pub analyzed: u64,
    pub failed: u64,
}

fn row(svc: &ps_service::scan::ScanService, s: &SourceInfo) -> Result<SourceRow> {
    let counts = svc.engine().catalog().read().stage_counts(s.id)?;
    let n = |want: &[Stage]| -> u64 {
        counts
            .iter()
            .filter(|(st, _)| want.contains(st))
            .map(|(_, n)| *n)
            .sum()
    };
    Ok(SourceRow {
        id: s.id,
        root: s.root.clone(),
        status: s.status,
        device: s.device.as_str().to_owned(),
        volume_uuid: s.volume_uuid.clone(),
        stable_file_ids: s.stable_file_ids,
        volume_label: s.volume_label.clone(),
        last_seen_ms: s.last_seen_ms,
        other_volume: s.other_volume,
        total_bytes: s.total_bytes,
        files: counts.iter().map(|(_, n)| *n).sum(),
        analyzed: n(&[Stage::Analyzed, Stage::Thumbed]),
        failed: n(&[Stage::Failed]),
    })
}

#[derive(Serialize)]
struct Added {
    source: SourceRow,
    folded: Vec<SourceId>,
}

pub fn add(ctx: &Ctx, path: &Path) -> Result<()> {
    let svc = ctx.service()?;
    let a = svc.add_source(path)?;
    let out = Added {
        source: row(&svc, &a.source)?,
        folded: a.folded,
    };
    emit(ctx.json, "sources add", &out, |o| {
        println!(
            "added source {} at {} ({}), not scanned yet: its size and fingerprint are recorded by its first scan",
            o.source.id,
            o.source.root.display(),
            o.source.device,
        );
        if !o.folded.is_empty() {
            println!(
                "folded existing sources into it: {}",
                o.folded
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        println!("next: photosquirrel-cli scan");
    })
}

pub fn list(ctx: &Ctx) -> Result<()> {
    let svc = ctx.reader()?;
    let rows: Vec<SourceRow> = svc
        .refresh_sources()?
        .iter()
        .map(|s| row(&svc, s))
        .collect::<Result<_>>()?;
    emit(ctx.json, "sources list", &rows, |rows| {
        if rows.is_empty() {
            println!("no sources yet: photosquirrel-cli sources add <folder>");
            return;
        }
        let cells: Vec<Vec<String>> = rows
            .iter()
            .map(|r| {
                vec![
                    r.id.to_string(),
                    r.status.as_str().to_owned(),
                    r.device.clone(),
                    r.files.to_string(),
                    r.analyzed.to_string(),
                    r.total_bytes.map_or("-".into(), bytes),
                    r.volume_label.clone().unwrap_or_else(|| "-".into()),
                    r.root.display().to_string(),
                ]
            })
            .collect();
        table(
            &[
                "ID", "STATUS", "DEVICE", "FILES", "ANALYZED", "SIZE", "LABEL", "ROOT",
            ],
            &cells,
        );
        for r in rows.iter().filter(|r| r.other_volume) {
            println!(
                "source {}: another drive is mounted at {}; if this source's drive is elsewhere: photosquirrel-cli sources relink {} <folder>",
                r.id,
                r.root.display(),
                r.id
            );
        }
    })
}

pub fn relink(ctx: &Ctx, id: i64, path: &Path) -> Result<()> {
    let svc = ctx.service()?;
    let s = svc.relink_source(SourceId(id), path)?;
    let r = row(&svc, &s)?;
    emit(ctx.json, "sources relink", &r, |r| {
        println!("source {} now at {}", r.id, r.root.display());
    })
}

#[derive(Serialize)]
struct Removed {
    id: SourceId,
    root: PathBuf,
    files_on_disk_touched: u64,
}

pub fn remove(ctx: &Ctx, id: i64, yes: bool) -> Result<()> {
    let svc = ctx.service()?;
    let id = SourceId(id);
    let Some(s) = svc.sources()?.into_iter().find(|s| s.id == id) else {
        bail!("unknown source {id}");
    };
    if !yes {
        if !std::io::stdin().is_terminal() {
            bail!(
                "refusing to remove source {id} without confirmation: pass --yes (standard input is not a terminal)"
            );
        }
        eprint!(
            "Remove source {id} ({})? Only its catalog records go; no file on disk is touched. [y/N] ",
            s.root.display()
        );
        std::io::stderr().flush()?;
        let mut answer = String::new();
        std::io::stdin().lock().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            bail!("not removed");
        }
    }
    svc.remove_source(id, Confirmation::Confirmed)?;
    let out = Removed {
        id,
        root: s.root,
        files_on_disk_touched: 0,
    };
    emit(ctx.json, "sources remove", &out, |o| {
        println!(
            "removed source {} ({}) from the catalog; nothing on disk was touched",
            o.id,
            o.root.display()
        );
    })
}

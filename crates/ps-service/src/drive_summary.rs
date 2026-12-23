//! The drive summary (change `drive-summary`, ADR-0143): for each source, before any export, what on it exists
//! nowhere else, what also exists on which other sources (online or not), what is in the library, and whether the
//! source may be called safe to wipe.
//!
//! Computed from the catalog: the files, the duplicate groups and the export ledger. No source is read. The library
//! folder is looked at only as the completion report looks at it (each copy is there with its recorded size); when
//! it is not reachable nothing counts as in the library. The rules are `ps_export::summary`'s.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::Serialize;

use ps_export::{CopyCheck, DriveSummary, SourceState, WipeBlocker, WipeVerdict};
use ps_model::{FileId, LedgerEntry, RelPath, RunStatus, SourceId, SourceStatus, path_to_bytes};

use crate::export::{Exports, Result};

/// A source as the summary names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DriveRef {
    pub id: SourceId,
    /// The folder's name.
    pub name: String,
    pub root: PathBuf,
    pub volume_label: Option<String>,
    pub online: bool,
    pub last_seen_ms: Option<i64>,
    /// When a scan that covered the source last ended.
    pub last_scan_ms: Option<i64>,
}

impl DriveRef {
    /// How a sentence names the source: its folder, with the drive's label when it has one.
    pub fn display_name(&self) -> String {
        match &self.volume_label {
            Some(label) => format!("“{}” on “{label}”", self.name),
            None => format!("“{}”", self.name),
        }
    }
}

/// One source's summary with its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DriveRow {
    pub drive: DriveRef,
    #[serde(flatten)]
    pub summary: DriveSummary,
}

/// Every source's summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DriveReport {
    /// The library the "in the library" figures are about (the one used last); `None`: nothing was exported yet.
    pub library: Option<PathBuf>,
    /// Whether that library's folder was found. When it was not, nothing counts as in the library.
    pub library_reachable: bool,
    pub drives: Vec<DriveRow>,
    /// The files of the "only on this drive" photos of the source asked for.
    #[serde(skip)]
    pub only_here_files: Vec<FileId>,
}

impl DriveReport {
    pub fn row(&self, id: SourceId) -> Option<&DriveRow> {
        self.drives.iter().find(|d| d.drive.id == id)
    }

    /// The name of a source in a sentence (its id when it is not among the rows).
    pub fn name_of(&self, id: SourceId) -> String {
        self.row(id).map_or_else(
            || format!("source {id}"),
            |r| {
                let mut n = r.drive.display_name();
                if !r.drive.online {
                    n.push_str(" (offline)");
                }
                n
            },
        )
    }

    /// The one-line summary of a source: whether it is safe to wipe, stated only when it is.
    pub fn headline(&self, row: &DriveRow) -> String {
        let s = &row.summary;
        match &s.verdict {
            WipeVerdict::InLibrary => format!(
                "Safe to wipe: all {} have a verified copy in the library.",
                photos(s.photos.count)
            ),
            WipeVerdict::OnOtherSources { sources } => format!(
                "Every photo here exists elsewhere, but {} of {} {} not in the library: only identical copies on {}. Safe to wipe only while {} kept.",
                count(s.on_other_sources_only.count),
                count(s.photos.count),
                if s.on_other_sources_only.count == 1 {
                    "is"
                } else {
                    "are"
                },
                self.names(sources),
                if sources.len() == 1 {
                    "that copy is"
                } else {
                    "those copies are"
                },
            ),
            WipeVerdict::NoPhotos => "No photos found here.".into(),
            WipeVerdict::NotSafe { blockers } => {
                if blockers == &[WipeBlocker::NotScanned] && s.files == 0 {
                    return "Not scanned yet: what is on this drive is not known.".into();
                }
                let only_here = blockers
                    .iter()
                    .any(|b| matches!(b, WipeBlocker::OnlyHere { .. }));
                let parts: Vec<String> = blockers.iter().map(blocker_text).collect();
                format!(
                    "{}: {}.",
                    if only_here {
                        "Not safe to wipe"
                    } else {
                        "Not known to be safe to wipe"
                    },
                    parts.join("; ")
                )
            }
        }
    }

    /// The breakdown under the headline, one statement per line.
    pub fn breakdown(&self, row: &DriveRow) -> Vec<String> {
        let s = &row.summary;
        let mut out = Vec::new();
        out.push(format!(
            "{} ({}) in {}. A photo is counted once, however many files here hold the same bytes.",
            capital(&photos(s.photos.count)),
            size(s.photos.bytes),
            files(s.photo_files)
        ));
        match (&self.library, self.library_reachable) {
            (None, _) => out.push("In the library: none (nothing has been exported yet).".into()),
            (Some(l), false) => out.push(format!(
                "In the library: not known. The library folder {} is not reachable, so nothing is counted as in the library.",
                l.display()
            )),
            (Some(_), true) => {
                let mut line = format!(
                    "In the library: {} ({}) with their own bytes",
                    count(s.in_library.count),
                    size(s.in_library.bytes)
                );
                if s.best_copy_in_library.count > 0 {
                    line.push_str(&format!(
                        ", {} more through the best copy of their duplicate group",
                        count(s.best_copy_in_library.count)
                    ));
                }
                line.push('.');
                out.push(line);
            }
        }
        let mut only = format!(
            "Only on this drive: {} ({}).",
            photos(s.only_here.count),
            size(s.only_here.bytes)
        );
        if s.other_version_elsewhere.count > 0 {
            only.push_str(&format!(
                " {} of them {} another version on another source (resized, re-saved or a better original); that is not a copy of these bytes.",
                count(s.other_version_elsewhere.count),
                if s.other_version_elsewhere.count == 1 { "has" } else { "have" },
            ));
            if s.best_copy_elsewhere.count > 0 {
                only.push_str(&format!(
                    " For {} of them the other version is the better one.",
                    count(s.best_copy_elsewhere.count)
                ));
            }
        }
        if s.compared_by_samples.count > 0 {
            only.push_str(&format!(
                " {} over 256 MB {} identified by samples and never counted as a copy of another file.",
                files(s.compared_by_samples.count),
                if s.compared_by_samples.count == 1 { "is" } else { "are" },
            ));
        }
        out.push(only);
        for a in &s.also_on {
            let name = self.name_of(a.source);
            if a.same_drive {
                out.push(format!(
                    "Also in {name}, another folder of this drive: {} (not a copy elsewhere).",
                    photos(a.photos.count)
                ));
            } else {
                out.push(format!(
                    "Also on {name}, byte for byte: {} ({}); {} of them not in the library.",
                    photos(a.photos.count),
                    size(a.photos.bytes),
                    count(a.not_in_library.count)
                ));
            }
        }
        if s.clutter.count > 0 {
            out.push(format!(
                "Excluded clutter (caches, graphics, too small, your exclusions): {} ({}), counted apart.",
                files(s.clutter.count),
                size(s.clutter.bytes)
            ));
        }
        if s.not_examined.count > 0 {
            out.push(format!(
                "Not examined yet: {}. Scan this source to the end.",
                files(s.not_examined.count)
            ));
        }
        if s.unreadable.count > 0 {
            out.push(format!(
                "Could not be read: {}. They may be photos.",
                files(s.unreadable.count)
            ));
        }
        if s.missing > 0 {
            out.push(format!(
                "Gone since they were scanned: {} (not counted).",
                files(s.missing)
            ));
        }
        out.push(
            "From the catalog: what the last scan of each source found. Nothing was read from a drive for this, and changes since that scan are not known."
                .into(),
        );
        out
    }

    fn names(&self, ids: &[SourceId]) -> String {
        let names: Vec<String> = ids.iter().map(|i| self.name_of(*i)).collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [head @ .., last] => format!("{} and {last}", head.join(", ")),
        }
    }
}

/// How a summary's headline reads, for a view's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Every photo has a verified copy in the library.
    Safe,
    /// Every photo exists elsewhere, some only as identical copies on other drives.
    Copies,
    /// Photos exist only on this drive.
    NotSafe,
    /// Not scanned, not examined, or no photos: nothing is said.
    Unknown,
}

impl DriveRow {
    pub fn standing(&self) -> Standing {
        match &self.summary.verdict {
            WipeVerdict::InLibrary => Standing::Safe,
            WipeVerdict::OnOtherSources { .. } => Standing::Copies,
            WipeVerdict::NoPhotos => Standing::Unknown,
            WipeVerdict::NotSafe { blockers } => {
                if blockers
                    .iter()
                    .any(|b| matches!(b, WipeBlocker::OnlyHere { .. }))
                {
                    Standing::NotSafe
                } else {
                    Standing::Unknown
                }
            }
        }
    }
}

fn blocker_text(b: &WipeBlocker) -> String {
    match b {
        WipeBlocker::NotScanned => "no scan of this source has finished".into(),
        WipeBlocker::OnlyHere { photos: n, bytes } => format!(
            "{} ({}) {} only on this drive",
            photos(*n),
            size(*bytes),
            if *n == 1 { "is" } else { "are" }
        ),
        WipeBlocker::NotExamined { files: n } => format!(
            "{} {} not been examined yet",
            files(*n),
            if *n == 1 { "has" } else { "have" }
        ),
        WipeBlocker::Unreadable { files: n } => format!("{} could not be read", files(*n)),
        WipeBlocker::RescanNeeded { files: n } => {
            format!(
                "{} must be rescanned before their duplicate groups can be trusted",
                files(*n)
            )
        }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// `1,234`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn photos(n: u64) -> String {
    format!("{} {}", count(n), if n == 1 { "photo" } else { "photos" })
}

fn files(n: u64) -> String {
    format!("{} {}", count(n), if n == 1 { "file" } else { "files" })
}

/// `1.2 GB`.
pub fn size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u + 1 < UNITS.len() {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

impl Exports<'_> {
    /// Every source's summary against the library used last (none: nothing counts as in the library). With
    /// `only_here_of`, also the files of that source's "only on this drive" photos.
    pub fn drive_summary(&self, only_here_of: Option<SourceId>) -> Result<DriveReport> {
        let library = self.last_library()?;
        let Some(root) = library else {
            return self.drive_summary_from(None, &[], &HashMap::new(), only_here_of);
        };
        let key = path_to_bytes(&root);
        // Read, never registered: a summary writes nothing.
        let r = self.catalog().read();
        let ledger = match r.export_libraries()?.into_iter().find(|l| l.root == key) {
            Some(l) => r.ledger(l.id)?,
            None => Vec::new(),
        };
        let checks = ps_export::check_library(&root, &ledger, false);
        self.drive_summary_from(Some(&root), &ledger, &checks, only_here_of)
    }

    /// The catalog part of [`Self::drive_summary`]: the summary for `ledger` rows whose library copies were
    /// checked as `checks` says (budget `drive-summary` measures this call).
    pub fn drive_summary_from(
        &self,
        library: Option<&Path>,
        ledger: &[LedgerEntry],
        checks: &HashMap<RelPath, CopyCheck>,
        only_here_of: Option<SourceId>,
    ) -> Result<DriveReport> {
        let best_of = match library {
            Some(l) => self.library_best_of(l)?,
            None => None,
        };
        let (files, d, groups) = self.derive_parts(ledger, checks, best_of)?;
        let r = self.catalog().read();
        let sources: Vec<ps_catalog::SourceRecord> = r
            .sources()?
            .into_iter()
            .filter(|s| s.folded_into.is_none())
            .collect();
        let runs = r.runs()?;
        let incomplete = |run: &ps_catalog::RunRecord, id: SourceId| {
            run.stats
                .get("incomplete_sources")
                .and_then(|v| v.as_array())
                .is_some_and(|ids| ids.iter().any(|v| v.as_i64() == Some(id.0)))
        };
        // Files that wait for the frame-identity re-read and bear on a source (ADR-0108): its own, and those of
        // the duplicate groups its files are in. One pass; nothing to do once every row is current.
        let stale: std::collections::HashSet<FileId> =
            r.files_awaiting_meta_reread()?.into_iter().collect();
        let mut rescan_of: HashMap<SourceId, u64> = HashMap::new();
        if !stale.is_empty() {
            let source_of: HashMap<FileId, SourceId> =
                files.iter().map(|f| (f.file, f.source)).collect();
            for f in &stale {
                if let Some(s) = source_of.get(f) {
                    *rescan_of.entry(*s).or_default() += 1;
                }
            }
            for g in &groups {
                let mut touched: Vec<SourceId> = g
                    .members
                    .iter()
                    .filter_map(|m| source_of.get(m).copied())
                    .collect();
                touched.sort_unstable();
                touched.dedup();
                if touched.len() < 2 {
                    continue;
                }
                for m in g.members.iter().filter(|m| stale.contains(m)) {
                    let own = source_of.get(m);
                    for t in touched.iter().filter(|t| Some(*t) != own) {
                        *rescan_of.entry(*t).or_default() += 1;
                    }
                }
            }
        }
        let rescan = sources
            .iter()
            .map(|s| rescan_of.get(&s.id).copied().unwrap_or(0));
        // Folders of one volume are one drive.
        let mut drive_keys: HashMap<&str, u64> = HashMap::new();
        let mut states = BTreeMap::new();
        let mut drive_refs = HashMap::new();
        for (s, rescan_needed) in sources.iter().zip(rescan) {
            let covering = || {
                runs.iter()
                    .filter(move |run| run.fill.is_none() && run.sources.contains(&s.id))
                    .filter(move |run| !incomplete(run, s.id))
            };
            let scanned =
                s.fingerprint.is_some() || covering().any(|run| run.status == RunStatus::Completed);
            let next = drive_keys.len() as u64;
            let drive = s
                .volume_uuid
                .as_deref()
                .map(|v| *drive_keys.entry(v).or_insert(next));
            states.insert(
                s.id,
                SourceState {
                    scanned,
                    rescan_needed,
                    drive,
                },
            );
            let root = ps_model::path_from_bytes(&s.root);
            let hint = s.device_hint.as_deref();
            drive_refs.insert(
                s.id,
                DriveRef {
                    id: s.id,
                    name: root.file_name().map_or_else(
                        || root.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    root,
                    volume_label: hint.and_then(ps_scan::source::VolumeInfo::label_from_hint),
                    online: s.status == SourceStatus::Online,
                    last_seen_ms: hint.and_then(ps_scan::source::VolumeInfo::seen_from_hint),
                    last_scan_ms: covering().filter_map(|run| run.ended_at_ms).max(),
                },
            );
        }
        let out = ps_export::summarize_drives(&files, &d, &groups, &states, only_here_of);
        Ok(DriveReport {
            library: library.map(Path::to_path_buf),
            library_reachable: library.is_some_and(Path::is_dir),
            drives: out
                .drives
                .into_iter()
                .filter_map(|summary| {
                    // A file row of a source that is no longer registered has no summary.
                    let drive = drive_refs.remove(&summary.source)?;
                    Some(DriveRow { drive, summary })
                })
                .collect(),
            only_here_files: out.only_here_files,
        })
    }
}

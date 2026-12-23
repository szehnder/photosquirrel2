//! The export plan (dry run, ADR-0004, ADR-0022). Planning only reads: the ledger rows, the library folder
//! (existence, sizes and times; hashes only of same-size files for adoption and of recorded copies whose time
//! changed, ADR-0044) and the free space. Nothing is written until the user confirms and [`crate::execute`]
//! runs the plan.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use ps_model::{
    ContentId, DatePrecision, FileId, Format, GroupId, LedgerEntry, LedgerKind, LedgerState,
    RelPath, SourceId,
};
use serde::Serialize;

use crate::date::{DateOrigin, DateSource};
use crate::disposition::CopyCheck;
use crate::input::{ExportInput, ExportUnit, KeeperFile, SourceInfo};
use crate::layout::{MAX_SUFFIX, candidate, collision_key, folder_of, join, split_name};
use crate::library::{Existing, LibraryProbe, check_copy, normalize, partial_of};
use crate::pairs::bundles;
use crate::profile::ProfileSettings;

/// Planned bytes reserved per sidecar and for the manifest when checking free space.
pub const SIDECAR_RESERVE_BYTES: u64 = 16 << 10;
pub const MANIFEST_RESERVE_BYTES: u64 = 1 << 20;

/// What happens to a planned file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedAction {
    /// Copy with the verified protocol.
    Copy,
    /// An identical file is already at the target: record it as exported, copy nothing.
    Adopt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlannedFile {
    /// Index into [`ExportInput::units`].
    pub unit: usize,
    pub file: FileId,
    pub source: SourceId,
    pub source_path: PathBuf,
    /// Library-relative target.
    pub target: RelPath,
    pub size: u64,
    pub mtime_ns: i64,
    pub content: ContentId,
    pub action: PlannedAction,
    /// Where the date of the target folder came from (ADR-0043).
    pub date_origin: DateOrigin,
    /// The precision of that date (a month folder for `month`, ADR-0069).
    pub date_precision: DatePrecision,
    /// The filing date itself (wall clock), when the keeper has one.
    pub capture: Option<ps_model::CaptureTime>,
    /// `file`, `source` and `source_path` are a byte-identical copy read in place of this keeper-set file,
    /// whose source is offline (ADR-0140). The target, the dates and `mtime_ns` are the keeper's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<InsteadOf>,
}

/// A source as a drive to connect: its name and, when recorded, its volume label (ADR-0139).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct DriveRef {
    pub source: SourceId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_label: Option<String>,
}

impl DriveRef {
    fn of(input: &ExportInput, source: SourceId) -> DriveRef {
        match input.source(source) {
            Some(s) => DriveRef {
                source,
                name: s.name.clone(),
                volume_label: s.label.clone().filter(|l| !l.is_empty()),
            },
            None => DriveRef {
                source,
                name: format!("source {source}"),
                volume_label: None,
            },
        }
    }

    /// `"Backup 2014" (drive-b)`, or `drive-b` without a label (or when the label is the name).
    pub fn display(&self) -> String {
        match &self.volume_label {
            Some(l) if *l != self.name => format!("\"{l}\" ({})", self.name),
            _ => self.name.clone(),
        }
    }
}

/// The keeper-set file a planned file is read in place of (ADR-0140).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InsteadOf {
    pub file: FileId,
    pub source: SourceId,
    pub source_name: String,
    /// The label of the keeper's volume, when recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_label: Option<String>,
    pub source_path: PathBuf,
}

impl InsteadOf {
    /// The keeper's (offline) drive.
    pub fn drive(&self) -> DriveRef {
        DriveRef {
            source: self.source,
            name: self.source_name.clone(),
            volume_label: self.volume_label.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BundleKind {
    Single,
    /// A RAW+JPEG keeper set (ADR-0014, ADR-0037).
    KeeperSet,
    /// A Live Photo still and its video.
    LivePhoto,
}

/// Files placed together with one stem and one collision suffix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlannedBundle {
    pub units: Vec<usize>,
    pub kind: BundleKind,
    pub files: Vec<PlannedFile>,
    /// `<stem>.xmp` to write; `None` when sidecars are off or one is already there.
    pub sidecar: Option<RelPath>,
    /// 1 = original name, n >= 2 = ` (n)`.
    pub suffix: u32,
    /// Files of the bundle already in the library. A bundle with no `files` and a `sidecar` only writes the
    /// sidecar of exported files that have none (a crashed sidecar write, or sidecars turned on, ADR-0045).
    /// An upgrade bundle (ADR-0092) lists the earlier copies it is a better copy of first, with
    /// `covers_group`.
    pub already: Vec<AlreadyExported>,
    /// Upgrade bundles: the earlier library copies these files are better copies of (manifest
    /// `better_copy_of`). Empty for every other bundle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub better_copy_of: Vec<RelPath>,
}

/// A keeper-set file that cannot be read now: its source is offline and no byte-identical copy is on an
/// online source (ADR-0140), or another file of its set is in that state. Listed, skipped, left pending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unavailable {
    pub unit: usize,
    pub file: FileId,
    pub source: SourceId,
    pub source_name: String,
    /// The label of the source's volume, when recorded (ADR-0139).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_label: Option<String>,
    /// Other offline sources holding a byte-identical copy: connecting any one of them, or the file's own
    /// source, makes it readable.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also_on: Vec<DriveRef>,
    /// This file could be read now (its source is online, or an identical online copy exists): it only waits
    /// for another file of its set, which stays whole.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub readable: bool,
}

impl Unavailable {
    /// The file's own drive.
    pub fn drive(&self) -> DriveRef {
        DriveRef {
            source: self.source,
            name: self.source_name.clone(),
            volume_label: self.volume_label.clone(),
        }
    }
}

/// Where a keeper-set file is read from: its own path, or a byte-identical online copy (ADR-0140).
struct ReadOf {
    file: FileId,
    source: SourceId,
    path: PathBuf,
    instead_of: Option<InsteadOf>,
}

fn online(input: &ExportInput, source: SourceId) -> bool {
    input.source(source).is_some_and(|s| s.online)
}

/// A member of `unit` is byte-identical to `f`: another file with the same *full* content identity. Sampled
/// identities (ADR-0011) are not proof of equal bytes and never match.
fn identical(c: &crate::input::CopyRef, f: &KeeperFile) -> bool {
    c.file != f.file
        && f.content.kind == ps_model::ContentIdKind::Full
        && c.content == Some(f.content)
}

/// Where `f` can be read now, if anywhere: itself when its source is online; else the first byte-identical
/// member on an online source, one at its own path before one in a quarantine folder.
fn read_of(input: &ExportInput, unit: &ExportUnit, f: &KeeperFile) -> Option<ReadOf> {
    if online(input, f.source) {
        return Some(ReadOf {
            file: f.file,
            source: f.source,
            path: input.source_path(f.source, f.read_path())?,
            instead_of: None,
        });
    }
    let mut candidates = unit
        .copies
        .iter()
        .filter(|c| identical(c, f) && online(input, c.source));
    let c = candidates
        .clone()
        .find(|c| c.read_from.is_none())
        .or_else(|| candidates.next())?;
    let keeper = DriveRef::of(input, f.source);
    Some(ReadOf {
        file: c.file,
        source: c.source,
        path: input.source_path(c.source, c.read_path())?,
        instead_of: Some(InsteadOf {
            file: f.file,
            source: f.source,
            source_name: keeper.name,
            volume_label: keeper.volume_label,
            source_path: input
                .source_path(f.source, f.read_path())
                .unwrap_or_default(),
        }),
    })
}

fn unavailable(input: &ExportInput, u: usize, f: &KeeperFile, readable: bool) -> Unavailable {
    let own = DriveRef::of(input, f.source);
    let mut also_on: Vec<DriveRef> = Vec::new();
    if !readable {
        for c in &input.units[u].copies {
            if identical(c, f) && c.source != f.source && !online(input, c.source) {
                let d = DriveRef::of(input, c.source);
                if !also_on.contains(&d) {
                    also_on.push(d);
                }
            }
        }
    }
    Unavailable {
        unit: u,
        file: f.file,
        source: f.source,
        source_name: own.name,
        volume_label: own.volume_label,
        also_on,
        readable,
    }
}

/// A keeper whose content the ledger records as exported to a library copy that is still there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AlreadyExported {
    pub unit: usize,
    pub file: FileId,
    pub library_rel_path: RelPath,
    #[serde(skip)]
    pub content: ContentId,
    /// The copy's full BLAKE3 from the ledger (for a sidecar that lists it).
    #[serde(skip)]
    pub full_hash: Option<[u8; 32]>,
    /// The copy is of another member of the group (`file`), not of a keeper-set file: the group's keeper
    /// changed after this copy was exported, and the copy covers the group (ADR-0092).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covers_group: bool,
}

/// An earlier library copy of a group whose keeper changed since (ADR-0092).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BetterCopyLibrary {
    /// The member the copy was made from.
    pub file: FileId,
    pub library_rel_path: RelPath,
    /// `ok`, or how another application changed it (ADR-0046).
    pub check: CopyCheck,
}

/// A file of the current keeper set, the better copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BetterCopyKeeper {
    pub file: FileId,
    pub source_path: PathBuf,
    pub format: Option<Format>,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// A group already in the library through an earlier member's copy whose current keeper set is not
/// (ADR-0092): nothing is copied for it unless the export upgrades (`ProfileSettings::upgrade`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BetterCopy {
    pub group: Option<GroupId>,
    /// Indices into [`ExportInput::units`].
    pub units: Vec<usize>,
    /// The earlier copies (usually one).
    pub library: Vec<BetterCopyLibrary>,
    /// The current keeper set, keeper first.
    pub keeper: Vec<BetterCopyKeeper>,
    /// The first keeper reason ("Why this copy").
    pub reason: Option<String>,
}

/// A keeper whose library copy is still at its recorded path but was changed since it was exported (another
/// application wrote into it, for example a photo app saving metadata). Reported; not copied again unless the
/// user asks (ADR-0046).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModifiedInLibrary {
    pub unit: usize,
    pub file: FileId,
    pub library_rel_path: RelPath,
    pub check: CopyCheck,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PlanTotals {
    /// Files to copy.
    pub files: u64,
    /// Bytes to copy.
    pub bytes: u64,
    /// Identical files already in place, to adopt.
    pub adopted: u64,
    /// Planned files read from a byte-identical copy because their keeper's source is offline (ADR-0140).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub substituted: u64,
    /// Planned files that got a ` (n)` suffix.
    pub collisions: u64,
    pub sidecars: u64,
    pub unavailable: u64,
    pub already_exported: u64,
    /// Keepers whose library copy was changed by another application (not copied again, ADR-0046).
    pub modified: u64,
    /// Planned files by where their filing date came from.
    pub dates: DateTotals,
    /// Already exported copies whose library folder differs from the one today's date rules choose: filed
    /// under earlier date rules, left where they are (ADR-0071). Informational.
    pub filed_under_earlier_rules: u64,
    /// Groups covered by an earlier member's library copy whose current keeper set is not in the library
    /// (ADR-0092), and the bytes of those keeper sets.
    pub better_copies: u64,
    pub better_copy_bytes: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Something the user should know before confirming the plan; the export can still run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PlanWarning {
    /// The library holds a PhotoSquirrel manifest but this catalog has no ledger rows for it: another catalog
    /// wrote it, so files already in it may be copied again into different folders (ADR-0071). Nothing is
    /// ever overwritten (ADR-0038).
    OtherCatalogLibrary,
}

impl std::fmt::Display for PlanWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanWarning::OtherCatalogLibrary => f.write_str(
                "this library was written by another catalog: files already in it may be copied again into \
                 different folders (nothing in it is overwritten)",
            ),
        }
    }
}

/// Planned files by filing-date origin (ADR-0043).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DateTotals {
    /// The file's own embedded date.
    pub own: u64,
    /// The embedded date of another copy in the duplicate group (the keeper lost its EXIF).
    pub other_copy: u64,
    pub file_name: u64,
    pub sidecar: u64,
    /// A date in a folder name (ADR-0069).
    pub folder_name: u64,
    /// Only the modification time: under `Undated/`.
    pub undated: u64,
}

impl DateTotals {
    pub fn add(&mut self, o: DateOrigin) {
        let slot = match (o.source, o.copy) {
            (DateSource::FileMtime, _) => &mut self.undated,
            (DateSource::Embedded { .. }, None) => &mut self.own,
            (DateSource::Embedded { .. }, Some(_)) => &mut self.other_copy,
            (DateSource::FileName, _) => &mut self.file_name,
            (DateSource::Sidecar, _) => &mut self.sidecar,
            (DateSource::FolderName, _) => &mut self.folder_name,
        };
        *slot += 1;
    }

    /// "Dates: 3 filed by another copy's date, 1 by its file name, 2 undated (file time only)", or `None` when
    /// every planned file is dated by its own metadata.
    pub fn note(&self) -> Option<String> {
        let parts: Vec<String> = [
            (
                self.other_copy,
                "filed by the date of another copy (no EXIF of their own)",
            ),
            (self.file_name, "dated by their file name"),
            (self.sidecar, "dated by an XMP sidecar"),
            (self.folder_name, "dated by their folder name"),
            (self.undated, "undated (file time only, under Undated/)"),
        ]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        (!parts.is_empty()).then(|| format!("Dates: {}.", parts.join(", ")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PlanBlocker {
    InsufficientSpace {
        required: u64,
        free: u64,
        shortfall: u64,
    },
}

impl std::fmt::Display for PlanBlocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanBlocker::InsufficientSpace {
                required,
                free,
                shortfall,
            } => write!(
                f,
                "not enough free space in the library: {required} bytes needed, {free} free ({shortfall} short)"
            ),
        }
    }
}

/// The dry-run result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Absolute, symlink-resolved library folder.
    pub library_root: PathBuf,
    pub settings: ProfileSettings,
    pub bundles: Vec<PlannedBundle>,
    pub unavailable: Vec<Unavailable>,
    pub already_exported: Vec<AlreadyExported>,
    /// Library copies changed by another application since they were exported (ADR-0046).
    pub modified: Vec<ModifiedInLibrary>,
    /// Groups already in the library through an earlier member's copy, with their better copy (ADR-0092).
    pub better_copies: Vec<BetterCopy>,
    pub totals: PlanTotals,
    pub free_bytes: Option<u64>,
    pub required_bytes: u64,
    /// Warnings shown with the plan (ADR-0071).
    pub warnings: Vec<PlanWarning>,
}

impl Plan {
    /// Why the export cannot start, if it cannot.
    pub fn blocker(&self) -> Option<PlanBlocker> {
        let free = self.free_bytes?;
        (free < self.required_bytes).then(|| PlanBlocker::InsufficientSpace {
            required: self.required_bytes,
            free,
            shortfall: self.required_bytes - free,
        })
    }

    pub fn files(&self) -> impl Iterator<Item = &PlannedFile> {
        self.bundles.iter().flat_map(|b| b.files.iter())
    }

    /// The drives that would make unavailable files readable, with how many files each would (a file with a
    /// byte-identical copy on a second offline drive counts for both), by name. Files that only wait for
    /// another file of their set are not counted.
    pub fn drives_to_connect(&self) -> Vec<(DriveRef, u64)> {
        let mut by: std::collections::BTreeMap<DriveRef, u64> = std::collections::BTreeMap::new();
        for u in self.unavailable.iter().filter(|u| !u.readable) {
            *by.entry(u.drive()).or_default() += 1;
            for d in &u.also_on {
                *by.entry(d.clone()).or_default() += 1;
            }
        }
        let mut out: Vec<(DriveRef, u64)> = by.into_iter().collect();
        out.sort_by(|a, b| (&a.0.name, a.0.source).cmp(&(&b.0.name, b.0.source)));
        out
    }

    /// Planned files read from a byte-identical copy in place of an offline keeper, per keeper drive.
    pub fn substituted_by_drive(&self) -> Vec<(DriveRef, u64)> {
        let mut by: std::collections::BTreeMap<DriveRef, u64> = std::collections::BTreeMap::new();
        for k in self.files().filter_map(|f| f.instead_of.as_ref()) {
            *by.entry(k.drive()).or_default() += 1;
        }
        let mut out: Vec<(DriveRef, u64)> = by.into_iter().collect();
        out.sort_by(|a, b| (&a.0.name, a.0.source).cmp(&(&b.0.name, b.0.source)));
        out
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("the library {} is inside the source \"{source_name}\" ({}); choose a folder outside every source", library.display(), source_root.display())]
    LibraryInsideSource {
        source_name: String,
        source_root: PathBuf,
        library: PathBuf,
    },
    #[error("the source \"{source_name}\" ({}) is inside the library {}; choose another library folder", source_root.display(), library.display())]
    SourceInsideLibrary {
        source_name: String,
        source_root: PathBuf,
        library: PathBuf,
    },
    #[error("no free name for {name} in {folder} (tried {MAX_SUFFIX} suffixes)")]
    NoFreeName { name: String, folder: String },
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Refuse a library inside a source or a source inside the library (export spec). Paths are normalized
/// (absolute, symlinks of the existing part resolved).
pub fn check_overlap(library: &Path, sources: &[SourceInfo]) -> Result<PathBuf, PlanError> {
    let lib = normalize(library)?;
    for s in sources {
        let root = normalize(&s.root)?;
        if lib.starts_with(&root) {
            return Err(PlanError::LibraryInsideSource {
                source_name: s.name.clone(),
                source_root: root,
                library: lib,
            });
        }
        if root.starts_with(&lib) {
            return Err(PlanError::SourceInsideLibrary {
                source_name: s.name.clone(),
                source_root: root,
                library: lib,
            });
        }
    }
    Ok(lib)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Free,
    Identical,
    Taken,
}

struct Planner<'a> {
    probe: &'a dyn LibraryProbe,
    reserved: HashSet<Vec<u8>>,
    /// Paths of `in_progress` ledger rows: a partial file there is ours, stale, removed before copying.
    in_progress: HashSet<Vec<u8>>,
    /// Sidecars the ledger records as written (`done` sidecar rows): collision key -> the content described.
    sidecars: HashMap<Vec<u8>, ContentId>,
    /// The same rows by content.
    sidecars_of: HashMap<ContentId, Vec<RelPath>>,
}

impl Planner<'_> {
    /// A sidecar we wrote for one of `contents` is at `rel` (ADR-0045): the name is ours to keep.
    fn our_sidecar(&self, rel: &RelPath, contents: &[ContentId]) -> io::Result<bool> {
        let key = collision_key(rel);
        Ok(!self.reserved.contains(&key)
            && self
                .sidecars
                .get(&key)
                .is_some_and(|c| contents.contains(c))
            && matches!(self.probe.existing(rel)?, Existing::File { .. }))
    }

    /// Name free apart from a possible stale partial of ours.
    fn free_name(&self, rel: &RelPath) -> io::Result<bool> {
        let key = collision_key(rel);
        if self.reserved.contains(&key) {
            return Ok(false);
        }
        if self.probe.existing(rel)? != Existing::Absent {
            return Ok(false);
        }
        Ok(self.probe.existing(&partial_of(rel))? == Existing::Absent
            || self.in_progress.contains(&key))
    }

    fn slot(&self, rel: &RelPath, f: &KeeperFile) -> io::Result<Slot> {
        if self.reserved.contains(&collision_key(rel)) {
            return Ok(Slot::Taken);
        }
        match self.probe.existing(rel)? {
            Existing::Absent => Ok(if self.free_name(rel)? {
                Slot::Free
            } else {
                Slot::Taken
            }),
            Existing::File { size, .. }
                if size == f.size && self.probe.identical(rel, &f.content, size)? =>
            {
                Ok(Slot::Identical)
            }
            _ => Ok(Slot::Taken),
        }
    }
}

/// The earlier library copies covering unit `u`'s group (ADR-0092): when no keeper-set file has a `done` copy
/// that is still at its path (valid or changed), the copies of other members that are (first valid one per
/// member, else its first changed one). `None`: the unit is planned as before (its own copies decide). Only
/// the stat-only copy check runs (a re-hash with `verify`, ADR-0044); no library file is read otherwise.
fn covered_by_member<'l>(
    input: &ExportInput,
    u: usize,
    done: &HashMap<ContentId, Vec<&'l LedgerEntry>>,
    probe: &dyn LibraryProbe,
    verify: bool,
) -> io::Result<Option<Vec<(FileId, &'l LedgerEntry, CopyCheck)>>> {
    let unit = &input.units[u];
    if unit.group.is_none() {
        return Ok(None);
    }
    let keeper: Vec<ContentId> = unit.files.iter().map(|f| f.content).collect();
    let members: Vec<(FileId, &Vec<&LedgerEntry>)> = unit
        .copies
        .iter()
        .filter_map(|c| {
            let content = c.content?;
            (!keeper.contains(&content))
                .then(|| done.get(&content).map(|rows| (c.file, rows)))
                .flatten()
        })
        .collect();
    if members.is_empty() {
        return Ok(None);
    }
    for c in &keeper {
        for e in done.get(c).into_iter().flatten() {
            if check_copy(probe, e, verify)? != CopyCheck::Missing {
                return Ok(None);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (file, rows) in members {
        let mut changed = None;
        let mut found = None;
        for e in rows {
            if !seen.insert(e.library_rel_path.clone()) {
                continue;
            }
            match check_copy(probe, e, verify)? {
                CopyCheck::Ok => {
                    found = Some((file, *e, CopyCheck::Ok));
                    break;
                }
                CopyCheck::Missing => {}
                c => {
                    changed.get_or_insert((file, *e, c));
                }
            }
        }
        if let Some(x) = found.or(changed) {
            out.push(x);
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// Build the plan. `ledger` holds this library's rows; `probe` reads the library.
pub fn plan(
    input: &ExportInput,
    ledger: &[LedgerEntry],
    library_root: &Path,
    probe: &dyn LibraryProbe,
    settings: ProfileSettings,
) -> Result<Plan, PlanError> {
    let library_root = check_overlap(library_root, &input.sources)?;

    let mut done: HashMap<ContentId, Vec<&LedgerEntry>> = HashMap::new();
    let mut in_progress = HashSet::new();
    let mut sidecars = HashMap::new();
    let mut sidecars_of: HashMap<ContentId, Vec<RelPath>> = HashMap::new();
    for e in ledger {
        match e.state {
            LedgerState::Done if e.kind == LedgerKind::Sidecar => {
                sidecars.insert(collision_key(&e.library_rel_path), e.content);
                sidecars_of
                    .entry(e.content)
                    .or_default()
                    .push(e.library_rel_path.clone());
            }
            LedgerState::Done => done.entry(e.content).or_default().push(e),
            LedgerState::InProgress => {
                in_progress.insert(collision_key(&e.library_rel_path));
            }
            // A suspect file stays where it is; its name is taken (the probe sees it), its content is not
            // exported there.
            LedgerState::Failed | LedgerState::Suspect => {}
        }
    }
    let mut p = Planner {
        probe,
        reserved: HashSet::new(),
        in_progress,
        sidecars,
        sidecars_of,
    };

    let mut groups = bundles(input, settings.live_pairs_together);
    // Deterministic order: folder, then primary name, then file id.
    groups.retain(|b| !input.units[b[0]].files.is_empty());
    groups.sort_by_cached_key(|b| {
        let f = &input.units[b[0]].files[0];
        (folder_of(f), f.name().to_ascii_lowercase(), f.file)
    });

    let mut out = Plan {
        library_root,
        settings,
        bundles: Vec::new(),
        unavailable: Vec::new(),
        already_exported: Vec::new(),
        modified: Vec::new(),
        better_copies: Vec::new(),
        totals: PlanTotals::default(),
        free_bytes: None,
        required_bytes: 0,
        warnings: Vec::new(),
    };
    // A manifest without any ledger row of ours: another catalog wrote this library (one stat, no read).
    if ledger.is_empty()
        && matches!(
            probe.existing(&crate::manifest::Manifest::rel_path())?,
            Existing::File { .. }
        )
    {
        out.warnings.push(PlanWarning::OtherCatalogLibrary);
    }

    for mut units in groups {
        // Groups whose keeper changed after an earlier member was exported are covered by that copy
        // (ADR-0092). Checked before the offline check: nothing needs reading for a covered group.
        let mut upgrading: Vec<(usize, Vec<AlreadyExported>)> = Vec::new();
        let mut covered_units = Vec::new();
        // Valid earlier copies of covered units that are not upgraded now (a Live Photo's video goes beside).
        let mut covering: Vec<AlreadyExported> = Vec::new();
        let was_pair = units.len() > 1;
        for &u in &units {
            let Some(cover) = covered_by_member(input, u, &done, probe, settings.verify_library)?
            else {
                continue;
            };
            covered_units.push(u);
            let unit = &input.units[u];
            let mut earlier = Vec::new();
            for (file, e, check) in &cover {
                p.reserved.insert(collision_key(&e.library_rel_path));
                if *check == CopyCheck::Ok {
                    let a = AlreadyExported {
                        unit: u,
                        file: *file,
                        library_rel_path: e.library_rel_path.clone(),
                        content: e.content,
                        full_hash: e.full_hash,
                        covers_group: true,
                    };
                    out.already_exported.push(a.clone());
                    earlier.push(a);
                } else {
                    out.modified.push(ModifiedInLibrary {
                        unit: u,
                        file: *file,
                        library_rel_path: e.library_rel_path.clone(),
                        check: *check,
                    });
                    earlier.push(AlreadyExported {
                        unit: u,
                        file: *file,
                        library_rel_path: e.library_rel_path.clone(),
                        content: e.content,
                        full_hash: None,
                        covers_group: true,
                    });
                }
            }
            out.totals.better_copies += 1;
            out.totals.better_copy_bytes += unit.files.iter().map(|f| f.size).sum::<u64>();
            out.better_copies.push(BetterCopy {
                group: unit.group,
                units: vec![u],
                library: cover
                    .iter()
                    .map(|(file, e, check)| BetterCopyLibrary {
                        file: *file,
                        library_rel_path: e.library_rel_path.clone(),
                        check: *check,
                    })
                    .collect(),
                keeper: unit
                    .files
                    .iter()
                    .map(|f| BetterCopyKeeper {
                        file: f.file,
                        source_path: input
                            .source_path(f.source, f.read_path())
                            .unwrap_or_default(),
                        format: f.format,
                        size: f.size,
                        width: f.width,
                        height: f.height,
                    })
                    .collect(),
                reason: unit.keeper_reasons.first().cloned(),
            });
            if settings.upgrade {
                // A better copy on an offline source is read from a byte-identical online copy (ADR-0140).
                let readable: Vec<bool> = unit
                    .files
                    .iter()
                    .map(|f| read_of(input, unit, f).is_some())
                    .collect();
                if readable.contains(&false) {
                    // Left for later: listed as unavailable, the group stays covered.
                    for (f, r) in unit.files.iter().zip(readable) {
                        out.unavailable.push(unavailable(input, u, f, r));
                    }
                } else {
                    upgrading.push((u, earlier));
                }
            } else {
                covering.extend(earlier.into_iter().filter(|a| {
                    cover
                        .iter()
                        .any(|(f, _, c)| *f == a.file && *c == CopyCheck::Ok)
                }));
            }
        }
        // Covered units are not copied, unless they are upgraded (copied beside their earlier copies).
        units.retain(|u| !covered_units.contains(u) || upgrading.iter().any(|(x, _)| x == u));
        if units.is_empty() {
            continue;
        }
        let is_upgrading = |u: usize| upgrading.iter().any(|(x, _)| *x == u);
        let all: Vec<(usize, &KeeperFile)> = units
            .iter()
            .flat_map(|&u| input.units[u].files.iter().map(move |f| (u, f)))
            .collect();
        // Where each file is read from: itself, or a byte-identical online copy when its source is offline
        // (ADR-0140). A bundle with a file that can be read from neither stays whole and unavailable.
        let reads: Vec<Option<ReadOf>> = all
            .iter()
            .map(|(u, f)| read_of(input, &input.units[*u], f))
            .collect();
        if reads.iter().any(Option::is_none) {
            for ((u, f), r) in all.iter().zip(&reads) {
                out.unavailable.push(unavailable(input, *u, f, r.is_some()));
            }
            continue;
        }
        let reads: HashMap<FileId, ReadOf> = all
            .iter()
            .zip(reads)
            .filter_map(|((_, f), r)| r.map(|r| (f.file, r)))
            .collect();

        // Keepers whose content is already in the library: a `done` ledger row whose copy is still there. The
        // row is trusted on the copy's size and recorded modification time; only a copy whose time changed
        // (or every copy, with `verify_library`) is re-hashed (ADR-0044). A copy still at its recorded path
        // whose bytes changed (another app wrote into it) is "changed in the library": reported, never copied
        // again unless the user asks (`recopy_modified`, ADR-0046).
        let mut todo = Vec::new();
        let mut already: Vec<AlreadyExported> = upgrading
            .iter()
            .flat_map(|(_, earlier)| earlier.iter().cloned())
            .collect();
        // A Live Photo whose still group is covered by an earlier copy (not upgraded now) and whose video is
        // not in the library: the video is copied beside that library still under its stem, so the pair stays
        // together (gate review of `heic-system-decoders`). Kept last in `already`, which shares its sidecar.
        let still_copy = (was_pair && upgrading.is_empty())
            .then(|| covering.first().cloned())
            .flatten();
        for (u, f) in &all {
            if is_upgrading(*u) {
                // No keeper-set file of an upgraded unit has a copy (else it would not be covered).
                todo.push((*u, *f));
                continue;
            }
            let mut found = None;
            let mut changed = None;
            for e in done.get(&f.content).into_iter().flatten() {
                match check_copy(probe, e, settings.verify_library)? {
                    CopyCheck::Ok => {
                        found = Some(*e);
                        break;
                    }
                    CopyCheck::Missing => {}
                    c @ (CopyCheck::SizeMismatch { .. } | CopyCheck::HashMismatch) => {
                        changed.get_or_insert((*e, c));
                    }
                }
            }
            if found.is_none()
                && !settings.recopy_modified
                && let Some((e, check)) = changed
            {
                p.reserved.insert(collision_key(&e.library_rel_path));
                out.modified.push(ModifiedInLibrary {
                    unit: *u,
                    file: f.file,
                    library_rel_path: e.library_rel_path.clone(),
                    check,
                });
                continue;
            }
            match found {
                Some(e) => {
                    p.reserved.insert(collision_key(&e.library_rel_path));
                    let a = AlreadyExported {
                        unit: *u,
                        file: f.file,
                        library_rel_path: e.library_rel_path.clone(),
                        content: f.content,
                        full_hash: e.full_hash,
                        covers_group: false,
                    };
                    out.already_exported.push(a.clone());
                    already.push(a);
                }
                None => todo.push((*u, *f)),
            }
        }
        if let Some(c) = &still_copy {
            already.push(c.clone());
        }
        // Copies exported under earlier date rules stay where they are (ADR-0071); count them.
        let today = folder_of(all[0].1);
        out.totals.filed_under_earlier_rules += already
            .iter()
            .filter(|a| !a.covers_group)
            .filter(|a| {
                a.library_rel_path
                    .parent()
                    .is_none_or(|p| p.as_bytes() != today.as_bytes())
            })
            .count() as u64;
        let mut contents: Vec<ContentId> = all.iter().map(|(_, f)| f.content).collect();
        // An upgrade shares the sidecar this export wrote for the group's earlier copy (ADR-0092).
        contents.extend(already.iter().filter(|a| a.covers_group).map(|a| a.content));
        let kind = if units.len() > 1 {
            BundleKind::LivePhoto
        } else if all.len() > 1 {
            BundleKind::KeeperSet
        } else {
            BundleKind::Single
        };
        if todo.is_empty() {
            if already.is_empty() {
                // Every file is a changed library copy: nothing to write.
                continue;
            }
            // Every file is in the library. With sidecars on and none of ours present, write the missing
            // sidecar next to the primary copy if that name is free (ADR-0045); a name taken by anything else
            // (a sidecar from before ledger rows, the user's own file) is left alone.
            if settings.sidecars {
                let mut ours = false;
                for rel in contents
                    .iter()
                    .filter_map(|c| p.sidecars_of.get(c))
                    .flatten()
                {
                    if matches!(probe.existing(rel)?, Existing::File { .. }) {
                        ours = true;
                        break;
                    }
                }
                let primary = &already[0].library_rel_path;
                let stem = split_name(primary.file_name()).0;
                let folder = primary
                    .parent()
                    .map(|f| f.display().into_owned())
                    .unwrap_or_default();
                if !ours
                    && let Some(rel) = join(&folder, &candidate(stem, b".xmp", 1))
                    && p.free_name(&rel)?
                {
                    p.reserved.insert(collision_key(&rel));
                    out.totals.sidecars += 1;
                    out.bundles.push(PlannedBundle {
                        units,
                        kind,
                        files: Vec::new(),
                        sidecar: Some(rel),
                        suffix: 1,
                        already,
                        better_copy_of: Vec::new(),
                    });
                }
            }
            continue;
        }

        // A bundle that gains a file completes next to its already exported primary (ADR-0071), whatever
        // folder today's date rules would choose. An upgrade goes beside the earlier copy (ADR-0092); a Live
        // Photo upgrade beside the library video.
        let live_video = (kind == BundleKind::LivePhoto && !upgrading.is_empty())
            .then(|| already.iter().find(|a| !a.covers_group))
            .flatten()
            .cloned();
        let folder = live_video
            .as_ref()
            .or(still_copy.as_ref())
            .or(already.first())
            .and_then(|a| a.library_rel_path.parent())
            .map_or(today, |p| p.display().into_owned());
        // A Live Photo upgrade whose still's name is taken copies the still and the video together under the
        // next free suffix, so the pair stays together.
        let pair_files: Vec<(usize, &KeeperFile)> = if live_video.is_some() {
            all.iter()
                .filter(|(u, f)| !is_upgrading(*u) && !todo.iter().any(|(_, t)| t.file == f.file))
                .copied()
                .collect()
        } else {
            Vec::new()
        };
        let sidecar_stem = split_name(todo[0].1.name()).0.to_vec();
        let mut chosen = None;
        'suffix: for n in 1..=MAX_SUFFIX {
            let mut keys = HashSet::new();
            let mut slots = Vec::with_capacity(todo.len());
            // First choice of a Live Photo upgrade: the still beside the library video with its stem.
            // A video whose still is covered: beside the library still with the still's stem.
            let video_stem = live_video
                .as_ref()
                .or(still_copy.as_ref())
                .filter(|_| n == 1)
                .map(|v| split_name(v.library_rel_path.file_name()).0.to_vec());
            let files_n: Vec<(usize, &KeeperFile)> = if n > 1 {
                todo.iter().chain(pair_files.iter()).copied().collect()
            } else {
                todo.clone()
            };
            for (_, f) in &files_n {
                let (own_stem, ext) = split_name(f.name());
                let stem = video_stem.as_deref().unwrap_or(own_stem);
                let Some(rel) = join(&folder, &candidate(stem, ext, n)) else {
                    continue 'suffix;
                };
                if !keys.insert(collision_key(&rel)) {
                    continue 'suffix;
                }
                let s = p.slot(&rel, f)?;
                if s == Slot::Taken {
                    continue 'suffix;
                }
                slots.push((rel, s));
            }
            let mut sidecar = None;
            if settings.sidecars {
                let stem = video_stem.as_deref().unwrap_or(&sidecar_stem);
                let Some(rel) = join(&folder, &candidate(stem, b".xmp", n)) else {
                    continue 'suffix;
                };
                if keys.contains(&collision_key(&rel)) {
                    continue 'suffix;
                }
                if p.free_name(&rel)? {
                    sidecar = Some(rel);
                } else if p.our_sidecar(&rel, &contents)? {
                    // Our own sidecar of this content (its copy was deleted and is copied again): keep the
                    // name and the sidecar as it is.
                } else {
                    // An existing sidecar is only acceptable next to our own identical files.
                    let ours = slots.iter().all(|(_, s)| *s == Slot::Identical)
                        && !p.reserved.contains(&collision_key(&rel))
                        && matches!(probe.existing(&rel)?, Existing::File { .. });
                    if !ours {
                        continue 'suffix;
                    }
                }
            }
            chosen = Some((n, slots, sidecar, files_n));
            break;
        }
        let Some((n, slots, sidecar, todo)) = chosen else {
            return Err(PlanError::NoFreeName {
                name: String::from_utf8_lossy(todo[0].1.name()).into_owned(),
                folder,
            });
        };

        let mut files = Vec::with_capacity(todo.len());
        for ((u, f), (target, slot)) in todo.iter().zip(slots) {
            p.reserved.insert(collision_key(&target));
            let action = if slot == Slot::Identical {
                out.totals.adopted += 1;
                PlannedAction::Adopt
            } else {
                out.totals.files += 1;
                out.totals.bytes += f.size;
                PlannedAction::Copy
            };
            if n > 1 {
                out.totals.collisions += 1;
            }
            // The copy read (ADR-0140); the keeper file itself unless its source is offline.
            let read = reads.get(&f.file);
            let instead_of = read.and_then(|r| r.instead_of.clone());
            if instead_of.is_some() {
                out.totals.substituted += 1;
            }
            files.push(PlannedFile {
                unit: *u,
                file: read.map_or(f.file, |r| r.file),
                source: read.map_or(f.source, |r| r.source),
                source_path: read.map(|r| r.path.clone()).unwrap_or_else(|| {
                    input
                        .source_path(f.source, f.read_path())
                        .unwrap_or_default()
                }),
                target,
                size: f.size,
                mtime_ns: f.mtime_ns,
                content: f.content,
                action,
                date_origin: f.date_origin,
                date_precision: f.precision,
                capture: f.capture,
                instead_of,
            });
            out.totals.dates.add(f.date_origin);
        }
        if let Some(s) = &sidecar {
            p.reserved.insert(collision_key(s));
            out.totals.sidecars += 1;
        }
        // Only an upgrade is a better copy of its earlier copies (a video beside a covered still is not).
        let better_copy_of = if upgrading.is_empty() {
            Vec::new()
        } else {
            already
                .iter()
                .filter(|a| a.covers_group)
                .map(|a| a.library_rel_path.clone())
                .collect()
        };
        out.bundles.push(PlannedBundle {
            units,
            kind,
            files,
            sidecar,
            suffix: n,
            already,
            better_copy_of,
        });
    }

    out.totals.unavailable = out.unavailable.len() as u64;
    out.totals.already_exported = out.already_exported.len() as u64;
    out.totals.modified = out.modified.len() as u64;
    out.required_bytes = if out.totals.files + out.totals.sidecars == 0 {
        0
    } else {
        out.totals.bytes + out.totals.sidecars * SIDECAR_RESERVE_BYTES + MANIFEST_RESERVE_BYTES
    };
    out.free_bytes = probe.free_space()?;
    Ok(out)
}

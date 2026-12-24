//! The engine API (ADR-0027 wraps it in `ps-service`): sources, runs and their control.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use ps_catalog::{Catalog, Command, NewSource, RunRecord, SourceRecord, ThumbStore};
use ps_model::{
    DeviceClass, IdStability, ProgressSnapshot, RelPath, RunStatus, ScanRunId, SourceId,
    SourceStatus, path_from_bytes, path_to_bytes,
};

use crate::control::{Control, ControlState};
use crate::error::{Result, ScanError};
use crate::memory::ByteBudget;
use crate::options::ScanOptions;
use crate::pipeline::{RunCtx, RunSource, execute, normalize_root};
use crate::post::{GroupEngine, RegroupReport};
use crate::progress::Progress;
use crate::report::RunSummary;
use crate::source::{self, Overlap, VolumeInfo};
use crate::walk::WalkError;

/// A source as the engine reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceInfo {
    pub id: SourceId,
    pub root: PathBuf,
    pub status: SourceStatus,
    pub volume_uuid: Option<String>,
    /// Device class detected when the source was added.
    pub device: DeviceClass,
    pub total_bytes: Option<u64>,
    /// Files sampled into the content fingerprint (at most 64).
    pub fingerprint_samples: usize,
    pub added_at_ms: i64,
    /// Whether the source's filesystem keeps file ids across mounts (ADR-0112): `false` on FAT and exFAT, `None`
    /// when not recorded (a source not scanned since ADR-0112, or Windows, which collects none).
    pub stable_file_ids: Option<bool>,
    /// The label of the source's volume, when it has one (ADR-0139).
    pub volume_label: Option<String>,
    /// When the source's root was last found online, Unix ms (ADR-0139): at a scan start, a re-link or a refresh by
    /// the catalog's owner. `None` for a source not seen since this was recorded.
    pub last_seen_ms: Option<i64>,
    /// The last refresh found a folder at the root on another volume than the recorded one (ADR-0139): another
    /// drive is mounted at this path, and a re-link is what brings the source back. Set by
    /// [`Scanner::refresh_sources`] only; never stored.
    pub other_volume: bool,
}

impl SourceInfo {
    fn from_record(r: &SourceRecord) -> SourceInfo {
        SourceInfo {
            id: r.id,
            root: path_from_bytes(&r.root),
            status: r.status,
            volume_uuid: r.volume_uuid.clone(),
            device: r
                .device_hint
                .as_deref()
                .and_then(VolumeInfo::class_from_hint)
                .unwrap_or_default(),
            total_bytes: r.total_bytes,
            fingerprint_samples: r
                .fingerprint
                .as_deref()
                .map_or(0, |f| source::decode(f).len()),
            added_at_ms: r.added_at_ms,
            stable_file_ids: r
                .device_hint
                .as_deref()
                .and_then(VolumeInfo::ids_from_hint)
                .and_then(IdStability::stable_file_ids),
            volume_label: r
                .device_hint
                .as_deref()
                .and_then(VolumeInfo::label_from_hint),
            last_seen_ms: r
                .device_hint
                .as_deref()
                .and_then(VolumeInfo::seen_from_hint),
            other_volume: false,
        }
    }
}

/// The result of adding a source.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedSource {
    pub source: SourceInfo,
    /// Existing sources inside the new root that were folded into it (ADR-0006).
    pub folded: Vec<SourceId>,
}

/// Explicit confirmation for destructive-adjacent catalog operations (ADR-0004).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    Confirmed,
    NotConfirmed,
}

struct ActiveRun {
    run: ScanRunId,
    ctx: Arc<RunCtx>,
    thread: Mutex<Option<JoinHandle<RunSummary>>>,
    summary: Mutex<Option<RunSummary>>,
}

impl ActiveRun {
    fn finished(&self) -> bool {
        self.summary.lock().is_some()
            || self
                .thread
                .lock()
                .as_ref()
                .is_none_or(JoinHandle::is_finished)
    }

    fn join(&self) -> Option<RunSummary> {
        if let Some(t) = self.thread.lock().take() {
            match t.join() {
                Ok(s) => *self.summary.lock() = Some(s),
                Err(_) => log::error!("scan run {} thread panicked", self.run),
            }
        }
        self.summary.lock().clone()
    }
}

/// The scan engine over one catalog.
pub struct Scanner {
    catalog: Arc<Catalog>,
    thumbs: Arc<ThumbStore>,
    /// Read when a run starts ([`Scanner::set_options`] never reaches a running one).
    opts: Mutex<ScanOptions>,
    active: Mutex<Option<Arc<ActiveRun>>>,
    recovered: Vec<ScanRunId>,
    groups: Arc<GroupEngine>,
    /// One decode budget for every run of this scanner (ADR-0100): an abandoned AVIF decode of a cancelled run
    /// keeps its bytes counted in the next run until its thread ends.
    decode_budget: Arc<crate::memory::DecodeBudget>,
    /// The background shot-quality fill (ADR-0135) and the flag that ends it.
    shot_fill: Mutex<Option<std::thread::JoinHandle<()>>>,
    shot_fill_stop: Arc<std::sync::atomic::AtomicBool>,
    /// Roots whose online check has not returned (ADR-0136).
    checking: Arc<Mutex<HashMap<CheckKey, Arc<CheckSlot>>>>,
}

impl std::fmt::Debug for Scanner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scanner")
            .field("catalog", &self.catalog.path())
            .field("opts", &*self.opts.lock())
            .finish_non_exhaustive()
    }
}

/// Migration 25's one-time task (ADR-0111): videos catalogued with a placeholder before migration 24 (a version
/// without a poster-frame tool) get the placeholder reason and generation their stored thumbnail records, or "no
/// poster-frame tool" when it records none (0.2.0), so their tiles say why and the No preview filter and counts
/// list them. Videos with a poster frame are left as they are; only the placeholders' records are read in full.
/// One root check in flight: its answer once the thread has it, and the wake-up of everyone waiting for it.
#[derive(Default)]
struct CheckSlot {
    up: Mutex<Option<RootState>>,
    done: parking_lot::Condvar,
}

/// A check is identified by the root and the volume UUID recorded for it.
type CheckKey = (PathBuf, Option<String>);

/// Owns one check's slot for the thread running it: whatever happens (an answer, or a panic that unwinds), the entry
/// leaves the map, the slot gets an answer (offline when there was none) and the waiters wake.
struct CheckGuard {
    map: Arc<Mutex<HashMap<CheckKey, Arc<CheckSlot>>>>,
    key: CheckKey,
    slot: Arc<CheckSlot>,
    /// What the check found; none when it panicked (the root then reads as missing).
    answer: Option<RootState>,
}

impl CheckGuard {
    fn finish(mut self, up: RootState) {
        self.answer = Some(up);
    }
}

impl Drop for CheckGuard {
    fn drop(&mut self) {
        // The answer is published only once the check has left the table, under the table's lock: whoever reads
        // an answer can be sure the next refresh will not find this finished check and join it. (Published first,
        // a refresh that came right after the one that read the answer joined the finished check and reported the
        // root's previous state.)
        let mut map = self.map.lock();
        map.remove(&self.key);
        *self.slot.up.lock() = Some(self.answer.unwrap_or(RootState::Missing));
        drop(map);
        self.slot.done.notify_all();
    }
}

/// What a root check found (ADR-0136, ADR-0139).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootState {
    /// The root is a folder on the recorded volume (or no volume was recorded, or none is known now).
    Online,
    /// No folder at the root, or the check did not answer.
    Missing,
    /// A folder is there, on a volume with another UUID than the recorded one: another drive at the path, or the
    /// empty mount point an unplugged drive left behind.
    OtherVolume,
}

/// The online check itself: the root is a folder and, when a volume UUID was recorded and one is found now, they match.
/// An empty mount point left behind by an unplugged drive is not the drive, and neither is another drive mounted at
/// the same path.
fn root_state(
    fs: &crate::fs::SourceFs,
    root: &Path,
    want: Option<&str>,
    probe: Option<&(dyn Fn(&Path) -> Option<String> + Send + Sync)>,
) -> RootState {
    if !fs.metadata(root).is_ok_and(|m| m.is_dir()) {
        return RootState::Missing;
    }
    let now = match probe {
        Some(p) => p(root),
        None => source::volume_uuid(root),
    };
    match (want, now) {
        (Some(want), Some(now)) if want != now => RootState::OtherVolume,
        _ => RootState::Online,
    }
}

/// A source's last-seen time is stored again only when the stored one is older than this (ADR-0139): a refresh
/// does not write for every look.
const SEEN_EVERY_MS: i64 = 60_000;

fn mark_video_placeholders(catalog: &Catalog, thumbs: &ThumbStore) -> ps_catalog::Result<()> {
    let task = ps_catalog::previews::VIDEO_PLACEHOLDER_TASK;
    let r = catalog.read();
    if !r.catalog_task_pending(task)? {
        return Ok(());
    }
    let mut stamps = Vec::new();
    for f in r.unmarked_video_rows()? {
        let Some(id) = f.identity else { continue };
        if thumbs.stored_kind(&id)? != Some(ps_model::ThumbKind::Placeholder) {
            continue;
        }
        let info = thumbs.get(&id)?.and_then(|t| t.placeholder);
        stamps.push((
            f.key,
            Some(ps_model::PreviewStamp {
                generation: info.as_ref().map_or(0, |p| p.generation),
                reason: info
                    .as_ref()
                    .and_then(|p| p.reason.as_ref())
                    .map_or(ps_model::PreviewReason::NoPosterTool, |x| x.kind()),
            }),
        ));
    }
    let n = stamps.len();
    if n > 0 {
        catalog.writer().submit(Command::SetPreview(stamps))?;
    }
    catalog
        .writer()
        .submit(Command::FinishCatalogTask(task.to_owned()))?;
    catalog.writer().flush()?;
    log::info!("video placeholder reasons: {n} videos marked");
    Ok(())
}

impl Scanner {
    /// Open the catalog and thumbnail store in `data_dir` and recover from a crash: runs left `running`
    /// become `interrupted` (ADR-0008).
    pub fn open(data_dir: &Path, opts: ScanOptions) -> Result<Scanner> {
        let catalog = Arc::new(Catalog::open(data_dir)?);
        let thumbs = Arc::new(ThumbStore::open(data_dir)?);
        Scanner::with_catalog(catalog, thumbs, opts)
    }

    /// Open the catalog in `data_dir` for read-only use: as an observer (listing, status and reports work,
    /// writes fail with `CatalogError::ReadOnly`, no run is marked interrupted, the owner lock is never
    /// taken), or as the owner only when the catalog must first be created or migrated
    /// (`Catalog::open_reader`). Only the owner, which holds the catalog's exclusive lock, ever recovers runs.
    pub fn open_or_observe(data_dir: &Path, opts: ScanOptions) -> Result<Scanner> {
        let catalog = Arc::new(Catalog::open_reader(
            data_dir,
            ps_catalog::OpenOptions::default(),
        )?);
        let thumbs = Arc::new(ThumbStore::open(data_dir)?);
        Scanner::with_catalog(catalog, thumbs, opts)
    }

    /// Use an already open catalog and store (one engine per catalog).
    pub fn with_catalog(
        catalog: Arc<Catalog>,
        thumbs: Arc<ThumbStore>,
        opts: ScanOptions,
    ) -> Result<Scanner> {
        // Only the owner (the process holding the catalog's exclusive lock, ADR-0005) marks runs left
        // `running` as interrupted: an observer may be looking at another process's live run.
        let before: Vec<ScanRunId> = if opts.recover_interrupted && !catalog.is_observer() {
            catalog
                .read()
                .runs()?
                .into_iter()
                .filter(|r| r.status == RunStatus::Running)
                .map(|r| r.id)
                .collect()
        } else {
            Vec::new()
        };
        if !before.is_empty() {
            catalog.writer().submit(Command::InterruptRunning)?;
            catalog.writer().flush()?;
        }
        if !catalog.is_observer()
            && let Err(e) = mark_video_placeholders(&catalog, &thumbs)
        {
            // Retried at the next open; meanwhile those videos draw as plain tiles, as before.
            log::warn!("video placeholder reasons: {e}");
        }
        let decode_budget = crate::memory::DecodeBudget::new(opts.decode_memory_cap);
        let shot_fill_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shot_fill = match opts.shot_quality_delay {
            Some(delay) if !catalog.is_observer() => crate::shot_quality::spawn_background(
                catalog.clone(),
                thumbs.clone(),
                delay,
                shot_fill_stop.clone(),
            ),
            _ => None,
        };
        Ok(Scanner {
            shot_fill: Mutex::new(shot_fill),
            shot_fill_stop,
            checking: Arc::default(),
            catalog,
            thumbs,
            opts: Mutex::new(opts),
            active: Mutex::new(None),
            recovered: before,
            groups: Arc::new(GroupEngine::new()),
            decode_budget,
        })
    }

    pub fn catalog(&self) -> &Arc<Catalog> {
        &self.catalog
    }

    pub fn thumbs(&self) -> &Arc<ThumbStore> {
        &self.thumbs
    }

    /// The options the next run starts with.
    pub fn options(&self) -> ScanOptions {
        self.opts.lock().clone()
    }

    /// Replace the options for runs started from now on (settings changes, ADR-0051). A running or paused run
    /// keeps the options it started with; a resumed interrupted or cancelled run is a new start and gets these.
    pub fn set_options(&self, opts: ScanOptions) {
        *self.opts.lock() = opts;
    }

    /// Change some options for runs started from now on (see [`Scanner::set_options`]).
    pub fn update_options(&self, f: impl FnOnce(&mut ScanOptions)) {
        f(&mut self.opts.lock());
    }

    /// The post-scan regroup engine.
    pub fn groups(&self) -> &Arc<GroupEngine> {
        &self.groups
    }

    /// Bring the stored duplicate groups up to date now (after constraint changes, source removal or folding,
    /// hash upgrades). Runs after each completed scan automatically.
    pub fn regroup(&self) -> Result<RegroupReport> {
        self.groups.refresh(&self.catalog)
    }

    /// The decode budget every run of this scanner shares (ADR-0100).
    pub fn decode_budget(&self) -> &Arc<crate::memory::DecodeBudget> {
        &self.decode_budget
    }

    /// Runs found `running` at open and marked `interrupted` (offered for resume).
    pub fn recovered_runs(&self) -> &[ScanRunId] {
        &self.recovered
    }

    // ---- sources ----------------------------------------------------------------------------------------

    fn records(&self) -> Result<Vec<SourceRecord>> {
        Ok(self
            .catalog
            .read()
            .sources()?
            .into_iter()
            .filter(|s| s.folded_into.is_none())
            .collect())
    }

    fn record(&self, id: SourceId) -> Result<SourceRecord> {
        self.records()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or(ScanError::NoSuchSource(id))
    }

    /// Sources (folded ones are part of their outer source and not listed).
    pub fn sources(&self) -> Result<Vec<SourceInfo>> {
        Ok(self
            .records()?
            .iter()
            .map(SourceInfo::from_record)
            .collect())
    }

    /// A registered export library, a folder inside one or a folder containing one is never a source: the
    /// library holds the copies PhotoSquirrel made, and the export refuses to write into a source.
    /// Libraries are found by the catalog's registry and on disk (`.photosquirrel/manifest.jsonl`), so one made by
    /// another catalog is refused too.
    fn refuse_export_library(&self, root: &Path) -> Result<()> {
        if let Some(library) = crate::walk::find_export_library(&self.options().fs, root) {
            return Err(ScanError::ExportLibrary {
                path: root.to_path_buf(),
                library,
            });
        }
        for lib in self.catalog.read().export_libraries()? {
            let library = path_from_bytes(&lib.root);
            if source::overlap(root, &library) != Overlap::Disjoint {
                return Err(ScanError::ExportLibrary {
                    path: root.to_path_buf(),
                    library,
                });
            }
        }
        Ok(())
    }

    /// Add a folder as a source (ADR-0006, ADR-0121): records its root and volume identity at a cost independent of
    /// the tree (no file is opened, no tree walked); its total size and fingerprint are recorded by its first
    /// completed scan. Never writes to the tree. A root inside an existing source is refused; existing sources
    /// inside the new root are folded into it.
    pub fn add_source(&self, path: &Path) -> Result<AddedSource> {
        let meta = match self.options().fs.metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ScanError::SourceMissing(path.to_path_buf()));
            }
            Err(e) => {
                return Err(ScanError::Io {
                    path: path.to_path_buf(),
                    source: e,
                });
            }
        };
        if !meta.is_dir() {
            return Err(ScanError::NotAFolder(path.to_path_buf()));
        }
        let root = normalize_root(path).map_err(|e| ScanError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        self.refuse_export_library(&root)?;
        let mut fold = Vec::new();
        for s in self.records()? {
            // Roots stored before verbatim prefixes were dropped (Windows) still compare by their plain form.
            let existing = ps_model::path::simplify_canonical(path_from_bytes(&s.root));
            match source::overlap(&root, &existing) {
                Overlap::Same => {
                    return Err(ScanError::AlreadySource {
                        path: root,
                        id: s.id,
                    });
                }
                Overlap::Inside(_) => {
                    return Err(ScanError::AlreadyCovered {
                        path: root,
                        by: s.id,
                        by_root: existing,
                    });
                }
                Overlap::Contains(prefix) => fold.push((s.id, prefix)),
                Overlap::Disjoint => {}
            }
        }
        if let Some(a) = self.active_unfinished()
            && fold
                .iter()
                .any(|(id, _)| a.ctx.sources.iter().any(|s| s.id == *id))
        {
            return Err(ScanError::RunActive(a.run));
        }
        // Folding re-keys the inner source's files under the outer one: its cleanup runs could no longer find
        // the files they moved (ADR-0063).
        for (inner, _) in &fold {
            let files = self.catalog.read().quarantined_count(*inner)?;
            if files > 0 {
                return Err(ScanError::HasQuarantinedFiles {
                    id: *inner,
                    files,
                    what: "adding a folder that contains it",
                });
            }
        }
        // Constant cost (ADR-0121): the volume facts come from the OS, and the total size and fingerprint are
        // recorded by the first completed scan. No file is opened and no folder below the root is listed here
        // (the export-library search lists folder kinds only, within its bounds).
        let mut volume = VolumeInfo {
            ids: Some(self.options().fs.probe_ids(&root).ids),
            ..source::volume_info(&root)
        };
        if let Some(f) = &self.options().device_class {
            volume.class = f(&root);
        }
        let hint = volume.hint();
        let id = self.catalog.writer().add_source(NewSource {
            root: path_to_bytes(&root),
            volume_uuid: volume.uuid.clone(),
            // Seen now (ADR-0139): the root was just found.
            device_hint: Some(
                ps_catalog::hint_with_seen(&hint, crate::pipeline::now_ms()).unwrap_or(hint),
            ),
            total_bytes: None,
            fingerprint: None,
        })?;
        for (inner, prefix) in &fold {
            self.catalog.writer().submit(Command::FoldSource {
                inner: *inner,
                outer: id,
                prefix: prefix.clone(),
            })?;
        }
        self.catalog.writer().flush()?;
        if !fold.is_empty() {
            // Folded files changed source and path: their grouping inputs changed.
            self.groups.refresh(&self.catalog)?;
        }
        Ok(AddedSource {
            source: SourceInfo::from_record(&self.record(id)?),
            folded: fold.into_iter().map(|(id, _)| id).collect(),
        })
    }

    /// Whether each source's root is reachable and is the same volume it was (ADR-0006), waiting at most `limit`
    /// for the answers (ADR-0136). `None` is no answer in time (a slow or hung mount), `Missing` and `OtherVolume`
    /// a definite "not a folder" and "not that volume" (ADR-0139). Every root runs on its own thread and all are waited for against one
    /// deadline, so a check takes at most the limit however many mounts hang. A check already running for the same
    /// root and recorded volume is joined, not repeated (a hung mount leaves one parked thread, not one per
    /// refresh); a record with another volume UUID starts its own check, so a joiner never takes an answer that was
    /// asked about a different drive.
    fn online_all(&self, records: &[SourceRecord], limit: Duration) -> Vec<Option<RootState>> {
        let opts = self.options();
        let deadline = Instant::now() + limit;
        let mut slots = Vec::with_capacity(records.len());
        for r in records {
            let key: CheckKey = (path_from_bytes(&r.root), r.volume_uuid.clone());
            let mut checking = self.checking.lock();
            if let Some(slot) = checking.get(&key) {
                slots.push(Some(slot.clone()));
                continue;
            }
            let slot = Arc::new(CheckSlot::default());
            let (fs, probe) = (opts.fs.clone(), opts.volume_uuid.clone());
            let (map, mine, k) = (self.checking.clone(), slot.clone(), key.clone());
            let spawned = std::thread::Builder::new()
                .name("source-online-check".into())
                .spawn(move || {
                    // A panic in the check drops the guard while unwinding: the root reads offline for this
                    // check and the map entry goes, so the next check asks again.
                    let guard = CheckGuard {
                        map,
                        key: k,
                        slot: mine,
                        answer: None,
                    };
                    let up =
                        root_state(&fs, &guard.key.0, guard.key.1.as_deref(), probe.as_deref());
                    guard.finish(up);
                });
            if spawned.is_err() {
                slots.push(None);
                continue;
            }
            checking.insert(key, slot.clone());
            slots.push(Some(slot));
        }
        slots
            .into_iter()
            .map(|slot| {
                let slot = slot?;
                let mut up = slot.up.lock();
                while up.is_none() {
                    if slot.done.wait_until(&mut up, deadline).timed_out() {
                        break;
                    }
                }
                *up
            })
            .collect()
    }

    /// Re-check every source's root and record online/offline (ADR-0006). Offline sources keep their
    /// files, metadata and thumbnails.
    pub fn refresh_sources(&self) -> Result<Vec<SourceInfo>> {
        let mut changed = false;
        let records = self.records()?;
        let scanning = self.active_unfinished().is_some();
        let up = self.online_all(&records, self.options().online_check_timeout);
        // An observer (another process owns the catalog, as for the CLI's read-only commands) cannot record a
        // status; it reports the fresh one without storing it.
        let observer = self.catalog.is_observer();
        let mut fresh = HashMap::new();
        let now = crate::pipeline::now_ms();
        for (r, up) in records.into_iter().zip(up) {
            let status = match up {
                Some(RootState::Online) => SourceStatus::Online,
                Some(RootState::Missing | RootState::OtherVolume) => SourceStatus::Offline,
                // No answer in time. A scan keeps the disk busy, so a slow answer then is not evidence the
                // drive went away: the stored status stands (ADR-0136).
                None if scanning => r.status,
                None => SourceStatus::Offline,
            };
            fresh.insert(r.id, (status, up == Some(RootState::OtherVolume)));
            // Seen online (ADR-0139): stored at most once a minute, and never by an observer.
            let seen = r
                .device_hint
                .as_deref()
                .and_then(VolumeInfo::seen_from_hint);
            if up == Some(RootState::Online)
                && !observer
                && seen.is_none_or(|s| now - s >= SEEN_EVERY_MS)
            {
                self.catalog.writer().submit(Command::SetSourceSeen {
                    source: r.id,
                    at_ms: now,
                })?;
                changed = true;
            }
            if status != r.status && !observer {
                self.catalog.writer().submit(Command::SetSourceStatus {
                    source: r.id,
                    status,
                })?;
                changed = true;
            }
        }
        if changed {
            self.catalog.writer().flush()?;
        }
        let mut infos = self.sources()?;
        for s in &mut infos {
            if let Some((status, other_volume)) = fresh.get(&s.id) {
                s.status = *status;
                s.other_volume = *other_volume;
            }
        }
        Ok(infos)
    }

    /// Re-link a source to a new root, confirmed only when the sampled content fingerprint matches
    /// (ADR-0006). The source keeps its id and history.
    pub fn relink_source(&self, id: SourceId, new_root: &Path) -> Result<SourceInfo> {
        let rec = self.record(id)?;
        if let Some(a) = self.active_unfinished()
            && a.ctx.sources.iter().any(|s| s.id == id)
        {
            return Err(ScanError::RunActive(a.run));
        }
        let (samples, has_results) = self.fingerprint_of(&rec)?;
        if samples.is_empty() && has_results {
            return Err(ScanError::NoFingerprint(id));
        }
        if !self
            .options()
            .fs
            .metadata(new_root)
            .is_ok_and(|m| m.is_dir())
        {
            return Err(ScanError::SourceMissing(new_root.to_path_buf()));
        }
        let root = normalize_root(new_root).map_err(|e| ScanError::Io {
            path: new_root.to_path_buf(),
            source: e,
        })?;
        self.refuse_export_library(&root)?;
        // A source no scan identified a file of has no results to protect: its rows are paths and stats only, so it
        // is re-linked without a check (ADR-0121).
        if !samples.is_empty() {
            self.check_fingerprint(id, &root, &samples)?;
        }
        let v = VolumeInfo {
            ids: Some(self.options().fs.probe_ids(&root).ids),
            ..source::volume_info(&root)
        };
        self.catalog.writer().submit(Command::RelinkSource {
            source: id,
            root: path_to_bytes(&root),
            volume_uuid: v.uuid.clone(),
            device_hint: Some(v.hint()),
        })?;
        self.catalog.writer().submit(Command::SetSourceSeen {
            source: id,
            at_ms: crate::pipeline::now_ms(),
        })?;
        self.catalog.writer().flush()?;
        Ok(SourceInfo::from_record(&self.record(id)?))
    }

    /// The fingerprint a re-link checks (ADR-0121): the recorded one, else the one the source's identified files
    /// give now (an unfinished first scan, or a stored empty one), and whether any of its files has a content
    /// identity (results a wrong re-link would attach to another drive).
    fn fingerprint_of(&self, rec: &SourceRecord) -> Result<(Vec<source::Sample>, bool)> {
        let rows =
            self.catalog
                .read()
                .source_measure_rows(rec.id, 1, source::FINGERPRINT_MAX_FILE)?;
        let samples = match rec.fingerprint.as_deref() {
            Some(f) if !source::measure_pending(Some(f)) => source::decode(f),
            _ => source::from_rows(&rows.identified),
        };
        Ok((samples, rows.any_identified))
    }

    /// Hash the sampled files under `root` and refuse a mismatch (ADR-0006).
    fn check_fingerprint(
        &self,
        id: SourceId,
        root: &Path,
        samples: &[source::Sample],
    ) -> Result<()> {
        let wanted: std::collections::HashSet<[u8; 32]> =
            samples.iter().map(|s| s.path_hash).collect();
        let mut known: HashMap<[u8; 32], RelPath> = HashMap::new();
        let mut after: Option<RelPath> = None;
        loop {
            let page = self.catalog.read().source_files(id, after.as_ref(), 4096)?;
            for f in &page {
                let h = source::path_hash(&f.key.path);
                if wanted.contains(&h) {
                    known.insert(h, f.key.path.clone());
                }
            }
            if page.len() < 4096 {
                break;
            }
            after = page.last().map(|f| f.key.path.clone());
        }
        let check = source::check(&self.options().fs, root, samples, &known)
            .map_err(|e| walk_err(root, e))?;
        if !check.accepted() {
            return Err(ScanError::FingerprintMismatch {
                path: root.to_path_buf(),
                mismatched: check.mismatched,
                samples: check.samples,
            });
        }
        Ok(())
    }

    /// Remove a source's catalog records after explicit confirmation. Files on disk are never touched.
    pub fn remove_source(&self, id: SourceId, confirm: Confirmation) -> Result<()> {
        if confirm != Confirmation::Confirmed {
            return Err(ScanError::NotConfirmed);
        }
        self.record(id)?;
        if let Some(a) = self.active_unfinished()
            && a.ctx.sources.iter().any(|s| s.id == id)
        {
            return Err(ScanError::RunActive(a.run));
        }
        // Its cleanup runs must stay undoable (ADR-0063).
        let files = self.catalog.read().quarantined_count(id)?;
        if files > 0 {
            return Err(ScanError::HasQuarantinedFiles {
                id,
                files,
                what: "removing the source",
            });
        }
        self.catalog
            .writer()
            .submit(Command::RemoveSource { source: id })?;
        self.catalog.writer().flush()?;
        // The removed files leave their groups (nothing on disk changes).
        self.groups.refresh(&self.catalog)?;
        Ok(())
    }

    // ---- runs -------------------------------------------------------------------------------------------

    fn active_unfinished(&self) -> Option<Arc<ActiveRun>> {
        self.active.lock().clone().filter(|a| !a.finished())
    }

    /// The active (running or paused) run.
    pub fn active_run(&self) -> Option<ScanRunId> {
        self.active_unfinished().map(|a| a.run)
    }

    /// Start a scan of `sources` (all sources when empty). Refused while another run is active.
    pub fn start_scan(&self, sources: &[SourceId]) -> Result<ScanRunId> {
        self.start_scan_with(sources, false)
    }

    /// [`Scanner::start_scan`], with `refresh_analysis` also refreshing the analysis of unchanged files without
    /// stored class facts in this run (ADR-0071; as [`ScanOptions::refresh_analysis`] does for every run).
    pub fn start_scan_with(
        &self,
        sources: &[SourceId],
        refresh_analysis: bool,
    ) -> Result<ScanRunId> {
        let mut slot = self.active.lock();
        self.ensure_idle(&slot)?;
        let records = self.run_sources(sources)?;
        let ids: Vec<SourceId> = records.iter().map(|r| r.id).collect();
        let refresh = refresh_analysis || self.options().refresh_analysis;
        let run = self.catalog.writer().start_run_with(ids, refresh)?;
        *slot = Some(self.spawn(run, records, refresh, None)?);
        Ok(run)
    }

    /// Start a Fill in previews job (ADR-0109) over `sources` (all when empty): re-decode the placeholders within
    /// `scope` that can become previews now ([`ps_catalog::WaitingRule`] of this scanner's decoders, generations
    /// and poster-frame tool), read once each, without walking any folder. Files on offline sources are counted and
    /// left waiting. A run like a scan: sampled progress, pause, resume and cancel, a regroup at the end.
    pub fn start_fill(
        &self,
        scope: ps_model::FillScope,
        sources: &[SourceId],
    ) -> Result<ScanRunId> {
        let mut slot = self.active.lock();
        self.ensure_idle(&slot)?;
        let records = self.run_sources(sources)?;
        let ids: Vec<SourceId> = records.iter().map(|r| r.id).collect();
        let run = self.catalog.writer().start_fill_run(ids, scope.clone())?;
        *slot = Some(self.spawn(run, records, false, Some(scope))?);
        Ok(run)
    }

    /// The placeholders of `sources` (all when empty) by format and reason, with how many this scanner's
    /// decoders, generations and poster-frame tool can fill in now (ADR-0109).
    pub fn preview_status(&self, sources: &[SourceId]) -> Result<Vec<ps_model::PreviewStatusRow>> {
        self.refresh_poster_tool();
        Ok(self
            .catalog
            .read()
            .preview_status(&self.waiting_rule(), sources)?)
    }

    /// Resolve the poster-frame tool again with the options' resolver (ADR-0114), when they have one: the
    /// configured tool when it is a file, else `ffmpeg` on `PATH`. Runs when a run starts and when the waiting
    /// counts are read; a few stats.
    pub fn refresh_poster_tool(&self) {
        let resolver = self.opts.lock().poster_tool_resolver.clone();
        if let Some(resolve) = resolver {
            let tool = resolve();
            self.opts.lock().poster_tool = tool;
        }
    }

    /// The waiting rule of the options the next run starts with.
    pub fn waiting_rule(&self) -> ps_catalog::WaitingRule {
        crate::pipeline::waiting_rule(&self.opts.lock())
    }

    /// The zone runs make instants local with (ADR-0070): the configured one, else the machine's.
    pub fn zone(&self) -> Arc<dyn ps_media::LocalZone> {
        zone_of(&self.opts.lock())
    }

    /// Resume a paused, cancelled or interrupted run (or a completed one that left sources incomplete):
    /// the sources are walked again and only unfinished files are processed (ADR-0008). A run paused in
    /// this process is simply un-paused.
    pub fn resume_run(&self, run: ScanRunId) -> Result<ScanRunId> {
        let mut slot = self.active.lock();
        if let Some(a) = slot.as_ref().filter(|a| !a.finished()) {
            if a.run == run {
                drop(slot);
                self.resume()?;
                return Ok(run);
            }
            return Err(ScanError::RunActive(a.run));
        }
        self.ensure_idle(&slot)?;
        let rec = self
            .catalog
            .read()
            .run(run)?
            .ok_or(ScanError::NoSuchRun(run))?;
        let incomplete =
            RunSummary::from_json(&rec.stats).is_some_and(|s| !s.incomplete_sources.is_empty());
        let resumable = matches!(
            rec.status,
            RunStatus::Paused | RunStatus::Cancelled | RunStatus::Interrupted
        ) || (rec.status == RunStatus::Completed && incomplete);
        if !resumable {
            return Err(ScanError::NotResumable {
                run,
                status: rec.status,
            });
        }
        let all = self.records()?;
        let records: Vec<SourceRecord> = all
            .into_iter()
            .filter(|s| rec.sources.contains(&s.id))
            .collect();
        if records.is_empty() {
            return Err(ScanError::NothingToScan);
        }
        self.catalog.writer().submit(Command::SetRunStatus {
            run,
            status: RunStatus::Running,
            stats: None,
        })?;
        self.catalog.writer().flush()?;
        // A refresh run resumes as a refresh run (ADR-0082), a Fill in previews job as one (ADR-0109).
        *slot = Some(self.spawn(run, records, rec.refresh_analysis, rec.fill.clone())?);
        Ok(run)
    }

    fn ensure_idle(&self, slot: &Option<Arc<ActiveRun>>) -> Result<()> {
        if let Some(a) = slot.as_ref().filter(|a| !a.finished()) {
            return Err(ScanError::RunActive(a.run));
        }
        // Another process may be scanning this catalog.
        if let Some(r) = self
            .catalog
            .read()
            .runs()?
            .into_iter()
            .find(|r| r.status == RunStatus::Running)
        {
            return Err(ScanError::RunActive(r.id));
        }
        Ok(())
    }

    fn run_sources(&self, wanted: &[SourceId]) -> Result<Vec<SourceRecord>> {
        let all = self.records()?;
        let out: Vec<SourceRecord> = if wanted.is_empty() {
            all
        } else {
            let mut v = Vec::new();
            for id in wanted {
                v.push(
                    all.iter()
                        .find(|s| s.id == *id)
                        .cloned()
                        .ok_or(ScanError::NoSuchSource(*id))?,
                );
            }
            v
        };
        if out.is_empty() {
            return Err(ScanError::NothingToScan);
        }
        Ok(out)
    }

    fn spawn(
        &self,
        run: ScanRunId,
        records: Vec<SourceRecord>,
        refresh: bool,
        fill: Option<ps_model::FillScope>,
    ) -> Result<Arc<ActiveRun>> {
        // The poster-frame tool available now (ADR-0114): installing ffmpeg needs no restart.
        self.refresh_poster_tool();
        let opts = self.options();
        let mut sources = Vec::with_capacity(records.len());
        // A drive that is spinning up or a share that is slow to answer gets the longer start limit.
        let ups = self.online_all(&records, opts.scan_start_check_timeout);
        for (r, online) in records.iter().zip(ups) {
            if online == Some(RootState::OtherVolume) {
                log::warn!(
                    "source {}: another volume is at {}; not scanned (re-link it if the drive moved)",
                    r.id,
                    path_from_bytes(&r.root).display()
                );
            }
            let online = online == Some(RootState::Online);
            let root = path_from_bytes(&r.root);
            if !online && r.status == SourceStatus::Online {
                self.catalog.writer().submit(Command::SetSourceStatus {
                    source: r.id,
                    status: SourceStatus::Offline,
                })?;
            } else if online && r.status == SourceStatus::Offline {
                self.catalog.writer().submit(Command::SetSourceStatus {
                    source: r.id,
                    status: SourceStatus::Online,
                })?;
            }
            // An offline root is not asked again: the bounded check just gave up on it (ADR-0136).
            let volume = if online {
                source::volume_info(&root)
            } else {
                VolumeInfo::default()
            };
            let device = match &opts.device_class {
                Some(f) => f(&root),
                None => volume.class,
            };
            // Whether the filesystem keeps file ids (ADR-0112), recorded when it differs from the stored hint.
            let ids = online.then(|| opts.fs.probe_ids(&root).ids);
            // A source recorded without a volume identity (added on btrfs before 0.5.1) gains it now; a recorded
            // UUID is never replaced.
            let unidentified = r
                .device_hint
                .as_deref()
                .is_none_or(|h| h.contains(";fs=?;"));
            let new_uuid = volume.uuid.clone().filter(|_| r.volume_uuid.is_none());
            let new_hint = (unidentified && volume.fs_type.is_some()).then(|| {
                VolumeInfo {
                    ids,
                    ..volume.clone()
                }
                .hint()
            });
            if online && (new_uuid.is_some() || new_hint.is_some()) {
                self.catalog.writer().submit(Command::SetVolumeIdentity {
                    source: r.id,
                    volume_uuid: new_uuid,
                    device_hint: new_hint.clone(),
                })?;
            }
            if let (Some(ids), Some(hint), None) = (ids, r.device_hint.as_deref(), &new_hint)
                && VolumeInfo::ids_from_hint(hint) != Some(ids)
                && let Some(device_hint) = VolumeInfo::hint_with_ids(hint, ids)
            {
                self.catalog.writer().submit(Command::SetDeviceHint {
                    source: r.id,
                    device_hint,
                })?;
            }
            if online {
                self.catalog.writer().submit(Command::SetSourceSeen {
                    source: r.id,
                    at_ms: crate::pipeline::now_ms(),
                })?;
            }
            // The volume the source's files are read from (ADR-0147): sources of one volume share an I/O lane.
            let lane_volume = match &opts.lane_volume {
                Some(f) => f(&root),
                None => volume.uuid.clone().or_else(|| r.volume_uuid.clone()),
            };
            sources.push(RunSource {
                id: r.id,
                root,
                device,
                volume: lane_volume,
                offline: !online,
                measure: source::measure_pending(r.fingerprint.as_deref()),
                lost: AtomicBool::new(false),
                symlinks_skipped: AtomicU64::new(0),
                walk_errors: AtomicU64::new(0),
                unread: Mutex::new(Vec::new()),
                hidden_dirs_skipped: AtomicU64::new(0),
            });
        }
        let ids: Vec<SourceId> = sources.iter().map(|s| s.id).collect();
        let posters = crate::poster::PosterSlots::new(sources.iter().map(|s| s.device));
        let ctx = Arc::new(RunCtx {
            run,
            catalog: self.catalog.clone(),
            thumbs: self.thumbs.clone(),
            opts: opts.clone(),
            ctl: Arc::new(Control::new()),
            progress: Arc::new(Progress::new(run, &ids)),
            budget: ByteBudget::new(opts.memory_cap),
            decode_budget: {
                // Shared by every run (ADR-0100); a changed cap applies from this run on.
                self.decode_budget.set_cap(opts.decode_memory_cap);
                self.decode_budget.clone()
            },
            sources,
            changed_during_scan: AtomicU64::new(0),
            reused: AtomicU64::new(0),
            retries_exhausted: AtomicU64::new(0),
            groups: self.groups.clone(),
            classifier_hash: opts.classifier.stable_hash(),
            zone: zone_of(&opts),
            refresh_analysis: (opts.refresh_analysis || refresh) && fill.is_none(),
            fill,
            filled: AtomicU64::new(0),
            fill_failed: AtomicU64::new(0),
            skipped_offline: AtomicU64::new(0),
            posters,
            problems: Mutex::new(Vec::new()),
        });
        // A reader waiting for a buffer slot reaches its checkpoint the moment the run is paused or cancelled.
        ctx.ctl.on_interrupt({
            let budget = ctx.budget.clone();
            move || budget.wake()
        });
        let thread = std::thread::Builder::new()
            .name(format!("ps-scan-run-{run}"))
            .spawn({
                let ctx = ctx.clone();
                move || execute(ctx)
            })
            .map_err(|e| ScanError::Thread(e.to_string()))?;
        Ok(Arc::new(ActiveRun {
            run,
            ctx,
            thread: Mutex::new(Some(thread)),
            summary: Mutex::new(None),
        }))
    }

    fn current(&self) -> Result<Arc<ActiveRun>> {
        self.active_unfinished().ok_or(ScanError::NoActiveRun)
    }

    /// Pause the active run: no new file starts after at most 250 ms; in-flight results are flushed.
    pub fn pause(&self) -> Result<ScanRunId> {
        let a = self.current()?;
        if a.ctx.ctl.state() == ControlState::Running {
            a.ctx.ctl.pause();
            a.ctx.progress.set_status(RunStatus::Paused);
            self.catalog.writer().submit(Command::SetRunStatus {
                run: a.run,
                status: RunStatus::Paused,
                stats: None,
            })?;
            self.catalog.writer().flush()?;
        }
        Ok(a.run)
    }

    /// Continue a paused run.
    pub fn resume(&self) -> Result<ScanRunId> {
        let a = self.current()?;
        if a.ctx.ctl.state() == ControlState::Paused {
            self.catalog.writer().submit(Command::SetRunStatus {
                run: a.run,
                status: RunStatus::Running,
                stats: None,
            })?;
            a.ctx.progress.set_status(RunStatus::Running);
            a.ctx.ctl.resume();
        }
        Ok(a.run)
    }

    /// Cancel the active run (returns at once; [`Scanner::wait`] returns once every thread stopped and the
    /// run is recorded `cancelled`).
    pub fn cancel(&self) -> Result<ScanRunId> {
        let a = self.current()?;
        a.ctx.ctl.cancel();
        Ok(a.run)
    }

    /// Wait at most `limit` for the current (or last) run to stop, without taking its summary: after
    /// [`Scanner::cancel`], so the run reads `cancelled` in the next snapshot. Whether it has stopped (`true` when
    /// there is no run).
    pub fn wait_stopped(&self, limit: Duration) -> bool {
        let Some(a) = self.active.lock().clone() else {
            return true;
        };
        let start = Instant::now();
        loop {
            if a.finished() {
                return true;
            }
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Block until the current (or last) run ends; its summary.
    pub fn wait(&self) -> Option<RunSummary> {
        let a = self.active.lock().clone()?;
        a.join()
    }

    /// The progress snapshot of the active (or last) run (ADR-0019).
    pub fn snapshot(&self) -> Option<ProgressSnapshot> {
        let a = self.active.lock().clone()?;
        Some(
            a.ctx
                .progress
                .snapshot(a.ctx.ctl.busy_count(), a.ctx.budget.in_flight()),
        )
    }

    /// Peak buffered bytes and peak buffers per reader of the active (or last) run (memory instrumentation).
    pub fn buffer_peaks(&self) -> Option<(u64, u64)> {
        let a = self.active.lock().clone()?;
        Some((a.ctx.budget.peak_bytes(), a.ctx.budget.peak_per_reader()))
    }

    /// All runs, oldest first.
    pub fn runs(&self) -> Result<Vec<RunRecord>> {
        Ok(self.catalog.read().runs()?)
    }

    /// The stored summary of a run.
    pub fn summary(&self, run: ScanRunId) -> Result<Option<RunSummary>> {
        let rec = self
            .catalog
            .read()
            .run(run)?
            .ok_or(ScanError::NoSuchRun(run))?;
        Ok(RunSummary::from_json(&rec.stats))
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        self.shot_fill_stop
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.shot_fill.get_mut().take() {
            let _ = t.join();
        }
        if let Some(a) = self.active.get_mut().take() {
            a.ctx.ctl.cancel();
            a.join();
        }
    }
}

fn walk_err(root: &Path, e: WalkError) -> ScanError {
    match e {
        WalkError::Cancelled => ScanError::Thread("cancelled".into()),
        WalkError::RootUnavailable(source) if source.kind() == std::io::ErrorKind::NotFound => {
            ScanError::SourceMissing(root.to_path_buf())
        }
        WalkError::RootUnavailable(source) => ScanError::Io {
            path: root.to_path_buf(),
            source,
        },
    }
}

/// The configured zone, else the machine's (read through the OS once per call).
fn zone_of(opts: &ScanOptions) -> Arc<dyn ps_media::LocalZone> {
    opts.zone
        .clone()
        .unwrap_or_else(|| Arc::new(ps_media::date::os::OsZone))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finished check leaves the table before anyone can read its answer: while the table is held, the answer
    /// is not there yet, and once it is, the table no longer has the check (so the next refresh starts a new one).
    #[test]
    fn a_check_answer_is_published_after_the_check_left_the_table() {
        let map: Arc<Mutex<HashMap<CheckKey, Arc<CheckSlot>>>> = Arc::default();
        let key: CheckKey = (PathBuf::from("/drive"), None);
        let slot = Arc::new(CheckSlot::default());
        map.lock().insert(key.clone(), slot.clone());
        let guard = CheckGuard {
            map: map.clone(),
            key: key.clone(),
            slot: slot.clone(),
            answer: None,
        };
        let table = map.lock();
        let check = std::thread::spawn(move || guard.finish(RootState::Online));
        {
            let mut up = slot.up.lock();
            let waited = slot
                .done
                .wait_for(&mut up, Duration::from_millis(100))
                .timed_out();
            assert!(waited && up.is_none(), "published while in the table");
        }
        drop(table);
        check.join().expect("check");
        assert_eq!(*slot.up.lock(), Some(RootState::Online));
        assert!(!map.lock().contains_key(&key));
    }
}

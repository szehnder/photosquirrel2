//! Engine options.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ps_media::LocalZone;
use ps_model::{ClassifierSettings, DeviceClass};

use crate::fs::SourceFs;
use crate::lane::{MAX_READERS, WINDOW};
use crate::memory::{DEFAULT_DECODE_MEMORY_CAP, DEFAULT_MEMORY_CAP};

/// Decides a source root's device class (default: [`crate::source::volume_info`]).
pub type DeviceClassFn = Arc<dyn Fn(&Path) -> DeviceClass + Send + Sync>;

/// The volume UUID of a folder (tests inject a drive swap).
pub type VolumeUuidFn = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

/// How long a source's root check waits for an answer by default (ADR-0136).
pub const ONLINE_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// The longer wait when starting a scan (off the UI thread): a sleeping HDD or a slow NAS gets time to answer.
pub const SCAN_START_CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// Resolves the poster-frame tool available now (ADR-0114: the configured one when it is a file, else `ffmpeg` on
/// `PATH`).
pub type PosterToolFn = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// Test hook: failures a run cannot be made to have otherwise. Shared by every clone of the options.
#[derive(Clone, Debug, Default)]
pub struct Faults(Arc<parking_lot::Mutex<FaultState>>);

#[derive(Debug, Default)]
struct FaultState {
    diffs: u32,
    flushes_skipped: u32,
    flushes: u32,
}

impl Faults {
    /// The next `n` comparisons of a source with the catalog fail.
    pub fn fail_diffs(&self, n: u32) {
        self.0.lock().diffs = n;
    }

    /// After `skip` flushes of a run's results, the next `n` are reported as failed (a run flushes twice at its
    /// end: before and after it stores its summary).
    pub fn fail_flushes(&self, skip: u32, n: u32) {
        let mut s = self.0.lock();
        s.flushes_skipped = skip;
        s.flushes = n;
    }

    pub(crate) fn diff_fails(&self) -> bool {
        let mut s = self.0.lock();
        let fails = s.diffs > 0;
        s.diffs = s.diffs.saturating_sub(1);
        fails
    }

    pub(crate) fn flush_fails(&self) -> bool {
        let mut s = self.0.lock();
        if s.flushes == 0 {
            return false;
        }
        if s.flushes_skipped > 0 {
            s.flushes_skipped -= 1;
            return false;
        }
        s.flushes -= 1;
        true
    }
}

/// How the engine scans.
#[derive(Clone)]
pub struct ScanOptions {
    /// Classifier thresholds (ADR-0015, from settings).
    pub classifier: ClassifierSettings,
    /// Video poster-frame tool (ffmpeg). `None`: videos get placeholders. The tool opens source files itself
    /// (read-only) and is outside the instrumented file layer.
    pub poster_tool: Option<PathBuf>,
    /// Resolves `poster_tool` again when each run starts and when the waiting counts are read (ADR-0114), so a tool
    /// installed after the app started counts without a restart. `None`: `poster_tool` is used as it is (tests).
    pub poster_tool_resolver: Option<PosterToolFn>,
    /// Test hook: finds the default poster-frame tool (where none is configured) instead of `ffmpeg` on `PATH`
    /// (`ps_service::settings::apply_scan_settings` keeps it), so tests do not depend on the machine's `PATH`.
    pub poster_tool_default: Option<PosterToolFn>,
    /// The bound of each poster-frame tool call ([`ps_media::poster::DEFAULT_TIMEOUT`], 10 s; tests shorten it).
    pub poster_timeout: Duration,
    /// Walk hidden folders (names starting with `.`) too (ADR-0052: on by default, so nothing a source holds is
    /// missed; `scanning.include_hidden` in settings).
    pub include_hidden: bool,
    /// CPU workers: by default the cores minus one, leaving one for the UI (ADR-0009).
    pub cpu_threads: usize,
    /// Global cap on file buffers in flight (512 MB).
    pub memory_cap: u64,
    /// Cap on the working memory of HEIC and AVIF decodes in flight (1 GiB; ADR-0095): estimated from each
    /// file's declared size, so parallel decodes of huge images wait for each other. A single decode larger
    /// than the cap runs alone.
    pub decode_memory_cap: u64,
    /// Upper bound of a lane's readers (16).
    pub max_readers: usize,
    /// Lane controller measurement window (2 s).
    pub lane_window: Duration,
    /// Override device-class detection (tests, or a user's per-source choice).
    pub device_class: Option<DeviceClassFn>,
    /// Test and benchmark hook: every reader sleeps this long before each file, simulating a slow device.
    pub read_delay: Option<Duration>,
    /// Test hook: make a comparison or a flush of the run fail.
    pub faults: Faults,
    /// Test and benchmark hook: every read chunk (at most 1 MB) takes at least this long (slow device).
    pub chunk_delay: Option<Duration>,
    /// The read-only file layer (instrumented in tests).
    pub fs: SourceFs,
    /// At open, mark runs left `running` as `interrupted` (crash recovery, ADR-0008). Only the catalog's owner
    /// (the process holding its exclusive lock) ever does; an observer never does, whatever this says.
    pub recover_interrupted: bool,
    /// The zone that makes file times and UTC container dates local (ADR-0070). `None`: the machine's zone
    /// ([`ps_media::date::os::OsZone`]), read once per run. Tests inject fixed or daylight-saving rules.
    pub zone: Option<Arc<dyn LocalZone>>,
    /// Re-read, read-only, the probe data (at most [`ps_media::PROBE_LIMIT`] bytes) of unchanged files analysed
    /// before classification facts were stored, and re-classify them (ADR-0071). Off by default: it reads up to
    /// 256 KB per such file.
    pub refresh_analysis: bool,
    /// The decoders of this machine (ADR-0089): HEIC through the operating system's decoder when detection
    /// found one. Default: none (core tests; `ps-service` passes the detected registry).
    pub decoders: Arc<ps_media::Decoders>,
    /// The decoder generations placeholders are stamped with and compared against (ADR-0109): the build's
    /// [`ps_media::decoders::GENERATIONS`]; tests simulate an update by raising one.
    pub generations: ps_model::Generations,
    /// How long after the catalog opens the background shot-quality fill starts (ADR-0135); `None` never starts
    /// it (the end of every scan still scores what it thumbed).
    pub shot_quality_delay: Option<std::time::Duration>,
    /// How long checking whether a source's root is reachable waits before counting it offline (ADR-0136).
    pub online_check_timeout: Duration,
    /// The same wait when a scan starts (ADR-0136); longer, because the start is off the UI thread.
    pub scan_start_check_timeout: Duration,
    /// Overrides the volume UUID the online check compares with the recorded one (tests).
    pub volume_uuid: Option<VolumeUuidFn>,
    /// Overrides the volume identity that groups a run's sources into I/O lanes (ADR-0147; tests): sources given
    /// the same identity share a lane, a source given `None` has a lane of its own. Without the override it is
    /// the volume UUID found when the scan starts, else the recorded one.
    pub lane_volume: Option<VolumeUuidFn>,
    /// A file whose bytes are already catalogued takes that row's perceptual hashes and stored preview instead of
    /// being decoded again (ADR-0144). On by default; benchmarks that measure the decode turn it off.
    pub reuse_identical: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            classifier: ClassifierSettings::default(),
            poster_tool: None,
            poster_tool_resolver: None,
            poster_tool_default: None,
            poster_timeout: ps_media::poster::DEFAULT_TIMEOUT,
            include_hidden: true,
            cpu_threads: default_cpu_threads(),
            memory_cap: DEFAULT_MEMORY_CAP,
            decode_memory_cap: DEFAULT_DECODE_MEMORY_CAP,
            max_readers: MAX_READERS,
            lane_window: WINDOW,
            device_class: None,
            read_delay: None,
            faults: Faults::default(),
            chunk_delay: None,
            fs: SourceFs::new(),
            recover_interrupted: true,
            zone: None,
            refresh_analysis: false,
            decoders: Arc::new(ps_media::Decoders::none()),
            generations: ps_media::decoders::GENERATIONS,
            shot_quality_delay: Some(std::time::Duration::from_secs(10)),
            online_check_timeout: ONLINE_CHECK_TIMEOUT,
            scan_start_check_timeout: SCAN_START_CHECK_TIMEOUT,
            volume_uuid: None,
            lane_volume: None,
            reuse_identical: true,
        }
    }
}

impl std::fmt::Debug for ScanOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanOptions")
            .field("classifier", &self.classifier)
            .field("poster_tool", &self.poster_tool)
            .field("poster_tool_resolver", &self.poster_tool_resolver.is_some())
            .field("poster_tool_default", &self.poster_tool_default.is_some())
            .field("poster_timeout", &self.poster_timeout)
            .field("include_hidden", &self.include_hidden)
            .field("cpu_threads", &self.cpu_threads)
            .field("memory_cap", &self.memory_cap)
            .field("decode_memory_cap", &self.decode_memory_cap)
            .field("max_readers", &self.max_readers)
            .field("lane_window", &self.lane_window)
            .field("read_delay", &self.read_delay)
            .field("chunk_delay", &self.chunk_delay)
            .field("fs", &self.fs)
            .field("zone", &self.zone.is_some())
            .field("refresh_analysis", &self.refresh_analysis)
            .field("decoders", &self.decoders)
            .field("generations", &self.generations)
            .finish_non_exhaustive()
    }
}

/// Cores minus one (at least one).
pub fn default_cpu_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1))
        .unwrap_or(1)
        .max(1)
}

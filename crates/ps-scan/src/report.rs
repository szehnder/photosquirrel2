//! The run summary stored as the run's `stats` JSON (per-stage totals, diff, incomplete sources).

use serde::{Deserialize, Serialize};

use ps_model::{DeviceClass, DiffCounts, RunStatus, ScanRunId, SourceId, StageCounts};

/// Per-source part of a [`RunSummary`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceSummary {
    pub source: SourceId,
    pub device: DeviceClass,
    pub files: u64,
    pub to_process: u64,
    pub processed: u64,
    pub bytes_read: u64,
    pub stages: StageCounts,
    pub diff: DiffCounts,
    /// The source was offline or went offline: its unfinished files keep their last stage.
    pub incomplete: bool,
    pub symlinks_skipped: u64,
    pub walk_errors: u64,
    /// Hidden folders not walked because `scanning.include_hidden` is off (ADR-0052).
    #[serde(default)]
    pub hidden_dirs_skipped: u64,
    /// The folders the walk could not list and the entries it could not stat (relative paths, the first
    /// [`SourceSummary::UNREAD_NAMED`]; `walk_errors` is their total). The catalogued files at or under them were
    /// left as they are (`diff.unread`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
}

impl SourceSummary {
    /// How many unread paths a summary names.
    pub const UNREAD_NAMED: usize = 50;
}

/// What a run did. Stored in `scan_run.stats`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunSummary {
    pub run: ScanRunId,
    pub status: RunStatus,
    pub elapsed_ms: u64,
    /// Stage of every present file of the run's sources at the end.
    pub stages: StageCounts,
    pub diff: DiffCounts,
    pub sources: Vec<SourceSummary>,
    /// Sources that were or went offline during the run (ADR-0008: a field, not a run status).
    pub incomplete_sources: Vec<SourceId>,
    pub processed: u64,
    pub bytes_read: u64,
    pub errors: u64,
    /// Files whose fingerprint changed between the walk and the read; the next rescan picks them up.
    pub changed_during_scan: u64,
    /// Files that took the perceptual hashes and the stored preview of a byte-identical file already catalogued,
    /// instead of being decoded (ADR-0144). 0 in `stats` stored before it existed.
    #[serde(default)]
    pub reused: u64,
    /// Failed files not attempted any more (ADR-0008: at most two retries).
    pub retries_exhausted: u64,
    /// The post-scan regroup (absent for cancelled runs and runs stored before it existed).
    #[serde(default)]
    pub grouping: Option<crate::post::RegroupReport>,
    /// Files of the run's sources still waiting for a decoder at the end, per format, with whether the
    /// decoder is available now and, when it is not, the reason and the fix (ADR-0091). From one aggregate
    /// query, never per-file events (ADR-0019).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undecoded: Vec<ps_model::Undecoded>,
    /// Present files of the run's sources catalogued as could not be read (damaged, ADR-0115) at the end of the
    /// run, whatever the format: from one aggregate over the catalog, so an unchanged rescan still counts them
    /// (`errors` counts this run's errors only). 0 in `stats` stored before it existed.
    #[serde(default)]
    pub damaged: u64,
    /// A Fill in previews job's outcome (ADR-0109); absent for scans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<ps_model::FillSummary>,
    /// Failures that left sources incomplete without their being offline: a comparison with the catalog that
    /// failed, a catalog write that was refused, a flush that failed. One line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

impl RunSummary {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    pub fn from_json(v: &serde_json::Value) -> Option<RunSummary> {
        serde_json::from_value(v.clone()).ok()
    }
}

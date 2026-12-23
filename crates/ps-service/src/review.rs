//! Duplicate review (change `duplicate-review`): the group list with sorts, filters and review progress, rich
//! member cards for side-by-side comparison, review state and similar-shot suggestion dismissal.
//!
//! Corrections (keeper override, separation, merge) go through [`crate::groups`]; this module adds what the
//! review UI needs on top:
//!
//! - **Review state keyed by membership.** A group is reviewed when the multiset of its members' content
//!   identities was reviewed. It survives restarts and regrouping while the group is unchanged; a group that
//!   gains or loses a member becomes unreviewed again (design "Persistence"). The catalog's
//!   `dup_group.reviewed_at` is kept in step for the CLI.
//! - **Dismissed suggestions** are keyed by the pair's content identities, so they stay dismissed after a
//!   rescan. Dismissing never changes a file or a group (ADR-0013: suggestions are never merged).
//!
//! Both live in `review-state.json` next to the catalog (ADR-0042) until a catalog migration grows
//! `suggestion.dismissed_at` and membership-keyed review columns (the catalog is owned by the engine; this
//! file is the interim store and is read once, written atomically on each change).
//!
//! Every call reads the catalog: call from a background thread, never the UI thread.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use ps_catalog::groups::reason_texts;
use ps_catalog::{DecisionWrite, FileRecord, Readers, UserDecision};
use ps_model::library::InsightCriteria;
use ps_model::{FileId, SourceId, path_from_bytes};

use crate::groups::{GroupDetail, GroupError, GroupMember, MemberEdge, SuggestionInfo};
use crate::json_store::JsonFile;
use crate::scan::ScanService;

/// The review store's file in the data directory.
pub const REVIEW_FILE: &str = "review-state.json";

/// A derivative edge this close to the ADR-0013 thresholds needs a human look.
pub const CLOSE_PHASH: u8 = (ps_dedup::edges::MAX_PHASH_DISTANCE as u8).saturating_sub(1);
pub const CLOSE_DHASH: u8 = (ps_dedup::edges::MAX_DHASH_DISTANCE as u8).saturating_sub(1);

pub type Result<T, E = GroupError> = std::result::Result<T, E>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ReviewState {
    #[serde(default)]
    version: u32,
    /// Membership key -> reviewed at (ms).
    #[serde(default)]
    reviewed: BTreeMap<String, i64>,
    /// `contentA:contentB` (smaller first) -> dismissed at (ms).
    #[serde(default)]
    dismissed: BTreeMap<String, i64>,
}

/// Review state and dismissed suggestions, persisted in [`REVIEW_FILE`].
#[derive(Debug)]
pub struct ReviewStore {
    file: JsonFile<ReviewState>,
    /// Bumped by every saved change (this process only): part of [`ProgressKey`].
    revision: std::sync::atomic::AtomicU64,
}

impl ReviewStore {
    /// The store in `data_dir` (empty when there is none yet; a damaged or unreadable file is moved aside and
    /// logged, and one that cannot be moved aside is never saved over).
    pub fn open(data_dir: &Path) -> ReviewStore {
        ReviewStore {
            file: JsonFile::open(data_dir.join(REVIEW_FILE)),
            revision: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// The store next to `svc`'s catalog.
    pub fn for_service(svc: &ScanService) -> ReviewStore {
        let dir = svc
            .engine()
            .catalog()
            .path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        ReviewStore::open(&dir)
    }

    /// Nothing persisted (tests).
    pub fn in_memory() -> ReviewStore {
        ReviewStore {
            file: JsonFile::in_memory(),
            revision: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn read<T>(&self, f: impl FnOnce(&ReviewState) -> T) -> T {
        self.file.read(f)
    }

    /// Change and save; a change that cannot be saved is not kept and is an error.
    fn update<T>(&self, f: impl FnOnce(&mut ReviewState) -> T) -> Result<T> {
        let out = self.file.update(|st| {
            st.version = 1;
            f(st)
        })?;
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(out)
    }

    /// Changes whenever this store saves a change.
    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn is_reviewed(&self, key: &str) -> bool {
        self.read(|s| s.reviewed.contains_key(key))
    }

    fn is_dismissed(&self, key: &str) -> bool {
        self.read(|s| s.dismissed.contains_key(key))
    }
}

fn now_ms() -> i64 {
    ps_export::now_ms()
}

/// FNV-1a over the sorted member digests (duplicates kept: an extra exact copy changes the key).
fn membership_key(mut digests: Vec<[u8; 32]>) -> String {
    digests.sort_unstable();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for d in &digests {
        for b in d {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}-{}", digests.len())
}

fn pair_key(a: [u8; 32], b: [u8; 32]) -> String {
    let hex = |d: &[u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    format!("{}:{}", hex(&a), hex(&b))
}

fn file_name(bytes: &[u8]) -> String {
    let name = bytes.rsplit(|b| *b == b'/').next().unwrap_or(bytes);
    String::from_utf8_lossy(name).into_owned()
}

// ---- the group list ---------------------------------------------------------------------------------------

/// Sort order of the review list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSort {
    /// Most reclaimable bytes first (default).
    #[default]
    Reclaimable,
    /// Most copies first.
    MemberCount,
    /// Newest capture first (undated last).
    CaptureDate,
    /// Groups that most need a human look first (close matches, suggestions nearby), then reclaimable.
    NeedsAttention,
}

impl ReviewSort {
    pub const ALL: [ReviewSort; 4] = [
        ReviewSort::Reclaimable,
        ReviewSort::MemberCount,
        ReviewSort::CaptureDate,
        ReviewSort::NeedsAttention,
    ];
}

/// Filters of the review list (all must hold).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewFilter {
    /// Only groups of byte-identical copies.
    pub exact_only: bool,
    /// Only groups with at least one resized/recompressed member.
    pub has_derivatives: bool,
    pub unreviewed: bool,
    /// Only groups whose keeper you chose.
    pub overridden: bool,
    /// Only groups with similar-shot suggestions.
    pub has_suggestions: bool,
    /// Only groups having a file whose effective AI insight meets these criteria (ai-filtered-duplicates).
    #[serde(default)]
    pub insight: Option<InsightCriteria>,
    /// Only groups in which no file has an AI insight yet.
    #[serde(default)]
    pub undescribed: bool,
}

impl ReviewFilter {
    /// The AI part (insight criteria or "not described yet") is set.
    pub fn has_ai(&self) -> bool {
        self.insight.is_some() || self.undescribed
    }

    /// The same filter without its AI part.
    pub fn without_ai(self) -> ReviewFilter {
        ReviewFilter {
            insight: None,
            undescribed: false,
            ..self
        }
    }

    fn keeps(&self, r: &ReviewRow) -> bool {
        (!self.exact_only || r.exact_only)
            && (!self.has_derivatives || r.has_derivatives)
            && (!self.unreviewed || !r.reviewed)
            && (!self.overridden || r.overridden)
            && (!self.has_suggestions || r.suggestions > 0)
    }

    pub fn is_empty(&self) -> bool {
        *self == ReviewFilter::default()
    }
}

/// One group in the review list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewRow {
    pub id: FileId,
    pub keeper: FileId,
    pub keeper_name: String,
    /// The keeper's content digest (its thumbnail key, ADR-0016).
    pub thumb: Option<[u8; 32]>,
    pub member_count: u32,
    pub reclaimable_bytes: u64,
    /// The keeper's capture time (ms, wall clock).
    pub capture_ms: Option<i64>,
    pub reviewed: bool,
    /// The keeper is "chosen by you".
    pub overridden: bool,
    pub exact_only: bool,
    pub has_derivatives: bool,
    /// A member joined because you merged groups.
    pub merged: bool,
    /// Undismissed similar-shot suggestions involving members.
    pub suggestions: u32,
    /// Why the group needs a look ("close match: pHash 5, dHash 7"); `None` when nothing stands out.
    pub attention: Option<String>,
    pub attention_score: u32,
    /// The membership key review state is stored under.
    pub key: String,
    /// Members the user (or an accepted AI suggestion) excluded (exclude-group-in-review).
    #[serde(default)]
    pub excluded: u32,
    /// The keeper is excluded, so no copy of the group goes to the library: "Excluded, none kept".
    #[serde(default)]
    pub keeper_excluded: bool,
}

/// The review list with progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewList {
    /// Filtered and sorted.
    pub rows: Vec<ReviewRow>,
    /// Every group, regardless of the filter.
    pub groups: u64,
    pub reviewed: u64,
    pub reclaimable_bytes: u64,
    /// Undismissed suggestions.
    pub suggestions: u64,
    /// Groups the AI part of the filter keeps, whatever the other chips (every group without one).
    #[serde(default)]
    pub matching: u64,
    /// Of those, the reviewed ones.
    #[serde(default)]
    pub matching_reviewed: u64,
}

/// One member of a group as a [`GroupMatcher`] sees it: the file and its content digest.
pub type GroupFile = (FileId, Option<[u8; 32]>);

/// Decides the AI part of a [`ReviewFilter`] for a group, from its member files. A group matches when *any*
/// member's effective insight meets the criteria (usually the keeper's: the AI queue describes keepers first).
pub trait GroupMatcher {
    /// Some member's effective insight meets the filter's criteria.
    fn matches(&self, members: &[GroupFile]) -> bool;
    /// Some member has an insight.
    fn described(&self, members: &[GroupFile]) -> bool;
}

/// The app's matcher: the files the gallery's insight index says meet the criteria, and the files with any
/// insight (both from `Library::insight_matches`, so the Duplicates list and the gallery agree).
pub struct IndexMatcher {
    pub matching: std::sync::Arc<ps_model::ItemSet>,
    pub described: std::sync::Arc<ps_model::ItemSet>,
}

fn in_set(set: &ps_model::ItemSet, members: &[GroupFile]) -> bool {
    members
        .iter()
        .any(|(f, _)| ps_model::ItemId::try_from(*f).is_ok_and(|id| set.contains(id)))
}

impl GroupMatcher for IndexMatcher {
    fn matches(&self, members: &[GroupFile]) -> bool {
        in_set(&self.matching, members)
    }
    fn described(&self, members: &[GroupFile]) -> bool {
        in_set(&self.described, members)
    }
}

/// Extra criteria only the CLI offers (`--pet-kind`, `--people-min`, `--people-max`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InsightExtra {
    pub pet_kind: Option<String>,
    pub people_min: Option<u32>,
    pub people_max: Option<u32>,
}

impl InsightExtra {
    pub fn is_empty(&self) -> bool {
        *self == InsightExtra::default()
    }

    fn keeps(&self, i: &ps_model::ImageInsight) -> bool {
        self.pet_kind
            .as_ref()
            .is_none_or(|k| i.pets.iter().any(|p| p.eq_ignore_ascii_case(k)))
            && self.people_min.is_none_or(|m| i.people.total >= m)
            && self.people_max.is_none_or(|m| i.people.total <= m)
    }
}

/// The matcher without an index (the CLI): the effective insight of each member content, read once per call
/// for the groups' contents only, with the same rule as the gallery's index (a file's own content; the user's
/// corrections win).
pub struct LookupMatcher {
    criteria: InsightCriteria,
    extra: InsightExtra,
    effective: HashMap<[u8; 32], ps_model::ImageInsight>,
}

impl LookupMatcher {
    /// Effective insights for every grouped content.
    pub fn new(
        svc: &ScanService,
        store: &crate::insights::InsightStore,
        criteria: InsightCriteria,
        extra: InsightExtra,
    ) -> Result<LookupMatcher> {
        let r = svc.engine().catalog().read();
        let (_, digest_of) = load_groups(r)?;
        let mut digests: Vec<[u8; 32]> = digest_of.into_values().collect();
        digests.sort_unstable();
        digests.dedup();
        let corrections = store.corrections();
        let mut effective = HashMap::new();
        let mut seen = std::collections::HashSet::new();
        r.ai_latest_insights_of(&digests, |digest, json| {
            // Newest first per content: keep the first.
            if !seen.insert(digest) {
                return;
            }
            let Ok(ai) = serde_json::from_str::<ps_model::ImageInsight>(json) else {
                return;
            };
            let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            let e = match corrections.get(&hex) {
                Some(c) => c.apply(&ai),
                None => ai,
            };
            effective.insert(digest, e);
        })?;
        Ok(LookupMatcher {
            criteria,
            extra,
            effective,
        })
    }

    fn insights<'a>(
        &'a self,
        members: &'a [GroupFile],
    ) -> impl Iterator<Item = &'a ps_model::ImageInsight> + 'a {
        members
            .iter()
            .filter_map(|(_, d)| d.as_ref().and_then(|d| self.effective.get(d)))
    }
}

impl GroupMatcher for LookupMatcher {
    fn matches(&self, members: &[GroupFile]) -> bool {
        self.insights(members)
            .any(|i| self.criteria.keeps(i) && self.extra.keeps(i))
    }
    fn described(&self, members: &[GroupFile]) -> bool {
        self.insights(members).next().is_some()
    }
}

struct Acc {
    keeper: FileId,
    member_count: u32,
    reclaimable: u64,
    reasons: String,
    digests: Vec<[u8; 32]>,
    keeper_name: String,
    keeper_thumb: Option<[u8; 32]>,
    keeper_capture: Option<i64>,
    exact: u32,
    derivative: u32,
    merged: bool,
    closest: Option<(u8, u8)>,
    files: Vec<FileId>,
}

type DigestOf = HashMap<FileId, [u8; 32]>;

/// Read every group with its members' digests in one pass (index scan over `dup_member`).
fn load_groups(r: &Readers) -> Result<(Vec<(FileId, Acc)>, DigestOf)> {
    Ok(r.with(|c| {
        let mut stmt = c.prepare_cached(
            "SELECT g.id, g.keeper_file_id, g.member_count, g.reclaimable_bytes, g.reasons,
                    m.file_id, m.edge_kind, m.phash_d, m.dhash_d, f.content_id, f.capture_ts, f.rel_path
             FROM dup_group g
             JOIN dup_member m ON m.group_id = g.id
             JOIN file f ON f.id = m.file_id
             ORDER BY g.id, m.rank",
        )?;
        let mut rows = stmt.query([])?;
        let mut out: Vec<(FileId, Acc)> = Vec::new();
        let mut digest_of = HashMap::new();
        while let Some(row) = rows.next()? {
            let gid = FileId(row.get(0)?);
            if out.last().is_none_or(|(g, _)| *g != gid) {
                out.push((
                    gid,
                    Acc {
                        keeper: FileId(row.get(1)?),
                        member_count: row.get::<_, i64>(2)? as u32,
                        reclaimable: row.get::<_, i64>(3)? as u64,
                        reasons: row.get(4)?,
                        digests: Vec::new(),
                        keeper_name: String::new(),
                        keeper_thumb: None,
                        keeper_capture: None,
                        exact: 0,
                        derivative: 0,
                        merged: false,
                        closest: None,
                        files: Vec::new(),
                    },
                ));
            }
            let Some((_, acc)) = out.last_mut() else {
                continue;
            };
            let file = FileId(row.get(5)?);
            let edge: i64 = row.get(6)?;
            let p: Option<u8> = row.get(7)?;
            let d: Option<u8> = row.get(8)?;
            let digest: Option<Vec<u8>> = row.get(9)?;
            let digest: Option<[u8; 32]> = digest.and_then(|v| v.try_into().ok());
            acc.files.push(file);
            if let Some(dg) = digest {
                acc.digests.push(dg);
                digest_of.insert(file, dg);
            }
            match edge {
                1 => acc.exact += 1,
                2 => {
                    acc.derivative += 1;
                    if let (Some(p), Some(d)) = (p, d) {
                        let worst = acc.closest.map_or((p, d), |(a, b)| (a.max(p), b.max(d)));
                        acc.closest = Some(worst);
                    }
                }
                3 => acc.merged = true,
                _ => {}
            }
            if file == acc.keeper {
                acc.keeper_thumb = digest;
                acc.keeper_capture = row.get(10)?;
                let path: Vec<u8> = row.get(11)?;
                acc.keeper_name = file_name(&path);
            }
        }
        Ok((out, digest_of))
    })?)
}

fn attention(acc: &Acc, suggestions: u32) -> (Option<String>, u32) {
    let mut score = 0;
    let mut why = Vec::new();
    if let Some((p, d)) = acc.closest
        && (p >= CLOSE_PHASH || d >= CLOSE_DHASH)
    {
        score += 4;
        why.push(format!("close match: pHash {p}, dHash {d}"));
    }
    if suggestions > 0 {
        score += 2;
        why.push(format!(
            "{suggestions} similar shot{} nearby",
            if suggestions == 1 { "" } else { "s" }
        ));
    }
    if acc.merged {
        score += 1;
        why.push("merged by you".into());
    }
    ((!why.is_empty()).then(|| why.join(" · ")), score)
}

/// Review progress over every group: how many there are and how many of their current memberships are
/// reviewed. The same rule as [`list`]'s `reviewed`, without the suggestion pass, for the navigator's count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewProgress {
    pub groups: u64,
    pub reviewed: u64,
}

impl ReviewProgress {
    /// Groups not reviewed yet.
    pub fn left(&self) -> u64 {
        self.groups.saturating_sub(self.reviewed)
    }
}

impl From<&ReviewList> for ReviewProgress {
    fn from(l: &ReviewList) -> Self {
        ReviewProgress {
            groups: l.groups,
            reviewed: l.reviewed,
        }
    }
}

/// [`ReviewProgress`] for every group.
pub fn progress(svc: &ScanService, store: &ReviewStore) -> Result<ReviewProgress> {
    let r = svc.engine().catalog().read();
    let (groups, _) = load_groups(r)?;
    let reviewed = groups
        .iter()
        .filter(|(_, acc)| store.is_reviewed(&membership_key(acc.digests.clone())))
        .count() as u64;
    Ok(ReviewProgress {
        groups: groups.len() as u64,
        reviewed,
    })
}

/// The group list, filtered and sorted, with review progress. An AI part of the filter is decided with a
/// [`LookupMatcher`] (no extra criteria); the app passes the gallery's index through [`list_with`].
pub fn list(
    svc: &ScanService,
    store: &ReviewStore,
    filter: ReviewFilter,
    sort: ReviewSort,
) -> Result<ReviewList> {
    if !filter.has_ai() {
        return list_with(svc, store, filter, sort, None);
    }
    let istore = crate::insights::InsightStore::for_catalog(svc.engine().catalog());
    let m = LookupMatcher::new(
        svc,
        &istore,
        filter.insight.unwrap_or_default(),
        InsightExtra::default(),
    )?;
    list_with(svc, store, filter, sort, Some(&m))
}

/// [`list`] with the AI part of `filter` decided by `matcher` (not consulted when the filter has no AI part).
pub fn list_with(
    svc: &ScanService,
    store: &ReviewStore,
    filter: ReviewFilter,
    sort: ReviewSort,
    matcher: Option<&dyn GroupMatcher>,
) -> Result<ReviewList> {
    let loaded = LoadedGroups::load(svc, store)?;
    let excluded = Exclusions::load(svc)?;
    Ok(loaded.list_excluding(store, filter, sort, matcher, &excluded))
}

/// One group as loaded from the catalog: its row without the review state, its membership key and its members.
#[derive(Debug)]
struct LoadedGroup {
    row: ReviewRow,
    members: Vec<GroupFile>,
}

/// Every group with its open suggestions, as the catalog and the dismissed suggestions have them: everything the
/// list shows except the review state, which [`LoadedGroups::list`] adds (ADR-0133).
#[derive(Debug, Default)]
pub struct LoadedGroups {
    groups: Vec<LoadedGroup>,
    reclaimable_bytes: u64,
    open_suggestions: u64,
}

impl LoadedGroups {
    /// One pass over every group and member, and over the suggestions.
    pub fn load(svc: &ScanService, store: &ReviewStore) -> Result<LoadedGroups> {
        let r = svc.engine().catalog().read();
        let (groups, digest_of) = load_groups(r)?;
        // Undismissed suggestions per group.
        let mut group_of: HashMap<FileId, FileId> = HashMap::new();
        for (g, acc) in &groups {
            for f in &acc.files {
                group_of.insert(*f, *g);
            }
        }
        let mut per_group: HashMap<FileId, u32> = HashMap::new();
        let mut open_suggestions = 0u64;
        // One suggestion per pair of shots: copies of the same two shots on other drives are not repeated.
        let mut seen = std::collections::HashSet::new();
        for (a, b) in r.suggestion_pairs()? {
            let dismissed = match (
                digest_of_or_read(r, &digest_of, a),
                digest_of_or_read(r, &digest_of, b),
            ) {
                (Some(x), Some(y)) => {
                    let key = pair_key(x, y);
                    store.is_dismissed(&key) || !seen.insert(key)
                }
                _ => false,
            };
            if dismissed {
                continue;
            }
            open_suggestions += 1;
            let ga = group_of.get(&a).copied();
            let gb = group_of.get(&b).copied();
            if let Some(g) = ga {
                *per_group.entry(g).or_default() += 1;
            }
            if let Some(g) = gb
                && gb != ga
            {
                *per_group.entry(g).or_default() += 1;
            }
        }
        let mut out = LoadedGroups {
            groups: Vec::with_capacity(groups.len()),
            reclaimable_bytes: 0,
            open_suggestions,
        };
        for (id, acc) in groups {
            let suggestions = per_group.get(&id).copied().unwrap_or(0);
            let (why, score) = attention(&acc, suggestions);
            let key = membership_key(acc.digests.clone());
            let overridden = acc
                .reasons
                .parse::<serde_json::Value>()
                .map(|v| reason_texts(&v).iter().any(|t| t == "chosen by you"))
                .unwrap_or(false);
            out.reclaimable_bytes += acc.reclaimable;
            let members = acc
                .files
                .iter()
                .map(|f| (*f, digest_of.get(f).copied()))
                .collect();
            out.groups.push(LoadedGroup {
                row: ReviewRow {
                    id,
                    keeper: acc.keeper,
                    keeper_name: acc.keeper_name,
                    thumb: acc.keeper_thumb,
                    member_count: acc.member_count,
                    reclaimable_bytes: acc.reclaimable,
                    capture_ms: acc.keeper_capture,
                    reviewed: false,
                    overridden,
                    exact_only: acc.derivative == 0 && !acc.merged,
                    has_derivatives: acc.derivative > 0,
                    merged: acc.merged,
                    suggestions,
                    attention: why,
                    attention_score: score,
                    key,
                    excluded: 0,
                    keeper_excluded: false,
                },
                members,
            });
        }
        Ok(out)
    }

    /// Review progress: the same membership-key rule as [`Self::list`]'s `reviewed`.
    pub fn progress(&self, store: &ReviewStore) -> ReviewProgress {
        let reviewed = store.read(|st| {
            self.groups
                .iter()
                .filter(|g| st.reviewed.contains_key(&g.row.key))
                .count() as u64
        });
        ReviewProgress {
            groups: self.groups.len() as u64,
            reviewed,
        }
    }

    /// The list: review state from `store`, the AI part of `filter` from `matcher`, then the other chips and the
    /// sort. Reads nothing from the catalog.
    pub fn list(
        &self,
        store: &ReviewStore,
        filter: ReviewFilter,
        sort: ReviewSort,
        matcher: Option<&dyn GroupMatcher>,
    ) -> ReviewList {
        self.list_excluding(store, filter, sort, matcher, &Exclusions::default())
    }

    /// [`Self::list`] with each row's excluded members counted from `excluded`.
    pub fn list_excluding(
        &self,
        store: &ReviewStore,
        filter: ReviewFilter,
        sort: ReviewSort,
        matcher: Option<&dyn GroupMatcher>,
        excluded: &Exclusions,
    ) -> ReviewList {
        let mut out = ReviewList {
            groups: self.groups.len() as u64,
            suggestions: self.open_suggestions,
            reclaimable_bytes: self.reclaimable_bytes,
            ..ReviewList::default()
        };
        let ai = filter.has_ai().then_some(matcher).flatten();
        let mut rows = Vec::with_capacity(self.groups.len());
        store.read(|st| {
            for g in &self.groups {
                let reviewed = st.reviewed.contains_key(&g.row.key);
                out.reviewed += u64::from(reviewed);
                let matches = ai.is_none_or(|m| {
                    filter.insight.is_none_or(|_| m.matches(&g.members))
                        && (!filter.undescribed || !m.described(&g.members))
                });
                if !matches {
                    continue;
                }
                out.matching += 1;
                out.matching_reviewed += u64::from(reviewed);
                let row = ReviewRow {
                    reviewed,
                    excluded: g
                        .members
                        .iter()
                        .filter(|(f, _)| excluded.0.contains(f))
                        .count() as u32,
                    keeper_excluded: excluded.0.contains(&g.row.keeper),
                    ..g.row.clone()
                };
                if filter.keeps(&row) {
                    rows.push(row);
                }
            }
        });
        sort_rows(&mut rows, sort);
        out.rows = rows;
        out
    }
}

fn sort_rows(rows: &mut [ReviewRow], sort: ReviewSort) {
    match sort {
        ReviewSort::Reclaimable => rows.sort_by(|a, b| {
            b.reclaimable_bytes
                .cmp(&a.reclaimable_bytes)
                .then(a.id.cmp(&b.id))
        }),
        ReviewSort::MemberCount => rows.sort_by(|a, b| {
            b.member_count
                .cmp(&a.member_count)
                .then(b.reclaimable_bytes.cmp(&a.reclaimable_bytes))
                .then(a.id.cmp(&b.id))
        }),
        ReviewSort::CaptureDate => rows.sort_by(|a, b| match (a.capture_ms, b.capture_ms) {
            (Some(x), Some(y)) => y.cmp(&x).then(a.id.cmp(&b.id)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.id.cmp(&b.id),
        }),
        ReviewSort::NeedsAttention => rows.sort_by(|a, b| {
            b.attention_score
                .cmp(&a.attention_score)
                .then(a.reviewed.cmp(&b.reviewed))
                .then(b.reclaimable_bytes.cmp(&a.reclaimable_bytes))
                .then(a.id.cmp(&b.id))
        }),
    }
}

/// What [`LoadedGroups`] depends on, cheap to read (one query of counts and id sums, no joins): the groups,
/// their keepers and reasons, their members and edges, the suggestions, the scan runs (a rescan can change a
/// member's content, name or date) and the review store's dismissed suggestions (ADR-0133). The same key means the
/// same loaded groups.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GroupsKey {
    groups: [i64; 5],
    members: [i64; 5],
    suggestions: [i64; 2],
    runs: [i64; 2],
    dismissed: (usize, Option<i64>),
}

pub fn groups_key(svc: &ScanService, store: &ReviewStore) -> Result<GroupsKey> {
    let mut key = svc.engine().catalog().read().with(|c| {
        Ok(c.query_row(
            "SELECT
                (SELECT count(*) FROM dup_group), (SELECT coalesce(sum(id), 0) FROM dup_group),
                (SELECT coalesce(sum(keeper_file_id), 0) FROM dup_group),
                (SELECT coalesce(sum(length(reasons)), 0) FROM dup_group),
                (SELECT coalesce(sum(reclaimable_bytes), 0) FROM dup_group),
                count(*), coalesce(sum(file_id), 0), coalesce(sum(group_id), 0),
                coalesce(sum(rank * 7 + edge_kind), 0), coalesce(sum(in_keeper_set * file_id), 0),
                (SELECT count(*) FROM dup_suggestion), (SELECT coalesce(sum(file_a * 3 + file_b), 0) FROM dup_suggestion),
                (SELECT coalesce(max(id), 0) FROM scan_run),
                (SELECT count(*) FROM scan_run WHERE ended_at IS NOT NULL)
             FROM dup_member",
            [],
            |r| {
                let g = |i| r.get::<_, i64>(i);
                Ok(GroupsKey {
                    groups: [g(0)?, g(1)?, g(2)?, g(3)?, g(4)?],
                    members: [g(5)?, g(6)?, g(7)?, g(8)?, g(9)?],
                    suggestions: [g(10)?, g(11)?],
                    runs: [g(12)?, g(13)?],
                    dismissed: (0, None),
                })
            },
        )?)
    })?;
    key.dismissed = store.read(|s| (s.dismissed.len(), s.dismissed.values().copied().max()));
    Ok(key)
}

/// The last [`LoadedGroups`] and its [`GroupsKey`]: a reload after a review mark, a filter change or a new AI
/// insight re-filters the loaded groups instead of reading the catalog again (ADR-0133). The app keeps one per
/// catalog; the CLI lists once and needs none.
#[derive(Debug, Default)]
pub struct ReviewCache {
    last: std::sync::Mutex<Option<(GroupsKey, std::sync::Arc<LoadedGroups>)>>,
    /// The excluded files, read again only when the stored decisions changed.
    excluded: std::sync::Mutex<Option<(ExclusionsKey, std::sync::Arc<Exclusions>)>>,
}

impl ReviewCache {
    pub fn new() -> ReviewCache {
        ReviewCache::default()
    }

    /// The loaded groups, read again only when the key changed.
    pub fn groups(
        &self,
        svc: &ScanService,
        store: &ReviewStore,
    ) -> Result<std::sync::Arc<LoadedGroups>> {
        let key = groups_key(svc, store)?;
        if let Some((k, g)) = &*self.last.lock().unwrap_or_else(|e| e.into_inner())
            && *k == key
        {
            return Ok(g.clone());
        }
        let loaded = std::sync::Arc::new(LoadedGroups::load(svc, store)?);
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, loaded.clone()));
        Ok(loaded)
    }

    /// [`list_with`] over the cached groups.
    pub fn list(
        &self,
        svc: &ScanService,
        store: &ReviewStore,
        filter: ReviewFilter,
        sort: ReviewSort,
        matcher: Option<&dyn GroupMatcher>,
    ) -> Result<ReviewList> {
        let excluded = self.exclusions(svc)?;
        Ok(self
            .groups(svc, store)?
            .list_excluding(store, filter, sort, matcher, &excluded))
    }

    /// The files excluded by a user decision, cached by [`exclusions_key`].
    pub fn exclusions(&self, svc: &ScanService) -> Result<std::sync::Arc<Exclusions>> {
        let key = exclusions_key(svc)?;
        if let Some((k, e)) = &*self.excluded.lock().unwrap_or_else(|e| e.into_inner())
            && *k == key
        {
            return Ok(e.clone());
        }
        let loaded = std::sync::Arc::new(Exclusions::load(svc)?);
        *self.excluded.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, loaded.clone()));
        Ok(loaded)
    }

    /// [`progress`] over the cached groups.
    pub fn progress(&self, svc: &ScanService, store: &ReviewStore) -> Result<ReviewProgress> {
        Ok(self.groups(svc, store)?.progress(store))
    }
}

fn digest_of_or_read(r: &Readers, map: &DigestOf, f: FileId) -> Option<[u8; 32]> {
    map.get(&f).copied().or_else(|| {
        r.file_by_id(f)
            .ok()
            .flatten()
            .and_then(|rec| rec.identity)
            .map(|c| c.digest)
    })
}

// ---- one group ----------------------------------------------------------------------------------------------

/// What a member card shows beyond [`GroupMember`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberCard {
    pub file: FileId,
    pub thumb: Option<[u8; 32]>,
    pub name: String,
    /// The folder, relative to its source.
    pub folder: String,
    /// The source's folder name.
    pub source: String,
    /// Estimated JPEG quality (1-100).
    pub quality: Option<u8>,
    /// `YYYY-MM-DD HH:MM:SS`.
    pub captured: Option<String>,
    pub capture_ms: Option<i64>,
    pub camera: Option<String>,
    /// EXIF completeness: capture date, GPS, camera make/model, maker notes.
    pub has_date: bool,
    pub has_gps: bool,
    pub has_camera: bool,
    pub maker_notes: bool,
    pub format: Option<String>,
    /// The copy's source is offline (its recorded status, ADR-0136; the review reads no file system).
    #[serde(default)]
    pub offline: bool,
    /// The label of the source's volume, when recorded (ADR-0139).
    #[serde(default)]
    pub volume_label: Option<String>,
}

impl MemberCard {
    /// What to connect for this copy: the volume's label, else the source's folder name.
    pub fn drive(&self) -> &str {
        self.volume_label
            .as_deref()
            .filter(|l| !l.is_empty())
            .unwrap_or(&self.source)
    }

    /// A card with nothing known but the file (a vanished catalog row).
    pub fn empty(file: FileId) -> MemberCard {
        MemberCard {
            file,
            thumb: None,
            name: String::new(),
            folder: String::new(),
            source: String::new(),
            quality: None,
            captured: None,
            capture_ms: None,
            camera: None,
            has_date: false,
            has_gps: false,
            has_camera: false,
            maker_notes: false,
            format: None,
            offline: false,
            volume_label: None,
        }
    }

    /// How many of the four EXIF facts the copy carries.
    pub fn exif_score(&self) -> u8 {
        u8::from(self.has_date)
            + u8::from(self.has_gps)
            + u8::from(self.has_camera)
            + u8::from(self.maker_notes)
    }
}

/// One group ready for review: the facade's detail plus a card per member (same order: best first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewDetail {
    pub group: GroupDetail,
    pub cards: Vec<MemberCard>,
    pub reviewed: bool,
    pub key: String,
    /// Members excluded by a user decision (or an accepted AI suggestion), in display order.
    #[serde(default)]
    pub excluded: Vec<FileId>,
}

impl ReviewDetail {
    pub fn card(&self, f: FileId) -> Option<&MemberCard> {
        self.cards.iter().find(|c| c.file == f)
    }

    /// Members in display order (keeper first).
    pub fn members(&self) -> &[GroupMember] {
        &self.group.members
    }

    /// 1-based display number of a member ("matched member 1").
    pub fn number_of(&self, f: FileId) -> Option<usize> {
        self.group
            .members
            .iter()
            .position(|m| m.file == f)
            .map(|i| i + 1)
    }

    /// The member `f` was matched against, for labels: an exact copy of an exact copy is an exact copy of the
    /// first one (byte identity is transitive), so chains of exact copies collapse to their origin.
    pub fn matched_against(&self, f: FileId) -> Option<FileId> {
        let m = self.group.member(f)?;
        let mut via = m.via?;
        if m.edge == MemberEdge::Exact {
            let mut hops = 0;
            while let Some(v) = self.group.member(via)
                && v.edge == MemberEdge::Exact
                && let Some(next) = v.via
                && hops < self.group.members.len()
            {
                via = next;
                hops += 1;
            }
        }
        Some(via)
    }

    /// " of the keeper" or " of #n" for the member `f` was matched against ([`ReviewDetail::matched_against`]).
    pub fn matched_label(&self, f: FileId) -> String {
        match self.matched_against(f) {
            Some(v) if v == self.group.keeper || self.group.keeper_set.contains(&v) => {
                " of the keeper".to_owned()
            }
            Some(v) => self
                .number_of(v)
                .map(|n| format!(" of #{n}"))
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    /// The keeper set has more than one file (RAW+JPEG, ADR-0014/0037).
    pub fn is_pair(&self) -> bool {
        self.group.keeper_set.len() > 1
    }

    /// No copy of the group goes to the library: its keeper is excluded.
    pub fn keeper_excluded(&self) -> bool {
        self.excluded.contains(&self.group.keeper)
    }

    /// Members not excluded.
    pub fn kept(&self) -> usize {
        self.group.members.len() - self.excluded.len()
    }
}

/// Per source: its root, whether it is offline and its volume label.
struct Roots(
    HashMap<SourceId, PathBuf>,
    HashMap<SourceId, (bool, Option<String>)>,
);

impl Roots {
    fn new(r: &Readers) -> Result<Roots> {
        let sources = r.sources()?;
        let drives = sources
            .iter()
            .map(|s| {
                (
                    s.id,
                    (
                        s.status != ps_model::SourceStatus::Online,
                        s.device_hint
                            .as_deref()
                            .and_then(ps_scan::source::VolumeInfo::label_from_hint),
                    ),
                )
            })
            .collect();
        Ok(Roots(
            sources
                .into_iter()
                .map(|s| (s.id, path_from_bytes(&s.root)))
                .collect(),
            drives,
        ))
    }

    fn offline(&self, s: SourceId) -> bool {
        self.1.get(&s).is_some_and(|d| d.0)
    }

    fn volume_label(&self, s: SourceId) -> Option<String> {
        self.1.get(&s).and_then(|d| d.1.clone())
    }

    fn source_name(&self, s: SourceId) -> String {
        self.0
            .get(&s)
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

fn card(r: &Readers, roots: &Roots, rec: &FileRecord) -> Result<MemberCard> {
    let meta = r.metadata(rec.id)?;
    let f = meta.as_ref().map(|m| &m.fields);
    let rel = rec.key.path.display().into_owned();
    let folder = rel
        .rsplit_once('/')
        .map(|(d, _)| d.to_owned())
        .unwrap_or_default();
    Ok(MemberCard {
        file: rec.id,
        thumb: rec.identity.map(|c| c.digest),
        name: file_name(rec.key.path.file_name()),
        folder,
        source: roots.source_name(rec.key.source),
        quality: f.and_then(|f| f.jpeg_quality),
        // The catalog's date columns (re-dated rows, ADR-0071), shown at their precision (ADR-0069).
        captured: rec
            .capture_date()
            .or_else(|| meta.as_ref().and_then(|m| m.capture_date))
            .filter(|d| !d.undated)
            .map(|d| d.display()),
        capture_ms: rec.capture_ms,
        camera: f.and_then(|f| match (&f.camera_make, &f.camera_model) {
            (Some(a), Some(b)) if b.starts_with(a.as_str()) => Some(b.clone()),
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (None, Some(b)) => Some(b.clone()),
            (Some(a), None) => Some(a.clone()),
            (None, None) => None,
        }),
        has_date: f.is_some_and(|f| f.capture_time.is_some()),
        has_gps: rec.has_gps || f.is_some_and(|f| f.gps.is_some()),
        has_camera: f.is_some_and(|f| f.camera_model.is_some() || f.camera_make.is_some()),
        maker_notes: f.is_some_and(|f| f.has_maker_notes),
        format: rec.format.map(|x| x.label().to_owned()),
        offline: roots.offline(rec.key.source),
        volume_label: roots.volume_label(rec.key.source),
    })
}

/// One group with member cards and its review state.
pub fn show(svc: &ScanService, store: &ReviewStore, id: FileId) -> Result<ReviewDetail> {
    let group = svc.groups().show(id)?;
    let r = svc.engine().catalog().read();
    let roots = Roots::new(r)?;
    let mut cards = Vec::with_capacity(group.members.len());
    let mut digests = Vec::with_capacity(group.members.len());
    for m in &group.members {
        match r.file_by_id(m.file)? {
            Some(rec) => {
                if let Some(c) = rec.identity {
                    digests.push(c.digest);
                }
                cards.push(card(r, &roots, &rec)?);
            }
            None => cards.push(MemberCard::empty(m.file)),
        }
    }
    let key = membership_key(digests);
    let ids: Vec<FileId> = group.members.iter().map(|m| m.file).collect();
    let decisions = r.user_decisions_of(&ids)?;
    let excluded = ids
        .into_iter()
        .filter(|f| {
            decisions
                .get(f)
                .is_some_and(|d| d.decision == UserDecision::Exclude)
        })
        .collect();
    Ok(ReviewDetail {
        reviewed: store.is_reviewed(&key),
        group,
        cards,
        key,
        excluded,
    })
}

/// Mark a group reviewed (or not). Returns the new state.
pub fn set_reviewed(
    svc: &ScanService,
    store: &ReviewStore,
    id: FileId,
    reviewed: bool,
) -> Result<bool> {
    let d = show(svc, store, id)?;
    store.update(|s| {
        if reviewed {
            s.reviewed.insert(d.key.clone(), now_ms());
        } else {
            s.reviewed.remove(&d.key);
        }
    })?;
    svc.groups().set_reviewed(id, reviewed)?;
    Ok(reviewed)
}

// ---- stacks (best-of-stacks) ----------------------------------------------------------------------------------

fn stack_key(anchor: &ps_model::ContentId) -> String {
    let hex: String = anchor.digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("stack:{hex}")
}

/// A stack is reviewed: kept under its anchor (the content of its first shot), so it reads unreviewed again when
/// thresholds or a scan give it another first shot.
pub fn stack_reviewed(store: &ReviewStore, anchor: &ps_model::ContentId) -> bool {
    store.is_reviewed(&stack_key(anchor))
}

/// Mark a stack reviewed (or not).
pub fn set_stack_reviewed(
    store: &ReviewStore,
    anchor: &ps_model::ContentId,
    reviewed: bool,
) -> Result<()> {
    let key = stack_key(anchor);
    store.update(|s| {
        if reviewed {
            s.reviewed.insert(key, now_ms());
        } else {
            s.reviewed.remove(&key);
        }
    })
}

// ---- excluding a group (exclude-group-in-review) --------------------------------------------------------------

/// The files a user decision (or an accepted AI suggestion) excludes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exclusions(pub std::collections::HashSet<FileId>);

impl Exclusions {
    pub fn load(svc: &ScanService) -> Result<Exclusions> {
        Ok(Exclusions(
            svc.engine()
                .catalog()
                .read()
                .user_excluded_files()?
                .into_iter()
                .collect(),
        ))
    }
}

/// What [`Exclusions`] depends on: the count, id sum and latest time of the stored exclusions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ExclusionsKey([i64; 3]);

pub fn exclusions_key(svc: &ScanService) -> Result<ExclusionsKey> {
    let r = svc.engine().catalog().read();
    if !r.has_user_decisions()? {
        return Ok(ExclusionsKey::default());
    }
    Ok(r.with(|c| {
        Ok(c.query_row(
            "SELECT count(*), coalesce(sum(file_id), 0), coalesce(max(at), 0)
             FROM user_inclusion WHERE decision = 'exclude'",
            [],
            |row| Ok(ExclusionsKey([row.get(0)?, row.get(1)?, row.get(2)?])),
        )?)
    })?)
}

/// A copy's stored decision before a group exclusion replaced it.
#[derive(Clone, Debug, PartialEq)]
pub struct PriorDecision {
    pub file: FileId,
    pub decision: Option<UserDecision>,
    pub reason: Option<String>,
    pub ai_kind: Option<ps_model::AiKind>,
}

/// What [`exclude_group`] replaced, so [`include_group`] can undo it exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupExclusion {
    pub group: FileId,
    pub was_reviewed: bool,
    pub prior: Vec<PriorDecision>,
}

/// Exclude every copy of `group` ("keep none"): each member gets the user decision "exclude" with `reason`, in one
/// catalog transaction, and the group is marked reviewed. Nothing on disk changes. Refused while a cleanup run is
/// moving files (ADR-0099).
pub fn exclude_group(
    svc: &ScanService,
    store: &ReviewStore,
    group: FileId,
    reason: Option<String>,
) -> Result<GroupExclusion> {
    let d = show(svc, store, group)?;
    let ids: Vec<FileId> = d.members().iter().map(|m| m.file).collect();
    let reason = reason
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty());
    let prior = {
        let _edit = svc.edit()?;
        let r = svc.engine().catalog().read();
        let before = r.user_decisions_of(&ids)?;
        let prior = ids
            .iter()
            .filter(|f| {
                before
                    .get(f)
                    .is_none_or(|x| x.decision != UserDecision::Exclude)
            })
            .map(|f| match before.get(f) {
                Some(x) => PriorDecision {
                    file: *f,
                    decision: Some(x.decision),
                    reason: x.reason.clone(),
                    ai_kind: x.ai_kind,
                },
                None => PriorDecision {
                    file: *f,
                    decision: None,
                    reason: None,
                    ai_kind: None,
                },
            })
            .collect();
        // A copy already excluded keeps its own record (an accepted AI suggestion stays one).
        let already = |f: &FileId| {
            before
                .get(f)
                .is_some_and(|x| x.decision == UserDecision::Exclude)
        };
        svc.engine().catalog().writer().set_user_decisions(
            ids.iter()
                .filter(|f| !already(f))
                .map(|f| DecisionWrite {
                    file: *f,
                    decision: Some(UserDecision::Exclude),
                    reason: reason.clone(),
                    ai_kind: None,
                })
                .collect(),
        )?;
        prior
    };
    if !d.reviewed {
        set_reviewed(svc, store, group, true)?;
    }
    Ok(GroupExclusion {
        group,
        was_reviewed: d.reviewed,
        prior,
    })
}

/// Put an excluded group back. With `undo` (the [`GroupExclusion`] of the exclusion just made), every copy gets
/// back the decision it had and the group its review state. Without it, the user's own exclusions are cleared
/// from every member, returning each copy to its automatic state; exclusions recorded by accepting an AI
/// suggestion are kept. Returns the group as it is now.
pub fn include_group(
    svc: &ScanService,
    store: &ReviewStore,
    group: FileId,
    undo: Option<&GroupExclusion>,
) -> Result<ReviewDetail> {
    let d = show(svc, store, group)?;
    {
        let _edit = svc.edit()?;
        let rows: Vec<DecisionWrite> = match undo {
            Some(u) => u
                .prior
                .iter()
                .map(|p| DecisionWrite {
                    file: p.file,
                    decision: p.decision,
                    reason: p.reason.clone(),
                    ai_kind: p.ai_kind,
                })
                .collect(),
            None => {
                let ids: Vec<FileId> = d.members().iter().map(|m| m.file).collect();
                let before = svc.engine().catalog().read().user_decisions_of(&ids)?;
                ids.into_iter()
                    .filter(|f| {
                        before.get(f).is_some_and(|x| {
                            x.decision == UserDecision::Exclude && x.ai_kind.is_none()
                        })
                    })
                    .map(|f| DecisionWrite {
                        file: f,
                        decision: None,
                        reason: None,
                        ai_kind: None,
                    })
                    .collect()
            }
        };
        if !rows.is_empty() {
            svc.engine().catalog().writer().set_user_decisions(rows)?;
        }
    }
    if let Some(u) = undo
        && !u.was_reviewed
    {
        set_reviewed(svc, store, group, false)?;
    }
    show(svc, store, group)
}

// ---- suggestions --------------------------------------------------------------------------------------------

/// One side of a suggestion pair.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuggestionSide {
    pub card: MemberCard,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: u64,
    /// The duplicate group the file is in, if any (it stays there; nothing is merged).
    pub group: Option<FileId>,
}

/// A similar-shot suggestion with both shots described.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuggestionCard {
    pub info: SuggestionInfo,
    pub a: SuggestionSide,
    pub b: SuggestionSide,
    /// Capture time difference (b - a, absolute), when both are dated.
    pub time_delta_ms: Option<i64>,
}

impl SuggestionCard {
    /// "5 s apart", "same second", "2 min apart".
    pub fn delta_label(&self) -> Option<String> {
        self.time_delta_ms.map(crate::groups::delta_text)
    }
}

fn side(r: &Readers, roots: &Roots, f: FileId) -> Result<(SuggestionSide, Option<[u8; 32]>)> {
    let Some(rec) = r.file_by_id(f)? else {
        return Ok((
            SuggestionSide {
                card: MemberCard::empty(f),
                width: None,
                height: None,
                size: 0,
                group: None,
            },
            None,
        ));
    };
    Ok((
        SuggestionSide {
            card: card(r, roots, &rec)?,
            width: rec.width,
            height: rec.height,
            size: rec.stat.size,
            group: r.group_of_file(f)?,
        },
        rec.identity.map(|c| c.digest),
    ))
}

/// Undismissed similar-shot suggestions (never collapsed), one per pair of shots, up to `limit`.
pub fn suggestions(
    svc: &ScanService,
    store: &ReviewStore,
    limit: u64,
) -> Result<Vec<SuggestionCard>> {
    let r = svc.engine().catalog().read();
    let roots = Roots::new(r)?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for info in svc.groups().suggestions(None, u64::MAX >> 1)? {
        if out.len() as u64 >= limit {
            break;
        }
        let (a, da) = side(r, &roots, info.file_a)?;
        let (b, db) = side(r, &roots, info.file_b)?;
        if let (Some(x), Some(y)) = (da, db) {
            let key = pair_key(x, y);
            // Dismissed, or the same two shots already listed (copies on other drives).
            if store.is_dismissed(&key) || !seen.insert(key) {
                continue;
            }
        }
        let time_delta_ms = a
            .card
            .capture_ms
            .zip(b.card.capture_ms)
            .map(|(x, y)| (x - y).abs());
        out.push(SuggestionCard {
            info,
            a,
            b,
            time_delta_ms,
        });
    }
    Ok(out)
}

/// Dismiss a suggestion: it no longer shows, after restarts and rescans too. Files and groups are unchanged.
pub fn dismiss(svc: &ScanService, store: &ReviewStore, a: FileId, b: FileId) -> Result<()> {
    let r = svc.engine().catalog().read();
    let content = |f: FileId| -> Result<[u8; 32]> {
        r.file_by_id(f)?
            .and_then(|rec| rec.identity)
            .map(|c| c.digest)
            .ok_or(GroupError::NoContent(f))
    };
    let key = pair_key(content(a)?, content(b)?);
    store.update(|s| {
        s.dismissed.insert(key, now_ms());
    })?;
    Ok(())
}

/// Number of dismissed suggestions (tests, the CLI).
pub fn dismissed_count(store: &ReviewStore) -> usize {
    store.read(|s| s.dismissed.len())
}

/// Explain why two members are (or are not) the same photo.
pub fn explain(svc: &ScanService, a: FileId, b: FileId) -> Result<Vec<String>> {
    svc.groups().explain_pair(a, b)
}

/// Is `edge` a byte-identical join?
pub fn is_exact(edge: MemberEdge) -> bool {
    edge == MemberEdge::Exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_key_counts_duplicates_and_ignores_order() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert_eq!(membership_key(vec![a, b]), membership_key(vec![b, a]));
        assert_ne!(membership_key(vec![a, b]), membership_key(vec![a, b, b]));
        assert_eq!(pair_key(a, b), pair_key(b, a));
    }

    #[test]
    fn store_persists_review_state() {
        let tmp = tempfile::tempdir().expect("tmp");
        let s = ReviewStore::open(tmp.path());
        s.update(|st| st.reviewed.insert("k".into(), 1))
            .expect("save");
        let again = ReviewStore::open(tmp.path());
        assert!(again.is_reviewed("k"));
    }

    #[test]
    fn damaged_review_state_is_kept_aside() {
        let tmp = tempfile::tempdir().expect("tmp");
        std::fs::write(tmp.path().join(REVIEW_FILE), b"{\"reviewed\": [").unwrap();
        let s = ReviewStore::open(tmp.path());
        assert!(!s.is_reviewed("k"));
        s.update(|st| st.reviewed.insert("k".into(), 1))
            .expect("save");
        let names: Vec<String> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with("review-state.json.damaged-")),
            "{names:?}"
        );
        assert!(ReviewStore::open(tmp.path()).is_reviewed("k"));
    }
}

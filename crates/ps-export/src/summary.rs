//! The drive summary (ADR-0143): for every source, which of its photos exist nowhere else, which also exist on
//! which other sources, which are in the library, and whether the source may be called safe to wipe.
//!
//! Pure over the catalogued files, their derived dispositions ([crate::derive_dispositions]) and the duplicate
//! groups. Nothing here reads a source.
//!
//! What "the same photo" means here: **the same bytes**. Two files are the same photo when they have the same full
//! content identity (ADR-0011). A resized, recompressed or otherwise re-saved version on another source is *not*
//! counted as a copy: wiping the original would lose quality. A file identified by samples only (over 256 MB) is
//! never counted as identical to another file. The duplicate group is used for one thing only, and only on the
//! library side: a file whose group's best copy is in the library is accounted for, as in the completion report
//! (ADR-0023), unless it ranks above a best copy the user chose (ADR-0096). Other versions on other sources are
//! reported beside the "only here" figure, for information; they never make a source safe to wipe.
//!
//! A photo is counted once per source, however many files on the source hold its bytes.

use std::collections::{BTreeMap, HashMap};

use ps_model::{ContentId, ContentIdKind, Disposition, FileId, SourceId};
use serde::Serialize;

use crate::disposition::{FileDisposition, FileFacts, GroupFacts};

/// A count of photos (distinct contents on one source) or files, with their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tally {
    pub count: u64,
    pub bytes: u64,
}

impl Tally {
    fn add(&mut self, bytes: u64) {
        self.count += 1;
        self.bytes += bytes;
    }
}

/// Photos of a source that another source also holds, byte for byte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AlsoOn {
    pub source: SourceId,
    /// Photos of the summarized source that are also on this one.
    pub photos: Tally,
    /// Of those, the ones that are not in the library.
    pub not_in_library: Tally,
    /// This source is another folder of the same drive (the same volume): its copies go when the drive is
    /// wiped, so they never count as a copy elsewhere.
    pub same_drive: bool,
}

/// Why a source is not called safe to wipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum WipeBlocker {
    /// No completed scan has covered the source: what is on it is not known.
    NotScanned,
    /// Photos that are neither in the library nor, byte for byte, on another source.
    OnlyHere { photos: u64, bytes: u64 },
    /// Files found but not examined yet (no content identity): they may be photos.
    NotExamined { files: u64 },
    /// Files that could not be read after retries: they may be photos.
    Unreadable { files: u64 },
    /// Files whose duplicate groups wait for a rescan before their coverage can be trusted (ADR-0108).
    RescanNeeded { files: u64 },
}

/// Whether, and in which sense, a source may be called safe to wipe. Only the first two say so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum WipeVerdict {
    /// Every photo on the source has a verified copy in the library (its own bytes, or the best copy of its
    /// duplicate group).
    InLibrary,
    /// The weaker statement: every photo is in the library or, byte for byte, on these other sources (the fewest
    /// that hold all of them, chosen greedily). Those copies were hashed when their source was last scanned.
    OnOtherSources { sources: Vec<SourceId> },
    /// The source was scanned and holds no photo.
    NoPhotos,
    /// Not stated.
    NotSafe { blockers: Vec<WipeBlocker> },
}

impl WipeVerdict {
    /// Whether the verdict says the source is safe to wipe (in either sense).
    pub fn is_safe(&self) -> bool {
        matches!(
            self,
            WipeVerdict::InLibrary | WipeVerdict::OnOtherSources { .. }
        )
    }
}

/// What is known about a source besides its files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceState {
    /// A completed scan covered the source while it was online throughout.
    pub scanned: bool,
    /// Files bearing on the source that wait for the frame-identity re-read (ADR-0108).
    pub rescan_needed: u64,
    /// A key shared by the sources that are folders of one drive (one volume); `None`: a drive of its own.
    pub drive: Option<u64>,
}

/// One source's summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DriveSummary {
    pub source: SourceId,
    /// Catalogued files present on the source (photos, clutter and the rest).
    pub files: u64,
    /// Photos on the source: distinct contents of present, examined, not excluded files.
    pub photos: Tally,
    /// Files holding photos (at least `photos.count`; more when the source holds a photo twice).
    pub photo_files: u64,
    /// Photos whose own bytes have a verified copy in the library.
    pub in_library: Tally,
    /// Photos that are not in the library themselves but whose duplicate group's best copy is.
    pub best_copy_in_library: Tally,
    /// Photos that are neither in the library nor, byte for byte, on a source on another drive.
    pub only_here: Tally,
    /// Of `only_here`: photos with another version (resized, re-saved, or a better original) on another source.
    /// Not a copy; for information.
    pub other_version_elsewhere: Tally,
    /// Of `other_version_elsewhere`: photos whose group's best copy is on another source.
    pub best_copy_elsewhere: Tally,
    /// Of `only_here`: files identified by samples (over 256 MB), which are never compared with other files.
    pub compared_by_samples: Tally,
    /// Photos that are not in the library but are, byte for byte, on at least one other source.
    pub on_other_sources_only: Tally,
    /// Per other source: the photos it also holds, byte for byte (most photos first).
    pub also_on: Vec<AlsoOn>,
    /// Excluded files (caches, graphics, too small, the user's exclusions): counted apart, never blocking.
    pub clutter: Tally,
    /// Files found but not examined yet.
    pub not_examined: Tally,
    /// Files that could not be read after retries.
    pub unreadable: Tally,
    /// Catalogued files gone from the source since they were scanned (not counted in `files`).
    pub missing: u64,
    pub verdict: WipeVerdict,
}

/// The summaries of every source in `states` and every source with files, by source id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveSummaries {
    pub drives: Vec<DriveSummary>,
    /// The files of the photos that are only on the source asked for (`only_here_of`), every file of each.
    pub only_here_files: Vec<FileId>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum InLibrary {
    No,
    BestCopy,
    Own,
}

/// A present file with a content identity.
struct Held {
    content: ContentId,
    source: SourceId,
    /// A photo (counted), or a file that only holds bytes (excluded or unreadable rows with an identity).
    photo: bool,
    library: InLibrary,
    size: u64,
    other_version: bool,
    best_elsewhere: bool,
    file: FileId,
}

#[derive(Default)]
struct Acc {
    files: u64,
    photos: Tally,
    photo_files: u64,
    in_library: Tally,
    best_copy_in_library: Tally,
    only_here: Tally,
    other_version_elsewhere: Tally,
    best_copy_elsewhere: Tally,
    compared_by_samples: Tally,
    on_other_sources_only: Tally,
    also_on: BTreeMap<SourceId, (Tally, Tally)>,
    /// Photos not in the library, by the set of other sources that hold them.
    elsewhere_sets: HashMap<Vec<SourceId>, u64>,
    clutter: Tally,
    not_examined: Tally,
    unreadable: Tally,
    missing: u64,
}

/// Summarize every source. `files` and `dispositions` are parallel ([crate::derive_dispositions]' output);
/// `only_here_of` asks for the files of that source's "only here" photos as well.
pub fn summarize_drives(
    files: &[FileFacts],
    dispositions: &[FileDisposition],
    groups: &[GroupFacts],
    states: &BTreeMap<SourceId, SourceState>,
    only_here_of: Option<SourceId>,
) -> DriveSummaries {
    let mut acc: BTreeMap<SourceId, Acc> = states.keys().map(|s| (*s, Acc::default())).collect();
    // Members of groups with a present member on another source, and whether the group's best copy is there.
    let index: HashMap<FileId, usize> = if groups.is_empty() {
        HashMap::new()
    } else {
        files.iter().enumerate().map(|(i, f)| (f.file, i)).collect()
    };
    let present = |i: usize| dispositions[i].disposition != Disposition::Missing;
    let mut versions: HashMap<FileId, bool> = HashMap::new();
    for g in groups {
        let mut sources: Vec<SourceId> = g
            .members
            .iter()
            .filter_map(|m| index.get(m).copied())
            .filter(|&i| present(i))
            .map(|i| files[i].source)
            .collect();
        sources.sort_unstable();
        sources.dedup();
        if sources.len() < 2 {
            continue;
        }
        let keeper = g
            .keeper_set
            .first()
            .and_then(|k| index.get(k).copied())
            .filter(|&i| present(i))
            .map(|i| files[i].source);
        for m in &g.members {
            if let Some(&i) = index.get(m) {
                let best_elsewhere =
                    keeper.is_some_and(|k| k != files[i].source) && !g.keeper_set.contains(m);
                versions.insert(*m, best_elsewhere);
            }
        }
    }
    let drive_of = |s: SourceId| states.get(&s).and_then(|st| st.drive);
    let same_drive = |a: SourceId, b: SourceId| drive_of(a).is_some() && drive_of(a) == drive_of(b);
    let mut held: Vec<Held> = Vec::with_capacity(files.len());
    for (f, d) in files.iter().zip(dispositions) {
        let a = acc.entry(f.source).or_default();
        // Where the file stands, as if it were at its path (a quarantined file is still on the drive).
        let (standing, better_than_keeper) = match d.disposition {
            Disposition::Missing => {
                a.missing += 1;
                continue;
            }
            Disposition::Quarantined => (d.prior.unwrap_or(Disposition::Pending), false),
            other => (other, d.better_than_keeper),
        };
        a.files += 1;
        let library = match standing {
            Disposition::Exported => InLibrary::Own,
            Disposition::Covered if !better_than_keeper => InLibrary::BestCopy,
            _ => InLibrary::No,
        };
        let photo = match standing {
            Disposition::Excluded => {
                a.clutter.add(f.size);
                false
            }
            Disposition::Unreadable => {
                a.unreadable.add(f.size);
                false
            }
            _ if f.content.is_none() => {
                a.not_examined.add(f.size);
                false
            }
            _ => true,
        };
        let Some(content) = f.content else { continue };
        if photo {
            a.photo_files += 1;
        }
        let version = versions.get(&f.file).copied();
        held.push(Held {
            content,
            source: f.source,
            photo,
            library,
            size: f.size,
            other_version: version.is_some(),
            best_elsewhere: version == Some(true),
            file: f.file,
        });
    }
    held.sort_unstable_by_key(|a| (a.content, a.source));
    let mut only_here_files = Vec::new();
    let mut holders: Vec<SourceId> = Vec::new();
    let mut i = 0;
    while i < held.len() {
        let mut end = i;
        while end < held.len() && held[end].content == held[i].content {
            end += 1;
        }
        let run = &held[i..end];
        let full = run[0].content.kind == ContentIdKind::Full;
        holders.clear();
        if full {
            holders.extend(run.iter().map(|h| h.source));
            holders.dedup();
        }
        let mut j = 0;
        while j < run.len() {
            let mut k = j;
            while k < run.len() && run[k].source == run[j].source {
                k += 1;
            }
            let here = &run[j..k];
            j = k;
            let Some(first) = here.iter().find(|h| h.photo) else {
                continue;
            };
            let source = first.source;
            let size = first.size;
            let photos = || here.iter().filter(|h| h.photo);
            let library = photos().map(|h| h.library).max().unwrap_or(InLibrary::No);
            let Some(a) = acc.get_mut(&source) else {
                continue;
            };
            a.photos.add(size);
            match library {
                InLibrary::Own => a.in_library.add(size),
                InLibrary::BestCopy => a.best_copy_in_library.add(size),
                InLibrary::No => {}
            }
            for o in holders.iter().filter(|s| **s != source) {
                let e = a.also_on.entry(*o).or_default();
                e.0.add(size);
                if library == InLibrary::No {
                    e.1.add(size);
                }
            }
            // Another folder of the same drive is not "elsewhere".
            let others: Vec<SourceId> = holders
                .iter()
                .copied()
                .filter(|s| *s != source && !same_drive(source, *s))
                .collect();
            if library != InLibrary::No {
                continue;
            }
            if others.is_empty() {
                a.only_here.add(size);
                if !full {
                    a.compared_by_samples.add(size);
                }
                if photos().any(|h| h.other_version) {
                    a.other_version_elsewhere.add(size);
                }
                if photos().any(|h| h.best_elsewhere) {
                    a.best_copy_elsewhere.add(size);
                }
                if only_here_of == Some(source) {
                    only_here_files.extend(photos().map(|h| h.file));
                }
            } else {
                a.on_other_sources_only.add(size);
                *a.elsewhere_sets.entry(others).or_default() += 1;
            }
        }
        i = end;
    }
    only_here_files.sort_unstable();
    let drives = acc
        .into_iter()
        .map(|(source, a)| {
            let state = states.get(&source).copied().unwrap_or_default();
            let verdict = verdict(&a, state);
            let mut also_on: Vec<AlsoOn> = a
                .also_on
                .into_iter()
                .map(|(other, (photos, not_in_library))| AlsoOn {
                    source: other,
                    photos,
                    not_in_library,
                    same_drive: same_drive(source, other),
                })
                .collect();
            also_on.sort_by(|x, y| {
                y.photos
                    .count
                    .cmp(&x.photos.count)
                    .then(x.source.cmp(&y.source))
            });
            DriveSummary {
                source,
                files: a.files,
                photos: a.photos,
                photo_files: a.photo_files,
                in_library: a.in_library,
                best_copy_in_library: a.best_copy_in_library,
                only_here: a.only_here,
                other_version_elsewhere: a.other_version_elsewhere,
                best_copy_elsewhere: a.best_copy_elsewhere,
                compared_by_samples: a.compared_by_samples,
                on_other_sources_only: a.on_other_sources_only,
                also_on,
                clutter: a.clutter,
                not_examined: a.not_examined,
                unreadable: a.unreadable,
                missing: a.missing,
                verdict,
            }
        })
        .collect();
    DriveSummaries {
        drives,
        only_here_files,
    }
}

/// The verdict of one source. Safe only when nothing at all speaks against it.
fn verdict(a: &Acc, state: SourceState) -> WipeVerdict {
    let mut blockers = Vec::new();
    if !state.scanned {
        blockers.push(WipeBlocker::NotScanned);
    }
    if a.only_here.count > 0 {
        blockers.push(WipeBlocker::OnlyHere {
            photos: a.only_here.count,
            bytes: a.only_here.bytes,
        });
    }
    if a.not_examined.count > 0 {
        blockers.push(WipeBlocker::NotExamined {
            files: a.not_examined.count,
        });
    }
    if a.unreadable.count > 0 {
        blockers.push(WipeBlocker::Unreadable {
            files: a.unreadable.count,
        });
    }
    if state.rescan_needed > 0 {
        blockers.push(WipeBlocker::RescanNeeded {
            files: state.rescan_needed,
        });
    }
    if !blockers.is_empty() {
        return WipeVerdict::NotSafe { blockers };
    }
    if a.photos.count == 0 {
        return WipeVerdict::NoPhotos;
    }
    if a.on_other_sources_only.count == 0 {
        return WipeVerdict::InLibrary;
    }
    WipeVerdict::OnOtherSources {
        sources: cover(&a.elsewhere_sets),
    }
}

/// The fewest sources (chosen greedily: the one holding most of what is left, the lower id on a tie) that
/// together hold every photo of `sets`, each given by the sources that hold it.
fn cover(sets: &HashMap<Vec<SourceId>, u64>) -> Vec<SourceId> {
    let mut left: Vec<(&Vec<SourceId>, u64)> = sets.iter().map(|(k, n)| (k, *n)).collect();
    let mut chosen = Vec::new();
    while !left.is_empty() {
        let mut gain: BTreeMap<SourceId, u64> = BTreeMap::new();
        for (set, n) in &left {
            for s in set.iter() {
                *gain.entry(*s).or_default() += n;
            }
        }
        let Some((best, _)) = gain
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        else {
            break;
        };
        chosen.push(best);
        left.retain(|(set, _)| !set.contains(&best));
    }
    chosen.sort_unstable();
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use ps_model::RelPath;

    fn file(id: i64, source: i64, content: u8) -> FileFacts {
        FileFacts {
            file: FileId(id),
            source: SourceId(source),
            rel_path: RelPath::from_bytes(format!("f{id}.jpg").into_bytes()).expect("path"),
            size: 10,
            content: Some(ContentId::full([content; 32])),
            class: Some(ps_model::PhotoClass::Photo),
            unreadable: false,
            missing: false,
            user_excluded: false,
            quarantined: None,
            damaged: false,
            not_picked: false,
        }
    }

    fn standing(id: i64, d: Disposition) -> FileDisposition {
        FileDisposition {
            file: FileId(id),
            disposition: d,
            reason: None,
            library_path: None,
            prior: None,
            quarantine_path: None,
            better_than_keeper: false,
            regrouped: false,
        }
    }

    fn one(files: &[FileFacts], d: &[FileDisposition]) -> DriveSummary {
        let states: BTreeMap<SourceId, SourceState> = [(
            SourceId(1),
            SourceState {
                scanned: true,
                ..SourceState::default()
            },
        )]
        .into();
        summarize_drives(files, d, &[], &states, None)
            .drives
            .into_iter()
            .find(|s| s.source == SourceId(1))
            .expect("summary")
    }

    /// A copy that ranks above the best copy the user chose is covered by that choice, but the library does not
    /// hold its quality (ADR-0096): it is not "in the library" here.
    #[test]
    fn a_copy_better_than_the_chosen_keeper_is_not_in_the_library() {
        let files = [file(1, 1, 1), file(2, 1, 2)];
        let mut better = standing(2, Disposition::Covered);
        better.better_than_keeper = true;
        let s = one(&files, &[standing(1, Disposition::Covered), better]);
        assert_eq!(s.best_copy_in_library.count, 1);
        assert_eq!(s.only_here.count, 1);
        assert!(!s.verdict.is_safe());
    }

    /// A file in the quarantine folder is still on the drive: it counts by what it was before the move; a file
    /// gone from the source is not on the drive; a photo held by two files is one photo.
    #[test]
    fn quarantined_missing_and_twice_held_files() {
        let files = [file(1, 1, 1), file(2, 1, 2), file(3, 1, 3), file(4, 1, 3)];
        let mut moved = standing(1, Disposition::Quarantined);
        moved.prior = Some(Disposition::Exported);
        let d = [
            moved,
            standing(2, Disposition::Missing),
            standing(3, Disposition::Exported),
            standing(4, Disposition::Exported),
        ];
        let s = one(&files, &d);
        assert_eq!((s.files, s.missing), (3, 1));
        assert_eq!((s.photos.count, s.photo_files), (2, 3));
        assert_eq!(
            s.in_library,
            Tally {
                count: 2,
                bytes: 20
            }
        );
        assert_eq!(s.verdict, WipeVerdict::InLibrary);
        // Superseded and not-picked photos are not in the library.
        let d = [
            standing(1, Disposition::Superseded),
            standing(2, Disposition::NotPicked),
            standing(3, Disposition::Unreadable),
            standing(4, Disposition::Excluded),
        ];
        let s = one(&files, &d);
        assert_eq!(s.only_here.count, 2);
        assert_eq!((s.unreadable.count, s.clutter.count), (1, 1));
        assert_eq!(
            s.verdict,
            WipeVerdict::NotSafe {
                blockers: vec![
                    WipeBlocker::OnlyHere {
                        photos: 2,
                        bytes: 20
                    },
                    WipeBlocker::Unreadable { files: 1 }
                ]
            }
        );
    }

    #[test]
    fn cover_prefers_the_source_that_holds_most() {
        let (a, b, c) = (SourceId(1), SourceId(2), SourceId(3));
        let sets: HashMap<Vec<SourceId>, u64> =
            [(vec![a, b], 5), (vec![b, c], 4), (vec![c], 1)].into();
        // b holds 9 of 10; c is needed for the last one.
        assert_eq!(cover(&sets), vec![b, c]);
        let one: HashMap<Vec<SourceId>, u64> = [(vec![a, c], 2), (vec![c, a], 0)].into();
        assert_eq!(cover(&one), vec![a]);
        assert!(cover(&HashMap::new()).is_empty());
    }
}

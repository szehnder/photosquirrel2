//! Staged rollout: the schedule, the bucket and the one eligibility function (ADR-0131, spec `app-updates`
//! "Rollout schedule", "Rollout bucket", "Gradual automatic offers").
//!
//! Everything here only ever turns an offer into "not yet": it runs after the signature, the version order and
//! the payload rules have said yes, and it adds no way to install anything those rules refuse.

use sha2::{Digest, Sha256};

use crate::manifest::Rollout;

/// Seconds in an hour.
const HOUR: i64 = 3_600;

impl Rollout {
    /// Seconds since the epoch of `start`.
    pub fn start_secs(&self) -> Option<i64> {
        parse_rfc3339(&self.start)
    }

    /// The percentage in force at `t` (seconds since the epoch): that of the last step whose time has come, and
    /// of the first step before the start. A rollout whose start cannot be read counts as 100: such a manifest
    /// never passes [`crate::manifest::verify`].
    pub fn percent_at(&self, t: i64) -> u8 {
        let Some(start) = self.start_secs() else {
            return 100;
        };
        let mut percent = self.steps.first().map_or(100, |s| s.percent);
        for step in &self.steps {
            if start.saturating_add(i64::from(step.after_hours) * HOUR) <= t {
                percent = step.percent;
            }
        }
        percent
    }
}

/// A fresh random seed: 16 bytes from the operating system, as 32 hex digits.
pub fn new_seed() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // No random source: fall back to what is at hand. A weaker seed only makes buckets less even.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&now.to_be_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The bucket (0-99) of an installation for a version: the first 8 bytes of `SHA-256(seed || 0x00 || version)` as
/// a big-endian number, modulo 100. The same for one version every time, unrelated between versions.
pub fn bucket(seed: &str, version: &str) -> u8 {
    let mut h = Sha256::new();
    h.update(seed.as_bytes());
    h.update([0u8]);
    h.update(version.as_bytes());
    let digest = h.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    // The remainder is below 100.
    u8::try_from(u64::from_be_bytes(first) % 100).unwrap_or(0)
}

/// What decides whether a verified, order-correct version is offered now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// The version is in a verified `withdrawn` list.
    pub withdrawn: bool,
    /// The percentage in force.
    pub percent: u8,
    pub urgent: bool,
    pub beta: bool,
    /// This check is "Check for updates".
    pub manual: bool,
    /// An earlier manual check offered this very version.
    pub manual_choice: bool,
    /// This installation's bucket for the version.
    pub bucket: u8,
}

/// The outcome of [`decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Never offered; an offer and a staged file of it are dropped.
    Withdrawn,
    /// Offered to nobody; an existing offer is held.
    Paused,
    Offer,
    /// Not yet: "up to date", nothing downloaded, decided again at the next check.
    Wait,
}

/// Design D4, in order: withdrawn, paused, anyone who skips the ramp, the bucket, otherwise wait.
pub fn decide(f: &Facts) -> Decision {
    if f.withdrawn {
        Decision::Withdrawn
    } else if f.percent == 0 {
        Decision::Paused
    } else if f.urgent || f.beta || f.manual || f.manual_choice || f.bucket < f.percent {
        Decision::Offer
    } else {
        Decision::Wait
    }
}

/// Seconds since the epoch of an RFC 3339 time in the `YYYY-MM-DDTHH:MM:SSZ` form the release tooling writes.
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let n = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = text.get(range)?;
        if digits.bytes().all(|c| c.is_ascii_digit()) {
            digits.parse().ok()
        } else {
            None
        }
    };
    civil_to_secs(
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    )
}

/// Seconds since the epoch of an HTTP date in the IMF-fixdate form (`Tue, 01 Dec 2026 17:36:38 GMT`).
pub fn parse_http_date(text: &str) -> Option<i64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [day_name, day, month, year, time, zone] = parts.as_slice() else {
        return None;
    };
    if !day_name.ends_with(',') || *zone != "GMT" {
        return None;
    }
    let month = i64::try_from(MONTHS.iter().position(|m| m == month)?).ok()? + 1;
    let mut t = time.split(':');
    let (h, m, s) = (t.next()?, t.next()?, t.next()?);
    if t.next().is_some() {
        return None;
    }
    let num = |v: &str| v.parse::<i64>().ok();
    civil_to_secs(num(year)?, month, num(day)?, num(h)?, num(m)?, num(s)?)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// An HTTP date for `secs` (what a server writes in `Date`), for tests and the test server.
pub fn format_http_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    // 1970-01-01 was a Thursday.
    let weekday = DAYS[usize::try_from((days + 3).rem_euclid(7)).unwrap_or(0)];
    format!(
        "{weekday}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        MONTHS[usize::try_from(m - 1).unwrap_or(0)],
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// An RFC 3339 `...Z` time for `secs`.
pub fn format_rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

fn civil_to_secs(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> Option<i64> {
    if !(1970..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || !(0..24).contains(&h)
        || !(0..60).contains(&mi)
        || !(0..60).contains(&s)
    {
        return None;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if d < 1 || d > month_days[usize::try_from(m - 1).ok()?] {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + h * 3_600 + mi * 60 + s)
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Step;

    fn schedule(start: &str) -> Rollout {
        Rollout {
            start: start.into(),
            steps: [(0, 5), (48, 25), (120, 100)]
                .map(|(after_hours, percent)| Step {
                    after_hours,
                    percent,
                })
                .to_vec(),
        }
    }

    #[test]
    fn scenario_app_updates_percentage_follows_the_schedule() {
        let r = schedule("2027-02-01T12:00:00Z");
        let t = r.start_secs().expect("start");
        let at = |hours: i64| r.percent_at(t + hours * HOUR);
        assert_eq!([at(-1), at(1), at(47), at(48), at(121)], [5, 5, 5, 25, 100]);
        // The edges: the instant a step starts, and a second before it.
        assert_eq!(r.percent_at(t + 48 * HOUR - 1), 5);
        assert_eq!(r.percent_at(t + 120 * HOUR), 100);
        // A pause is one step at 0%, complete one at 100%.
        let pause = Rollout {
            start: r.start.clone(),
            steps: vec![Step {
                after_hours: 0,
                percent: 0,
            }],
        };
        assert_eq!(pause.percent_at(t + 1_000 * HOUR), 0);
    }

    #[test]
    fn dates_parse_and_round_trip() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-12-01T17:36:38Z"), Some(1_796_146_598));
        assert_eq!(
            parse_http_date("Tue, 01 Dec 2026 17:36:38 GMT"),
            Some(1_796_146_598)
        );
        for secs in [0, 86_399, 951_782_400, 1_796_146_598, 4_102_444_799] {
            assert_eq!(parse_rfc3339(&format_rfc3339(secs)), Some(secs));
            assert_eq!(parse_http_date(&format_http_date(secs)), Some(secs));
        }
        assert_eq!(
            format_http_date(1_796_146_598),
            "Tue, 01 Dec 2026 17:36:38 GMT"
        );
        // Malformed or out-of-range input reads as no date.
        for bad in [
            "",
            "2026-12-01",
            "2026-12-01T17:36:38+00:00",
            "2026-13-01T00:00:00Z",
            "2026-02-30T00:00:00Z",
            "2026-12-01T24:00:00Z",
            "2026-12-01T00:60:00Z",
            "1969-12-31T23:59:59Z",
            "2026-1x-01T00:00:00Z",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad:?}");
        }
        for bad in [
            "",
            "yesterday",
            "Tue, 01 Dec 2026 17:36:38 PST",
            "Tue, 01 Foo 2026 17:36:38 GMT",
            "Tue, 32 Dec 2026 17:36:38 GMT",
            "Tue, 01 Dec 2026 25:00:00 GMT",
            "Tue 01 Dec 2026 17:36:38 GMT",
            "Tue, 01 Dec 2026 17:36 GMT",
        ] {
            assert_eq!(parse_http_date(bad), None, "{bad:?}");
        }
        // Leap days.
        assert!(parse_rfc3339("2028-02-29T00:00:00Z").is_some());
        assert_eq!(parse_rfc3339("2027-02-29T00:00:00Z"), None);
    }

    #[test]
    fn scenario_app_updates_bucket_is_stable_for_a_version_and_differs_between_versions() {
        let tmp = tempfile::tempdir().expect("tmp");
        let dir = crate::UpdateDir::at(tmp.path());
        let (mut below_a, mut below_b, mut below_both) = (0u32, 0u32, 0u32);
        let seeds: Vec<String> = (0..10_000).map(|_| new_seed()).collect();
        assert_ne!(seeds[0], seeds[1]);
        for (i, seed) in seeds.iter().enumerate() {
            // The seed lives in the update state; reloading it must not change a bucket. Writing the file for
            // every seed is slow, so one in 250 goes through the disk and the rest through a round trip in memory.
            let state = crate::UpdateState {
                rollout_seed: Some(seed.clone()),
                ..Default::default()
            };
            let state = if i % 250 == 0 {
                state.save(&dir).expect("save");
                crate::UpdateState::load(&dir)
            } else {
                serde_json::from_slice(&serde_json::to_vec(&state).expect("json")).expect("state")
            };
            let seed = state.rollout_seed.as_deref().expect("seed");
            let (a, b) = (bucket(seed, "0.5.1"), bucket(seed, "0.5.2"));
            assert_eq!((a, b), (bucket(seed, "0.5.1"), bucket(seed, "0.5.2")));
            assert!(a < 100 && b < 100);
            below_a += u32::from(a < 5);
            below_b += u32::from(b < 5);
            below_both += u32::from(a < 5 && b < 5);
        }
        // 5% of 10,000 is 500: between 3% and 7% for each version, and almost never both (expected 0.25%).
        assert!((300..=700).contains(&below_a), "{below_a}");
        assert!((300..=700).contains(&below_b), "{below_b}");
        assert!(below_both < 100, "{below_both}");
    }

    #[test]
    fn bucket_boundaries_are_exact() {
        // A bucket is offered when it is below the percentage: 0% offers nobody, 100% everybody.
        let f = |bucket, percent| Facts {
            withdrawn: false,
            percent,
            urgent: false,
            beta: false,
            manual: false,
            manual_choice: false,
            bucket,
        };
        assert_eq!(decide(&f(0, 0)), Decision::Paused);
        assert_eq!(decide(&f(99, 100)), Decision::Offer);
        assert_eq!(decide(&f(0, 100)), Decision::Offer);
        assert_eq!(decide(&f(4, 5)), Decision::Offer);
        assert_eq!(decide(&f(5, 5)), Decision::Wait);
        assert_eq!(decide(&f(0, 1)), Decision::Offer);
        assert_eq!(decide(&f(1, 1)), Decision::Wait);
    }

    /// The table of design D4: hand-written rows driving the production `decide`, then the rules that must hold for
    /// every combination of the facts.
    #[test]
    fn eligibility_table() {
        use Decision::*;
        // (withdrawn, percent, urgent, beta, manual, manual_choice, bucket) -> decision
        #[rustfmt::skip]
        let rows: &[((bool, u8, bool, bool, bool, bool, u8), Decision)] = &[
            // 1: withdrawn beats everything.
            ((true,  100, true,  true,  true,  true,  0),  Withdrawn),
            ((true,  0,   false, false, false, false, 99), Withdrawn),
            // 2: a pause beats urgent, beta, a manual check and an earlier manual choice.
            ((false, 0,   true,  false, false, false, 0),  Paused),
            ((false, 0,   false, true,  false, false, 0),  Paused),
            ((false, 0,   false, false, true,  false, 0),  Paused),
            ((false, 0,   false, false, false, true,  0),  Paused),
            // 3: those who skip the ramp are offered it.
            ((false, 5,   true,  false, false, false, 99), Offer),
            ((false, 5,   false, true,  false, false, 99), Offer),
            ((false, 5,   false, false, true,  false, 99), Offer),
            ((false, 5,   false, false, false, true,  99), Offer),
            // 4: the bucket, exactly at the edge.
            ((false, 5,   false, false, false, false, 4),  Offer),
            ((false, 5,   false, false, false, false, 5),  Wait),
            ((false, 100, false, false, false, false, 99), Offer),
            ((false, 1,   false, false, false, false, 0),  Offer),
            ((false, 1,   false, false, false, false, 1),  Wait),
            // 5: otherwise wait.
            ((false, 25,  false, false, false, false, 60), Wait),
        ];
        for ((withdrawn, percent, urgent, beta, manual, manual_choice, bucket), want) in rows {
            let got = decide(&Facts {
                withdrawn: *withdrawn,
                percent: *percent,
                urgent: *urgent,
                beta: *beta,
                manual: *manual,
                manual_choice: *manual_choice,
                bucket: *bucket,
            });
            assert_eq!(
                got,
                *want,
                "{:?}",
                (
                    withdrawn,
                    percent,
                    urgent,
                    beta,
                    manual,
                    manual_choice,
                    bucket
                )
            );
        }
        // Properties over every combination: nothing is offered that a withdrawal or a pause forbids, and
        // 100% offers everyone who is not withdrawn.
        for bits in 0u32..(1 << 6) {
            for percent in [0u8, 1, 5, 99, 100] {
                for bucket in [0u8, 4, 5, 99] {
                    let f = Facts {
                        withdrawn: bits & 1 != 0,
                        percent,
                        urgent: bits & 2 != 0,
                        beta: bits & 4 != 0,
                        manual: bits & 8 != 0,
                        manual_choice: bits & 16 != 0,
                        bucket,
                    };
                    let got = decide(&f);
                    if f.withdrawn {
                        assert_eq!(got, Withdrawn, "{f:?}");
                    } else if percent == 0 {
                        assert_eq!(got, Paused, "{f:?}");
                    } else {
                        assert!(matches!(got, Offer | Wait), "{f:?}");
                        if percent == 100 {
                            assert_eq!(got, Offer, "{f:?}");
                        }
                        // Skipping the ramp only ever adds offers.
                        let plain = Facts {
                            urgent: false,
                            beta: false,
                            manual: false,
                            manual_choice: false,
                            ..f
                        };
                        if decide(&plain) == Offer {
                            assert_eq!(got, Offer, "{f:?}");
                        }
                    }
                }
            }
        }
    }
}

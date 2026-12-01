//! Staged rollout tooling (ADR-0131, spec `release-packaging`): `packaging/rollout.toml`, re-signing a published
//! manifest with a changed rollout (`cargo xtask update-manifest resign`), and `cargo xtask rollout-status`.
//!
//! Nothing here reads the update key. `resign` writes the exact text of the new manifest, which
//! `packaging/sign-update-manifest.sh` signs in the one job that holds the key (ADR-0132); the check that only
//! `rollout`, `revision` and `withdrawn` changed is `packaging/check-resign.py`, run by the job that publishes.

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::Deserialize;

use ps_update::manifest::{MAX_WITHDRAWN, Manifest, Rollout, Step};
use ps_update::rollout::{format_rfc3339, parse_rfc3339};

/// The repository's rollout file, relative to the workspace root.
pub const FILE: &str = "packaging/rollout.toml";

/// Most versions the file may name as withdrawn.
const MAX_FILE_WITHDRAWN: usize = 16;

/// How a release is published (`publish` in the file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publish {
    /// As the latest release: every installation can see it.
    Stable,
    /// Dark: a GitHub pre-release whose manifest is also copied to the `beta-channel` pointer.
    Beta,
}

/// `packaging/rollout.toml`, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub publish: Publish,
    /// Every copy at once.
    pub urgent: bool,
    pub steps: Vec<Step>,
    pub withdrawn: Vec<String>,
}

impl Config {
    /// One 100% step, nothing withdrawn: what a manifest without a schedule means (tests).
    #[cfg(test)]
    pub fn immediate() -> Self {
        Self {
            publish: Publish::Stable,
            urgent: false,
            steps: vec![Step {
                after_hours: 0,
                percent: 100,
            }],
            withdrawn: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    publish: String,
    #[serde(default)]
    urgent: bool,
    steps: Vec<(i64, i64)>,
    #[serde(default)]
    withdrawn: Vec<String>,
}

/// Parse and validate the text of `packaging/rollout.toml`. Every error names the file and the rule.
pub fn parse(text: &str) -> Result<Config> {
    let raw: Raw = toml::from_str(text).context(FILE)?;
    let publish = match raw.publish.as_str() {
        "stable" => Publish::Stable,
        "beta" => Publish::Beta,
        other => bail!("{FILE}: publish must be \"stable\" or \"beta\", not {other:?}"),
    };
    let mut steps = Vec::new();
    for (hours, percent) in raw.steps {
        let after_hours = u32::try_from(hours).map_err(|_| {
            anyhow::anyhow!("{FILE}: a step's hours must be 0 or more, not {hours}")
        })?;
        let percent = u8::try_from(percent)
            .ok()
            .filter(|p| *p <= 100)
            .ok_or_else(|| anyhow::anyhow!("{FILE}: a percentage is above 100 ({percent})"))?;
        steps.push(Step {
            after_hours,
            percent,
        });
    }
    // The same rules the application applies to a manifest it reads.
    Rollout {
        start: "1970-01-01T00:00:00Z".into(),
        steps: steps.clone(),
    }
    .check()
    .map_err(|rule| anyhow::anyhow!("{FILE}: {rule}"))?;
    if raw.withdrawn.len() > MAX_FILE_WITHDRAWN {
        bail!("{FILE}: withdrawn lists at most {MAX_FILE_WITHDRAWN} versions");
    }
    for v in &raw.withdrawn {
        if semver::Version::parse(v).is_err() {
            bail!("{FILE}: withdrawn entry {v:?} is not a version");
        }
    }
    Ok(Config {
        publish,
        urgent: raw.urgent,
        steps,
        withdrawn: raw.withdrawn,
    })
}

/// Read `packaging/rollout.toml` under `root`.
pub fn load(root: &Path) -> Result<Config> {
    let path = root.join(FILE);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text)
}

/// What `update-manifest resign` does to a published manifest (design D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Action {
    /// A dark release goes stable: the schedule restarts now.
    Promote,
    /// 0% for everyone.
    Pause,
    /// The schedule restarts now.
    Resume,
    /// 100% now.
    Complete,
    /// The version named by `--withdraw` is added to the withdrawn list (the manifest is the fallback's).
    Withdraw,
}

/// Options of [`resign`].
#[derive(Clone)]
pub struct ResignOptions {
    pub action: Action,
    /// RFC 3339 `...Z`: when the re-signing happens.
    pub now: String,
    /// For promote and resume: the schedule to use instead of the manifest's own.
    pub steps: Option<Vec<Step>>,
    /// The schedule of `packaging/rollout.toml` in the tag the workflow runs from. Promote and resume use it when
    /// the manifest is paused (a single 0% step) and no `steps` are given, so that they never re-sign a pause.
    pub tag_steps: Option<Vec<Step>>,
    /// For withdraw: the bad version.
    pub withdraw: Option<String>,
}

/// Whether a schedule is a pause: one step at 0%.
pub fn is_pause(steps: &[Step]) -> bool {
    matches!(steps, [s] if s.percent == 0)
}

/// `hours:percent,hours:percent` as steps.
pub fn parse_steps(text: &str) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for part in text.split(',') {
        let (h, p) = part
            .trim()
            .split_once(':')
            .with_context(|| format!("step {part:?} is not <hours>:<percent>"))?;
        steps.push(Step {
            after_hours: h
                .trim()
                .parse()
                .with_context(|| format!("hours in {part:?}"))?,
            percent: p
                .trim()
                .parse()
                .with_context(|| format!("percent in {part:?}"))?,
        });
    }
    Rollout {
        start: "1970-01-01T00:00:00Z".into(),
        steps: steps.clone(),
    }
    .check()
    .map_err(|e| anyhow::anyhow!("--steps: {e}"))?;
    Ok(steps)
}

/// Verify the published envelope against `key_lines`, then change only `rollout`, `revision` (one higher) and
/// `withdrawn`. Everything else must already carry the key's signature, so this cannot be used to sign new
/// packages, notes or a new version.
pub fn resign(envelope: &[u8], key_lines: &[String], o: &ResignOptions) -> Result<Manifest> {
    let keys = key_lines
        .iter()
        .map(|k| {
            minisign_verify::PublicKey::from_base64(k)
                .map_err(|e| anyhow::anyhow!("public key {k}: {e}"))
        })
        .collect::<Result<Vec<_>>>()?;
    if keys.is_empty() {
        bail!("no public key to verify the published manifest with");
    }
    let mut m = ps_update::manifest::verify(envelope, &keys)
        .context("the published update manifest does not verify; nothing is re-signed")?;
    if parse_rfc3339(&o.now).is_none() {
        bail!("--now {:?} is not a time", o.now);
    }
    let single = |percent| {
        vec![Step {
            after_hours: 0,
            percent,
        }]
    };
    let own_steps = |m: &Manifest| {
        m.rollout
            .as_ref()
            .map_or_else(|| single(100), |r| r.steps.clone())
    };
    match o.action {
        Action::Promote | Action::Resume => {
            let steps = match o.steps.clone() {
                Some(steps) => steps,
                None => {
                    let own = own_steps(&m);
                    if !is_pause(&own) {
                        own
                    } else {
                        // Resuming or promoting a paused release must not re-sign the pause: use the tag's file.
                        match o.tag_steps.clone().filter(|t| !is_pause(t)) {
                            Some(tag) => tag,
                            None => bail!(
                                "the manifest is paused (one 0% step) and {FILE} gives no schedule to resume \
                                 with: pass --steps <hours>:<percent>,... (or use complete)"
                            ),
                        }
                    }
                }
            };
            m.rollout = Some(Rollout {
                start: o.now.clone(),
                steps,
            });
        }
        Action::Pause => {
            m.rollout = Some(Rollout {
                start: o.now.clone(),
                steps: single(0),
            });
        }
        Action::Complete => {
            m.rollout = Some(Rollout {
                start: o.now.clone(),
                steps: single(100),
            });
        }
        Action::Withdraw => {
            let bad = o
                .withdraw
                .as_deref()
                .context("withdraw needs the version to withdraw (--withdraw)")?;
            if semver::Version::parse(bad).is_err() {
                bail!("{bad:?} is not a version");
            }
            if bad == m.version {
                bail!(
                    "the manifest being re-signed is for {bad}: it must be the fallback, not the bad version"
                );
            }
            if !m.withdrawn.iter().any(|v| v == bad) {
                m.withdrawn.insert(0, bad.to_owned());
            }
            m.withdrawn.truncate(MAX_WITHDRAWN);
        }
    }
    m.revision += 1;
    Ok(m)
}

// ---- rollout-status -------------------------------------------------------------------------------------------

/// What `cargo xtask rollout-status` prints for a release: from the release's public description (GitHub's
/// `releases` API) and its manifest. Uses nothing from installations.
pub fn render_status(
    release: &serde_json::Value,
    envelope: &[u8],
    key_lines: &[String],
    now: i64,
) -> Result<String> {
    let keys = key_lines
        .iter()
        .map(|k| {
            minisign_verify::PublicKey::from_base64(k)
                .map_err(|e| anyhow::anyhow!("public key {k}: {e}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let m = ps_update::manifest::verify(envelope, &keys)
        .context("the release's manifest does not verify")?;
    let tag = release["tag_name"].as_str().unwrap_or("?");
    let kind = match (release["draft"].as_bool(), release["prerelease"].as_bool()) {
        (Some(true), _) => "draft",
        (_, Some(true)) => "pre-release (not the latest release)",
        _ => "published",
    };
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line(format!("PhotoSquirrel {} ({tag}, {kind})", m.version));
    line(format!(
        "manifest revision {}, urgent {}, released {}",
        m.revision, m.urgent, m.released
    ));
    match &m.rollout {
        None => line("rollout: none (every installation at once)".into()),
        Some(r) => {
            let start = r.start_secs().unwrap_or(0);
            let in_force = r.percent_at(now);
            line(format!("rollout from {}:", r.start));
            for s in &r.steps {
                let at = start + i64::from(s.after_hours) * 3_600;
                let marker = if at <= now { "reached" } else { "to come" };
                line(format!(
                    "  after {:>4} h  {:>3}%  ({}, {marker})",
                    s.after_hours,
                    s.percent,
                    format_rfc3339(at)
                ));
            }
            line(format!(
                "percentage in force at {}: {in_force}%{}",
                format_rfc3339(now),
                if in_force == 0 { " (paused)" } else { "" }
            ));
        }
    }
    if m.withdrawn.is_empty() {
        line("withdrawn versions: none".into());
    } else {
        line(format!("withdrawn versions: {}", m.withdrawn.join(", ")));
    }
    line("downloads (GitHub's public counts per asset; nothing comes from installations):".into());
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let count = |name: &str| -> Option<(u64, String)> {
        assets.iter().find(|a| a["name"] == name).map(|a| {
            (
                a["download_count"].as_u64().unwrap_or(0),
                a["updated_at"].as_str().unwrap_or("?").to_owned(),
            )
        })
    };
    match count("update-manifest.json") {
        Some((n, at)) => line(format!(
            "  {n:>7}  update-manifest.json (uploaded {at}; replacing an asset restarts its count)"
        )),
        None => line("  update-manifest.json is not an asset of this release".into()),
    }
    for (platform, kinds) in &m.packages {
        for (kind, p) in kinds {
            match count(&p.name) {
                Some((n, _)) => line(format!("  {n:>7}  {} ({platform} {kind})", p.name)),
                None => line(format!(
                    "  {:>7}  {} (not an asset of this release)",
                    "-", p.name
                )),
            }
        }
    }
    line("reading the counts:".into());
    for caveat in [
        "- the manifest's count rises by about one per scheduled check; its daily increase is roughly the number of installations that check",
        "- the macOS .app.tar.gz is fetched only by the updater: the cleanest sign that copies are taking the release",
        "- the AppImage and the Windows setup mix updater and browser downloads",
        "- payload downloads divided by daily checks should follow the schedule (about 5%, then 25%, then the rest)",
        "- resumed downloads, bots and mirrors inflate counts; installed versions before staged rollout take every release at once",
        "- GitHub's counts can lag by hours; this shows that a ramp is moving, not that the new version works",
    ] {
        line(caveat.into());
    }
    Ok(out)
}

/// `cargo xtask rollout-status`: the release `tag` (the latest release when none), through `gh api` and the
/// manifest's public download address. `release_json` and `manifest` read recorded files instead (tests, offline).
pub fn status(
    root: &Path,
    tag: Option<&str>,
    release_json: Option<&Path>,
    manifest: Option<&Path>,
    now: Option<&str>,
) -> Result<()> {
    let release: serde_json::Value = match release_json {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => {
            let path = match tag {
                Some(t) => format!("repos/szehnder/photosquirrel2/releases/tags/{t}"),
                None => "repos/szehnder/photosquirrel2/releases/latest".to_owned(),
            };
            let out = std::process::Command::new("gh")
                .args(["api", &path])
                .output()
                .context("running `gh api` (is the GitHub CLI installed and logged in?)")?;
            if !out.status.success() {
                bail!("gh api {path}: {}", String::from_utf8_lossy(&out.stderr));
            }
            serde_json::from_slice(&out.stdout)?
        }
    };
    let envelope = match manifest {
        Some(p) => std::fs::read(p)?,
        None => {
            let url = release["assets"]
                .as_array()
                .and_then(|a| a.iter().find(|a| a["name"] == "update-manifest.json"))
                .and_then(|a| a["browser_download_url"].as_str())
                .context("the release has no update-manifest.json asset")?
                .to_owned();
            ureq::get(&url)
                .call()
                .with_context(|| format!("downloading {url}"))?
                .into_body()
                .with_config()
                .limit(ps_update::manifest::MAX_MANIFEST_BYTES)
                .read_to_vec()
                .with_context(|| format!("reading {url}"))?
        }
    };
    let key_lines = public_keys(root)?;
    let at = match now {
        Some(t) => parse_rfc3339(t).with_context(|| format!("--now {t:?} is not a time"))?,
        None => ps_update::now_secs(),
    };
    print!("{}", render_status(&release, &envelope, &key_lines, at)?);
    Ok(())
}

/// The base64 key lines of `packaging/update-key.pub` and `update-key-next.pub` (a slot reading `none` is skipped).
pub fn public_keys(root: &Path) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for f in ["packaging/update-key.pub", "packaging/update-key-next.pub"] {
        let text = std::fs::read_to_string(root.join(f)).with_context(|| format!("reading {f}"))?;
        lines.extend(ps_update::keys::key_line(&text).map(str::to_owned));
    }
    if lines.is_empty() {
        bail!("no public update key in packaging/");
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_FILE: &str = "publish = \"stable\"\nurgent = false\nsteps = [[0, 5], [48, 25], [120, 100]]\nwithdrawn = []\n";

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .to_path_buf()
    }

    #[test]
    fn the_repository_file_is_the_owners_default_schedule() {
        let c = load(&root()).expect("packaging/rollout.toml");
        assert_eq!(c.publish, Publish::Stable);
        assert!(!c.urgent && c.withdrawn.is_empty());
        let steps: Vec<(u32, u8)> = c.steps.iter().map(|s| (s.after_hours, s.percent)).collect();
        assert_eq!(steps, [(0, 5), (48, 25), (120, 100)]);
    }

    #[test]
    fn scenario_release_packaging_invalid_schedule_fails_generation() {
        assert!(parse(DEFAULT_FILE).is_ok());
        let bad: [(&str, &str); 7] = [
            ("a percentage above 100", "steps = [[0, 5], [48, 140]]"),
            (
                "steps out of time order",
                "steps = [[0, 5], [48, 25], [24, 50]]",
            ),
            ("a falling percentage", "steps = [[0, 50], [48, 25]]"),
            ("no step at hour 0", "steps = [[1, 5], [48, 25]]"),
            ("no step at all", "steps = []"),
            (
                "more than eight steps",
                "steps = [[0,1],[1,2],[2,3],[3,4],[4,5],[5,6],[6,7],[7,8],[8,9]]",
            ),
            ("a negative hour", "steps = [[-1, 5]]"),
        ];
        for (what, steps) in bad {
            let text = format!("publish = \"stable\"\n{steps}\n");
            let e = parse(&text).expect_err(what).to_string();
            assert!(e.contains(FILE), "{what}: the error names the file: {e}");
        }
        assert!(parse("publish = \"dark\"\nsteps = [[0, 100]]").is_err());
        assert!(parse("publish = \"stable\"\nsteps = [[0, 100]]\nwithdrawn = [\"x\"]").is_err());
        assert!(parse("publish = \"stable\"\nsteps = [[0, 100]]\nsurprise = 1").is_err());
        // The generation command writes no manifest when the file is invalid.
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("packaging")).unwrap();
        std::fs::write(
            tmp.path().join(FILE),
            "publish = \"stable\"\nsteps = [[0, 5], [48, 140]]\n",
        )
        .unwrap();
        let e = load(tmp.path()).unwrap_err().to_string();
        assert!(e.contains(FILE) && e.contains("above 100"), "{e}");
    }

    #[test]
    fn scenario_release_packaging_status_from_recorded_release_data() {
        // A recorded `gh api` description of v0.6.0 (public data), and a manifest for it signed by a throwaway key
        // that carries a revision and the owner's default schedule.
        let release: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root().join("xtask/tests/data/release-v0.6.0.json")).unwrap(),
        )
        .unwrap();
        let version = "0.6.0";
        let mut packages = std::collections::BTreeMap::new();
        for (platform, kind, name) in crate::update_manifest::packages(version) {
            packages
                .entry(platform.to_owned())
                .or_insert_with(std::collections::BTreeMap::new)
                .insert(
                    kind.to_owned(),
                    ps_update::manifest::Package {
                        url: format!("{}v{version}/{name}", ps_update::build::DOWNLOAD_PREFIX),
                        size: 1,
                        sha256: "0".repeat(64),
                        name,
                    },
                );
        }
        let start = parse_rfc3339("2026-11-28T13:25:00Z").unwrap();
        let manifest = Manifest {
            product: "PhotoSquirrel".into(),
            version: version.into(),
            released: "2026-11-28T13:25:00Z".into(),
            urgent: false,
            revision: 3,
            rollout: Some(Rollout {
                start: "2026-11-28T13:25:00Z".into(),
                steps: parse_steps("0:5,48:25,120:100").unwrap(),
            }),
            withdrawn: vec!["0.5.9".into()],
            notes: "What's new.".into(),
            notes_url: format!("{}v{version}", ps_update::build::RELEASE_PAGE_PREFIX),
            packages,
        };
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let envelope = crate::update_manifest::sign(&manifest, &kp.sk).unwrap();
        let keys = vec![kp.pk.to_base64()];
        let text = render_status(&release, envelope.as_bytes(), &keys, start + 50 * 3_600).unwrap();
        assert!(
            text.contains("PhotoSquirrel 0.6.0 (v0.6.0, published)"),
            "{text}"
        );
        assert!(text.contains("manifest revision 3"), "{text}");
        for step in [
            "after    0 h    5%",
            "after   48 h   25%",
            "after  120 h  100%",
        ] {
            assert!(text.contains(step), "{step}: {text}");
        }
        assert!(text.contains("(2026-11-30T13:25:00Z, reached)"), "{text}");
        assert!(text.contains("(2026-12-03T13:25:00Z, to come)"), "{text}");
        assert!(
            text.contains("percentage in force at 2026-11-30T15:25:00Z: 25%"),
            "{text}"
        );
        assert!(text.contains("withdrawn versions: 0.5.9"), "{text}");
        // The download count of the manifest and of each of the eight packages, as recorded.
        let assets = release["assets"].as_array().unwrap();
        let count = |name: &str| {
            assets.iter().find(|a| a["name"] == name).unwrap()["download_count"]
                .as_u64()
                .unwrap()
        };
        assert!(
            text.contains(&format!(
                "{:>7}  update-manifest.json",
                count("update-manifest.json")
            )),
            "{text}"
        );
        let all = crate::update_manifest::packages(version);
        assert_eq!(all.len(), 8);
        for (_, _, name) in all {
            assert!(
                text.contains(&format!("{:>7}  {name}", count(&name))),
                "{name}: {text}"
            );
        }
        // The caveats are printed, and nothing in it comes from an installation.
        assert!(
            text.contains("replacing an asset restarts its count"),
            "{text}"
        );
        assert!(text.contains("nothing comes from installations"), "{text}");
        // A paused rollout says so; a manifest that does not verify is refused.
        let paused = Manifest {
            rollout: Some(Rollout {
                start: "2026-11-30T00:00:00Z".into(),
                steps: vec![Step {
                    after_hours: 0,
                    percent: 0,
                }],
            }),
            ..manifest.clone()
        };
        let envelope = crate::update_manifest::sign(&paused, &kp.sk).unwrap();
        let text = render_status(&release, envelope.as_bytes(), &keys, start + 50 * 3_600).unwrap();
        assert!(text.contains(": 0% (paused)"), "{text}");
        let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        assert!(
            render_status(
                &release,
                envelope.as_bytes(),
                &[other.pk.to_base64()],
                start
            )
            .is_err()
        );
    }

    #[test]
    fn steps_parse_from_the_command_line() {
        let s = parse_steps("0:5, 48:25,120:100").unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!((s[1].after_hours, s[1].percent), (48, 25));
        assert!(parse_steps("0:5,48").is_err());
        assert!(parse_steps("1:5").is_err());
        assert!(parse_steps("0:200").is_err());
    }
}

//! `cargo xtask update-manifest`: write a release's update manifest, or check a signed one (ADR-0125, ADR-0132,
//! spec `release-packaging` "Signed update manifest").
//!
//! The manifest lists the eight packages of a release (name, size, SHA-256, download URL under the tag), the
//! version, the release time, the notes ("What's new in <version>" from `packaging/release-notes.md`) and the
//! release page. xtask writes its exact text; `packaging/sign-update-manifest.sh` signs it with the stock
//! `minisign` in a job that compiles nothing, so xtask never sees the release key. For local trials xtask can
//! sign with a throwaway key whose public half is written out for the check.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::package::{self, Kind, Os};
use crate::rollout;
use ps_update::build::{DOWNLOAD_PREFIX, RELEASE_PAGE_PREFIX};
use ps_update::manifest::{Envelope, FORMAT, MAX_NOTES_CHARS, Manifest, Package};

pub const FILE: &str = "update-manifest.json";

/// `(platform, kind, artifact name)` of every package of `version`.
pub fn packages(version: &str) -> Vec<(&'static str, &'static str, String)> {
    let a = |os, arch, kind| package::artifact_name(version, os, arch, kind);
    vec![
        (
            "linux-x86_64",
            "appimage",
            a(Os::Linux, "x86_64", Kind::AppImage),
        ),
        ("linux-x86_64", "deb", a(Os::Linux, "x86_64", Kind::Deb)),
        (
            "linux-x86_64",
            "tar.gz",
            a(Os::Linux, "x86_64", Kind::TarGz),
        ),
        (
            "macos-universal",
            "dmg",
            a(Os::Macos, "universal", Kind::Dmg),
        ),
        (
            "macos-universal",
            "tar.gz",
            a(Os::Macos, "universal", Kind::TarGz),
        ),
        (
            "macos-universal",
            "app.tar.gz",
            package::app_archive_name(version),
        ),
        (
            "windows-x86_64",
            "setup",
            a(Os::Windows, "x86_64", Kind::Setup),
        ),
        ("windows-x86_64", "zip", a(Os::Windows, "x86_64", Kind::Zip)),
    ]
}

/// The "What's new in <version>" section of the release notes, without its heading.
pub fn notes(release_notes: &str, version: &str) -> Result<String> {
    // A release candidate (`0.4.0-rc.1`) uses its own section if there is one, else the release's (`0.4.0`), so
    // every candidate and the release share one section.
    let base = version.split_once('-').map(|(b, _)| b);
    let found = std::iter::once(version)
        .chain(base)
        .map(|v| format!("### What's new in {v}"))
        .find_map(|h| {
            let at = release_notes.lines().position(|l| l.trim() == h)?;
            Some((h, at))
        });
    let (heading, start) = found.with_context(|| {
        format!("the release notes have no \"### What's new in {version}\" section")
    })?;
    let body: Vec<&str> = release_notes
        .lines()
        .skip(start + 1)
        .take_while(|l| !l.starts_with("## ") && !l.starts_with("### "))
        .collect();
    let text = body.join("\n").trim().to_owned();
    if text.is_empty() {
        bail!("the \"{heading}\" section is empty");
    }
    Ok(fit(&text))
}

/// The notes as they are when they fit in [`MAX_NOTES_CHARS`]; otherwise cut before the first top-level bullet
/// that does not fit, with a pointer to the release page (which has them whole).
pub fn fit(text: &str) -> String {
    const MORE: &str = "\n\n…and more: see the release page.";
    if text.chars().count() <= MAX_NOTES_CHARS {
        return text.to_owned();
    }
    let budget = MAX_NOTES_CHARS - MORE.chars().count();
    let mut kept = String::new();
    let mut item = String::new();
    for line in text.lines() {
        if line.starts_with("- ") && !item.is_empty() {
            if kept.chars().count() + item.chars().count() > budget {
                item.clear();
                break;
            }
            kept.push_str(&item);
            item.clear();
        }
        item.push_str(line);
        item.push('\n');
    }
    if kept.chars().count() + item.chars().count() <= budget {
        kept.push_str(&item);
    }
    if kept.trim().is_empty() {
        // One bullet longer than the budget: cut it at a character boundary.
        kept = text.chars().take(budget).collect();
    }
    format!("{}{MORE}", kept.trim_end())
}

fn sha256_hex(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// The manifest of the packages in `dir`; every one of them must be there. It carries revision 0, the schedule,
/// the urgent flag and the withdrawn versions of `packaging/rollout.toml`, the rollout starting at `released`
/// (ADR-0131).
pub fn manifest(
    dir: &Path,
    version: &str,
    notes: String,
    released: String,
    config: &rollout::Config,
) -> Result<Manifest> {
    let mut table: BTreeMap<String, BTreeMap<String, Package>> = BTreeMap::new();
    let mut missing = Vec::new();
    for (platform, kind, name) in packages(version) {
        let path = dir.join(&name);
        if !path.is_file() {
            missing.push(name);
            continue;
        }
        table.entry(platform.to_owned()).or_default().insert(
            kind.to_owned(),
            Package {
                url: format!("{DOWNLOAD_PREFIX}v{version}/{name}"),
                size: fs::metadata(&path)?.len(),
                sha256: sha256_hex(&path)?,
                name,
            },
        );
    }
    if !missing.is_empty() {
        bail!(
            "packages missing from {}: {}",
            dir.display(),
            missing.join(", ")
        );
    }
    Ok(Manifest {
        product: "PhotoSquirrel".into(),
        version: version.to_owned(),
        urgent: config.urgent,
        revision: 0,
        rollout: Some(ps_update::manifest::Rollout {
            start: released.clone(),
            steps: config.steps.clone(),
        }),
        withdrawn: config.withdrawn.clone(),
        released,
        notes,
        notes_url: format!("{RELEASE_PAGE_PREFIX}v{version}"),
        packages: table,
    })
}

/// The envelope of `manifest`, signed with `sk`.
pub fn sign(manifest: &Manifest, sk: &minisign::SecretKey) -> Result<String> {
    let text = text(manifest)?;
    let comment = Manifest::trusted_comment(&manifest.version);
    let signature = minisign::sign(
        None,
        sk,
        text.as_bytes(),
        Some(&comment),
        Some("PhotoSquirrel update manifest"),
    )
    .context("signing the update manifest")?
    .into_string();
    Ok(serde_json::to_string_pretty(&Envelope {
        format: FORMAT,
        manifest: text,
        signature,
    })?)
}

/// Check an envelope against public key lines and the packages beside it.
pub fn check(
    dir: &Path,
    version: &str,
    envelope: &[u8],
    public_keys: &[String],
) -> Result<Manifest> {
    let keys = public_keys
        .iter()
        .map(|k| {
            minisign_verify::PublicKey::from_base64(k)
                .map_err(|e| anyhow::anyhow!("public key {k}: {e}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let m = ps_update::manifest::verify(envelope, &keys).context("the update manifest")?;
    if m.version != version {
        bail!("the manifest is for {}, not {version}", m.version);
    }
    for (platform, kind, name) in packages(version) {
        let p = m
            .package(platform, kind)
            .with_context(|| format!("the manifest lists no {platform} {kind}"))?;
        if p.name != name {
            bail!("{platform} {kind} is {}, expected {name}", p.name);
        }
        let path = dir.join(&name);
        let (size, sum) = (fs::metadata(&path)?.len(), sha256_hex(&path)?);
        if p.size != size || p.sha256 != sum {
            bail!("{name} does not match the manifest (size or SHA-256 differs)");
        }
    }
    Ok(m)
}

/// Now, as RFC 3339 UTC (`2026-11-09T12:00:00Z`).
pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// The manifest's exact text: what `packaging/sign-update-manifest.sh` signs and the app verifies.
pub fn text(manifest: &Manifest) -> Result<String> {
    Ok(serde_json::to_string_pretty(manifest)?)
}

/// The `update-manifest` command. With `unsigned_out`, write the manifest's text for the packages (the release
/// workflow signs it with the stock `minisign` tool in a job that compiles nothing: xtask never sees the release
/// key). With `throwaway_key`, write an envelope signed by a key made for this run (local trials). With
/// `check_keys`, check the envelope beside the packages.
pub fn run(
    root: &Path,
    packages_dir: &Path,
    tag: &str,
    unsigned_out: Option<&Path>,
    throwaway_key: Option<&Path>,
    check_keys: &[PathBuf],
) -> Result<()> {
    let version = tag
        .strip_prefix('v')
        .with_context(|| format!("{tag} is not a v<version> tag"))?;
    package::check_tag(tag, &package::workspace_version(root)?)?;
    let path = packages_dir.join(FILE);
    if unsigned_out.is_some() || throwaway_key.is_some() {
        let notes = notes(
            &fs::read_to_string(root.join("packaging/release-notes.md"))?,
            version,
        )?;
        let config = rollout::load(root)?;
        let m = manifest(packages_dir, version, notes, now_rfc3339(), &config)?;
        if let Some(out) = unsigned_out {
            fs::write(out, text(&m)?)?;
            eprintln!(
                "wrote the manifest text {} for {version} ({} packages), to be signed",
                out.display(),
                packages(version).len()
            );
        }
        if let Some(public_out) = throwaway_key {
            let kp = minisign::KeyPair::generate_unencrypted_keypair()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            fs::write(public_out, format!("{}\n", kp.pk.to_base64()))?;
            fs::write(&path, sign(&m, &kp.sk)?)?;
            eprintln!(
                "wrote {} signed with a throwaway key ({})",
                path.display(),
                public_out.display()
            );
        }
    }
    if !check_keys.is_empty() {
        let mut lines = Vec::new();
        for f in check_keys {
            let text = fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?;
            lines.extend(ps_update::keys::key_line(&text).map(str::to_owned));
        }
        if lines.is_empty() {
            bail!("no public key to check the manifest with");
        }
        check(packages_dir, version, &fs::read(&path)?, &lines)?;
        eprintln!("{} verifies and matches the packages", path.display());
    }
    Ok(())
}

/// `update-manifest resign`: read a published envelope, verify it against the repository's public update keys,
/// and write the text of its re-signed manifest (only `rollout`, `revision` and `withdrawn` changed).
pub fn resign(
    root: &Path,
    input: &Path,
    out: &Path,
    options: &rollout::ResignOptions,
) -> Result<()> {
    let keys = rollout::public_keys(root)?;
    let envelope = fs::read(input).with_context(|| format!("reading {}", input.display()))?;
    // The tag's schedule is what a paused release resumes with (H1); a missing or invalid file only matters then.
    let mut options = options.clone();
    options.tag_steps = rollout::load(root).ok().map(|c| c.steps);
    let m = rollout::resign(&envelope, &keys, &options)?;
    fs::write(out, text(&m)?)?;
    eprintln!(
        "wrote the manifest text {} for {}: revision {} ({:?}), to be signed",
        out.display(),
        m.version,
        m.revision,
        options.action
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_packages(dir: &Path, version: &str) {
        for (_, _, name) in packages(version) {
            fs::write(dir.join(&name), format!("contents of {name}")).unwrap();
        }
    }

    #[test]
    fn scenario_release_packaging_manifest_matches_the_packages() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fake_packages(dir, "0.4.0");
        let m = manifest(
            dir,
            "0.4.0",
            "What's new.".into(),
            now_rfc3339(),
            &rollout::Config::immediate(),
        )
        .unwrap();
        assert_eq!(m.packages.values().map(BTreeMap::len).sum::<usize>(), 8);
        for kinds in m.packages.values() {
            for p in kinds.values() {
                assert!(
                    p.url.starts_with(&format!("{DOWNLOAD_PREFIX}v0.4.0/")),
                    "{}",
                    p.url
                );
            }
        }
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let env = sign(&m, &kp.sk).unwrap();
        let key = vec![kp.pk.to_base64()];
        check(dir, "0.4.0", env.as_bytes(), &key).expect("verifies with the public key");
        // Another key does not verify it.
        let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        assert!(check(dir, "0.4.0", env.as_bytes(), &[other.pk.to_base64()]).is_err());
        // A changed package fails, naming it.
        let changed = package::artifact_name("0.4.0", Os::Windows, "x86_64", Kind::Setup);
        fs::write(dir.join(&changed), "tampered").unwrap();
        let e = check(dir, "0.4.0", env.as_bytes(), &key)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&changed), "{e}");
        // A changed address fails the signature.
        let tampered = env.replace("/releases/download/v0.4.0/", "/releases/download/v0.4.9/");
        assert!(check(dir, "0.4.0", tampered.as_bytes(), &key).is_err());
        // A missing package fails generation.
        fs::remove_file(dir.join(&changed)).unwrap();
        let e = manifest(
            dir,
            "0.4.0",
            "x".into(),
            now_rfc3339(),
            &rollout::Config::immediate(),
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains(&changed), "{e}");
    }

    #[test]
    fn scenario_release_packaging_notes_taken_from_the_release_notes() {
        let text = "intro\n\n### What's new in 0.4.0\n\n- **Updates.** They install themselves.\n\n### Requirements\n\n- x\n";
        assert_eq!(
            notes(text, "0.4.0").unwrap(),
            "- **Updates.** They install themselves."
        );
        assert!(
            notes(text, "0.4.1")
                .unwrap_err()
                .to_string()
                .contains("What's new in 0.4.1")
        );
        let bullet = format!("- {}\n  continued\n", "x".repeat(1_500));
        let long = format!("### What's new in 0.4.0\n\n{}", bullet.repeat(4));
        let cut = notes(&long, "0.4.0").unwrap();
        assert!(cut.chars().count() <= MAX_NOTES_CHARS, "{}", cut.len());
        assert_eq!(cut.matches("- x").count(), 2, "two whole bullets");
        assert!(cut.ends_with("…and more: see the release page."));
        // A release candidate takes the release's section when it has none of its own.
        assert_eq!(
            notes(text, "0.4.0-rc.2").unwrap(),
            "- **Updates.** They install themselves."
        );
        let own = format!("{text}\n### What's new in 0.4.0-rc.2\n\n- Only in rc.2.\n");
        assert_eq!(notes(&own, "0.4.0-rc.2").unwrap(), "- Only in rc.2.");
        assert!(notes(text, "0.5.0-rc.1").is_err());
        let huge = format!("### What's new in 0.4.0\n\n- {}\n", "y".repeat(9_000));
        assert!(notes(&huge, "0.4.0").unwrap().chars().count() <= MAX_NOTES_CHARS);
        // The repository's template has the section of the workspace version.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let version = package::workspace_version(root).unwrap();
        let template = fs::read_to_string(root.join("packaging/release-notes.md")).unwrap();
        notes(&template, &version).expect("the release notes have this version's section");
    }

    /// A manifest of 0.4.0 signed with a throwaway key: its envelope and the key's public line.
    fn published(config: &rollout::Config) -> (String, Vec<String>, Manifest) {
        let tmp = tempfile::tempdir().unwrap();
        fake_packages(tmp.path(), "0.4.0");
        let m = manifest(
            tmp.path(),
            "0.4.0",
            "What's new.".into(),
            now_rfc3339(),
            config,
        )
        .unwrap();
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        (sign(&m, &kp.sk).unwrap(), vec![kp.pk.to_base64()], m)
    }

    #[test]
    fn scenario_release_packaging_manifest_carries_the_schedule() {
        let config = rollout::parse(
            "publish = \"stable\"\nurgent = false\nsteps = [[0, 5], [48, 25], [120, 100]]\nwithdrawn = [\"0.3.9\"]\n",
        )
        .unwrap();
        let (envelope, keys, m) = published(&config);
        // The signed manifest, read back as the application reads it.
        let keys: Vec<_> = keys
            .iter()
            .map(|k| minisign_verify::PublicKey::from_base64(k).unwrap())
            .collect();
        let read = ps_update::manifest::verify(envelope.as_bytes(), &keys).unwrap();
        assert_eq!(read, m);
        assert_eq!(read.revision, 0);
        assert!(!read.urgent);
        assert_eq!(read.withdrawn, vec!["0.3.9".to_owned()]);
        let r = read.rollout.expect("a rollout");
        assert_eq!(
            r.start, read.released,
            "the rollout starts at the release time"
        );
        let steps: Vec<(u32, u8)> = r.steps.iter().map(|s| (s.after_hours, s.percent)).collect();
        assert_eq!(steps, [(0, 5), (48, 25), (120, 100)]);
        // The envelope format and the signed comment are what versions before rollouts expect.
        let env: Envelope = serde_json::from_str(&envelope).unwrap();
        assert_eq!(env.format, 1);
        assert!(env.signature.contains("photosquirrel-update 0.4.0"));
        // A fresh release leaves revision and withdrawn out of the text when they are default, and urgent can be set.
        let (_, _, plain) = published(&rollout::Config::immediate());
        let text = text(&plain).unwrap();
        assert!(
            !text.contains("\"revision\"") && !text.contains("\"withdrawn\""),
            "{text}"
        );
        let urgent =
            rollout::parse("publish = \"stable\"\nurgent = true\nsteps = [[0, 100]]\n").unwrap();
        assert!(published(&urgent).2.urgent);
    }

    fn resigned(action: rollout::Action, now: &str) -> (Manifest, Manifest, String) {
        let config = rollout::Config::immediate();
        let (envelope, keys, original) = published(&config);
        let opts = rollout::ResignOptions {
            action,
            now: now.into(),
            steps: None,
            tag_steps: None,
            withdraw: (action == rollout::Action::Withdraw).then(|| "0.4.1".to_owned()),
        };
        let m = rollout::resign(envelope.as_bytes(), &keys, &opts).unwrap();
        (original, m, envelope)
    }

    #[test]
    fn scenario_release_packaging_re_signed_manifest_keeps_the_release() {
        use rollout::Action::*;
        let now = "2027-03-01T08:00:00Z";
        for action in [Promote, Pause, Resume, Complete, Withdraw] {
            let (original, m, _) = resigned(action, now);
            // Everything but the three fields is what the key signed.
            let strip = |m: &Manifest| Manifest {
                revision: 0,
                rollout: None,
                withdrawn: Vec::new(),
                ..m.clone()
            };
            assert_eq!(strip(&m), strip(&original), "{action:?}");
            assert_eq!(m.version, original.version);
            assert_eq!(m.released, original.released);
            assert_eq!(m.notes, original.notes);
            assert_eq!(m.packages, original.packages);
            assert_eq!(m.revision, original.revision + 1, "{action:?}");
            let steps = |m: &Manifest| -> Vec<(u32, u8)> {
                m.rollout
                    .as_ref()
                    .unwrap()
                    .steps
                    .iter()
                    .map(|s| (s.after_hours, s.percent))
                    .collect()
            };
            match action {
                Promote | Resume => {
                    assert_eq!(m.rollout.as_ref().unwrap().start, now);
                    assert_eq!(steps(&m), steps(&original), "the manifest's own schedule");
                }
                Pause => {
                    assert_eq!(m.rollout.as_ref().unwrap().start, now);
                    assert_eq!(steps(&m), [(0, 0)]);
                }
                Complete => assert_eq!(steps(&m), [(0, 100)]),
                Withdraw => {
                    assert_eq!(m.withdrawn, vec!["0.4.1".to_owned()]);
                    assert_eq!(m.rollout, original.rollout, "the rollout is unchanged");
                }
            }
            // The text is what the signing script signs; signed by the key, it verifies and names the version.
            let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
            let env = sign(&m, &kp.sk).unwrap();
            let keys = [minisign_verify::PublicKey::from_base64(&kp.pk.to_base64()).unwrap()];
            assert_eq!(
                ps_update::manifest::verify(env.as_bytes(), &keys).unwrap(),
                m
            );
        }
        // A schedule can be given for promote and resume.
        let config = rollout::Config::immediate();
        let (envelope, keys, _) = published(&config);
        let opts = rollout::ResignOptions {
            action: Promote,
            now: now.into(),
            steps: Some(rollout::parse_steps("0:10,24:100").unwrap()),
            tag_steps: None,
            withdraw: None,
        };
        let m = rollout::resign(envelope.as_bytes(), &keys, &opts).unwrap();
        assert_eq!(m.rollout.unwrap().steps.len(), 2);
    }

    /// `packaging/check-resign.py <published> <re-signed>` as the publishing job runs it.
    fn check_resign(published: &str, new: &str) -> std::process::Output {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (
            tmp.path().join("published.json"),
            tmp.path().join("new.json"),
        );
        fs::write(&a, published).unwrap();
        fs::write(&b, new).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let python = ["python3", "python"]
            .into_iter()
            .find(|p| {
                std::process::Command::new(p)
                    .arg("--version")
                    .output()
                    .is_ok_and(|o| o.status.success())
            })
            .expect(
                "python is needed for packaging/check-resign.py (the release workflow uses it too)",
            );
        std::process::Command::new(python)
            .arg(root.join("packaging/check-resign.py"))
            .arg(&a)
            .arg(&b)
            .output()
            .unwrap()
    }

    #[test]
    fn scenario_release_packaging_altered_or_unsigned_manifest_refused() {
        use rollout::Action::*;
        let (envelope, keys, original) = published(&rollout::Config::immediate());
        let opts = |action| rollout::ResignOptions {
            action,
            now: "2027-03-01T08:00:00Z".into(),
            steps: None,
            tag_steps: None,
            withdraw: None,
        };
        // A manifest that does not verify is not re-signed: another key, or an edit after signing.
        let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let e = rollout::resign(envelope.as_bytes(), &[other.pk.to_base64()], &opts(Pause))
            .unwrap_err()
            .to_string();
        assert!(e.contains("does not verify"), "{e}");
        let edited = envelope.replace("/releases/download/v0.4.0/", "/releases/download/v0.4.9/");
        assert!(rollout::resign(edited.as_bytes(), &keys, &opts(Pause)).is_err());
        let unsigned = serde_json::json!({
            "format": 1,
            "manifest": text(&original).unwrap(),
            "signature": "",
        })
        .to_string();
        assert!(rollout::resign(unsigned.as_bytes(), &keys, &opts(Pause)).is_err());
        // Withdraw needs the version, and cannot name the manifest's own.
        assert!(rollout::resign(envelope.as_bytes(), &keys, &opts(Withdraw)).is_err());
        let own = rollout::ResignOptions {
            withdraw: Some("0.4.0".into()),
            ..opts(Withdraw)
        };
        assert!(rollout::resign(envelope.as_bytes(), &keys, &own).is_err());

        // The check the publishing job makes: the real re-signing passes...
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let good = rollout::resign(envelope.as_bytes(), &keys, &opts(Pause)).unwrap();
        let good_env = sign(&good, &kp.sk).unwrap();
        let out = check_resign(&envelope, &good_env);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // ...also when what is checked is the manifest text the signing job has before it signs (M1).
        let out = check_resign(&envelope, &text(&good).unwrap());
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut changed = good.clone();
        changed.notes = "changed".into();
        assert!(
            !check_resign(&envelope, &text(&changed).unwrap())
                .status
                .success()
        );
        // ...and a package's SHA-256 that differs, the same revision, a lower one, or another version do not.
        let mut tampered = good.clone();
        tampered
            .packages
            .values_mut()
            .next()
            .unwrap()
            .values_mut()
            .next()
            .unwrap()
            .sha256 = "0".repeat(64);
        let same_revision = Manifest {
            revision: original.revision,
            ..good.clone()
        };
        let skipped_revision = Manifest {
            revision: original.revision + 2,
            ..good.clone()
        };
        let other_version = Manifest {
            version: "0.4.1".into(),
            ..good.clone()
        };
        let undone = {
            // A withdrawal that is taken back: the original lists 0.3.9, the re-signed one does not.
            let mut o = original.clone();
            o.withdrawn = vec!["0.3.9".into()];
            (sign(&o, &kp.sk).unwrap(), sign(&good, &kp.sk).unwrap())
        };
        for (what, bad) in [
            ("a package's SHA-256", &tampered),
            ("the same revision", &same_revision),
            ("a revision two higher", &skipped_revision),
            ("another version", &other_version),
        ] {
            let out = check_resign(&envelope, &sign(bad, &kp.sk).unwrap());
            assert!(!out.status.success(), "{what} must be refused");
            assert!(
                !String::from_utf8_lossy(&out.stderr).trim().is_empty(),
                "{what}: the reason is named"
            );
        }
        assert!(!check_resign(&undone.0, &undone.1).status.success());
        // An envelope that is not format 1 is refused too.
        let format2 = good_env.replace("\"format\": 1", "\"format\": 2");
        assert!(!check_resign(&envelope, &format2).status.success());
    }

    /// H1 (gate review): resuming or promoting a paused release must not re-sign the pause.
    #[test]
    fn scenario_release_packaging_resuming_a_paused_release_restores_the_ramp() {
        use rollout::Action::*;
        let tmp = tempfile::tempdir().unwrap();
        fake_packages(tmp.path(), "0.4.0");
        let ramp = rollout::parse("publish = \"stable\"\nsteps = [[0, 5], [48, 25], [120, 100]]\n")
            .unwrap();
        let m = manifest(
            tmp.path(),
            "0.4.0",
            "What's new.".into(),
            now_rfc3339(),
            &ramp,
        )
        .unwrap();
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let keys = vec![kp.pk.to_base64()];
        let published = sign(&m, &kp.sk).unwrap();
        let opts = |action, steps: Option<&str>, tag: Option<&str>| rollout::ResignOptions {
            action,
            now: "2027-03-01T08:00:00Z".into(),
            steps: steps.map(|s| rollout::parse_steps(s).unwrap()),
            tag_steps: tag.map(|s| rollout::parse_steps(s).unwrap()),
            withdraw: None,
        };
        let steps = |m: &Manifest| -> Vec<(u32, u8)> {
            m.rollout
                .as_ref()
                .unwrap()
                .steps
                .iter()
                .map(|s| (s.after_hours, s.percent))
                .collect()
        };
        // Pause it, and sign the paused manifest as the workflow would have.
        let paused =
            rollout::resign(published.as_bytes(), &keys, &opts(Pause, None, None)).unwrap();
        assert_eq!(steps(&paused), [(0, 0)]);
        let paused_env = sign(&paused, &kp.sk).unwrap();
        let tag = Some("0:5,48:25,120:100");
        // Resume and promote restore the tag's ramp, restarted now, instead of the single 0% step.
        for action in [Resume, Promote] {
            let r =
                rollout::resign(paused_env.as_bytes(), &keys, &opts(action, None, tag)).unwrap();
            assert_eq!(steps(&r), [(0, 5), (48, 25), (120, 100)], "{action:?}");
            assert_eq!(r.rollout.as_ref().unwrap().start, "2027-03-01T08:00:00Z");
            assert_eq!(r.revision, paused.revision + 1);
        }
        // Explicit steps win.
        let r = rollout::resign(
            paused_env.as_bytes(),
            &keys,
            &opts(Resume, Some("0:10,24:100"), tag),
        )
        .unwrap();
        assert_eq!(steps(&r), [(0, 10), (24, 100)]);
        // Complete after a pause is 100% now.
        let r = rollout::resign(paused_env.as_bytes(), &keys, &opts(Complete, None, tag)).unwrap();
        assert_eq!(steps(&r), [(0, 100)]);
        // A manifest that is not paused keeps its own schedule when no steps are given.
        let r = rollout::resign(
            published.as_bytes(),
            &keys,
            &opts(Resume, None, Some("0:50,24:100")),
        )
        .unwrap();
        assert_eq!(steps(&r), [(0, 5), (48, 25), (120, 100)]);
        // Paused, and the tag's schedule is missing or is itself a pause: refused, never a re-signed pause.
        for bad in [None, Some("0:0")] {
            let e = rollout::resign(paused_env.as_bytes(), &keys, &opts(Resume, None, bad))
                .unwrap_err()
                .to_string();
            assert!(e.contains("paused") && e.contains("--steps"), "{e}");
        }
    }

    #[test]
    fn release_times_are_rfc3339() {
        let t = now_rfc3339();
        assert_eq!(t.len(), 20, "{t}");
        assert!(
            t.starts_with("20") && t.ends_with('Z') && t.as_bytes()[10] == b'T',
            "{t}"
        );
    }
}

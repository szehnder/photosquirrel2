//! A version without staged rollouts must read, verify and obey a manifest that has them (spec
//! `release-packaging` "Version without rollout support accepts the manifest", ADR-0131): the envelope format and
//! the signed comment are unchanged, and the new fields are ignored, so such a copy offers the release at once.
//!
//! `LegacyManifest` is a frozen copy of `ps_update::manifest` as released in 0.6.0, before `rollout`, `revision`
//! and `withdrawn`. It must never be updated to follow the real type: it stands for installed copies that cannot
//! be updated.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use minisign_verify::{PublicKey, Signature};
use ps_update::testing::{TestSigner, sample_manifest, with_rollout};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct LegacyEnvelope {
    format: u32,
    manifest: String,
    signature: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct LegacyManifest {
    product: String,
    version: String,
    released: String,
    #[serde(default)]
    urgent: bool,
    #[serde(default)]
    notes: String,
    notes_url: String,
    packages: BTreeMap<String, BTreeMap<String, LegacyPackage>>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct LegacyPackage {
    name: String,
    size: u64,
    sha256: String,
    url: String,
}

/// 0.6.0's `manifest::verify`, minus the package rules this test does not need.
fn legacy_verify(envelope: &[u8], keys: &[PublicKey]) -> Result<LegacyManifest, String> {
    let env: LegacyEnvelope = serde_json::from_slice(envelope).map_err(|e| e.to_string())?;
    if env.format != 1 {
        return Err(format!("format {} is not supported", env.format));
    }
    let sig = Signature::decode(&env.signature).map_err(|_| "bad signature".to_owned())?;
    if !keys
        .iter()
        .any(|k| k.verify(env.manifest.as_bytes(), &sig, false).is_ok())
    {
        return Err("bad signature".into());
    }
    let manifest: LegacyManifest =
        serde_json::from_str(&env.manifest).map_err(|e| e.to_string())?;
    if sig.trusted_comment() != format!("photosquirrel-update {}", manifest.version) {
        return Err("bad signed comment".into());
    }
    Ok(manifest)
}

#[test]
fn scenario_release_packaging_version_without_rollout_support_accepts_the_manifest() {
    let signer = TestSigner::test_key();
    let keys = [signer.public_key()];
    let mut m = with_rollout(
        sample_manifest("0.7.0", &[("linux-x86_64", "appimage", b"the package")]),
        1_800_000_000,
        &[(0, 5), (48, 25), (120, 100)],
    );
    m.urgent = true;
    m.revision = 3;
    m.withdrawn = vec!["0.6.9".into()];
    let envelope = signer.envelope(&m);
    // The text carries all three new fields...
    let text = serde_json::from_str::<serde_json::Value>(&envelope).unwrap()["manifest"]
        .as_str()
        .unwrap()
        .to_owned();
    for field in ["\"rollout\"", "\"revision\": 3", "\"withdrawn\""] {
        assert!(text.contains(field), "{field} in {text}");
    }
    // ...and the envelope is the same shape as before: format 1, and the signed comment names the version.
    let value: serde_json::Value = serde_json::from_str(&envelope).unwrap();
    let mut keys_of_envelope: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
    keys_of_envelope.sort();
    assert_eq!(keys_of_envelope, ["format", "manifest", "signature"]);
    assert_eq!(value["format"], 1);
    assert_eq!(ps_update::manifest::FORMAT, 1);
    // A copy of 0.6.0 verifies and reads it with the same version, packages and urgent flag.
    let legacy = legacy_verify(envelope.as_bytes(), &keys).expect("the old reader accepts it");
    assert_eq!(legacy.version, m.version);
    assert_eq!(legacy.urgent, m.urgent);
    assert_eq!(legacy.released, m.released);
    assert_eq!(legacy.packages.len(), m.packages.len());
    for (platform, kinds) in &m.packages {
        for (kind, p) in kinds {
            let old = &legacy.packages[platform][kind];
            assert_eq!(
                (
                    old.name.as_str(),
                    old.size,
                    old.sha256.as_str(),
                    old.url.as_str()
                ),
                (p.name.as_str(), p.size, p.sha256.as_str(), p.url.as_str())
            );
        }
    }
    // The current reader reads the same text, rollout fields included.
    let current = ps_update::manifest::verify(envelope.as_bytes(), &keys).unwrap();
    assert_eq!(current, m);
    // And the old reader still refuses what ADR-0125 says it refuses: another key.
    let other = TestSigner::generate().envelope(&m);
    assert!(legacy_verify(other.as_bytes(), &keys).is_err());
}

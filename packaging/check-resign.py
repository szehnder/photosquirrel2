#!/usr/bin/env python3
"""Check that a re-signed update manifest differs from the published one only where a rollout control may
change it (ADR-0131), before the job that has write permission replaces the release asset.

    packaging/check-resign.py <published update-manifest.json> <re-signed update-manifest.json or its text>

The signature itself is checked beside this with the stock `minisign` (the publishing job compiles nothing).
This script compares the two manifests' text:

- both envelopes are format 1 and name the same version;
- apart from `rollout`, `revision` and `withdrawn`, the two manifests are equal (packages, sizes, SHA-256,
  notes, release time, `urgent`);
- the revision is exactly one higher;
- no withdrawn version is taken back.

Exits 0 when all hold, 1 with the reason on stderr otherwise.
"""
import json
import sys

CHANGEABLE = ("rollout", "revision", "withdrawn")


def load(path, text_ok=False):
    """The manifest of an envelope; with text_ok, also a file holding the manifest text itself (what the signing
    job signs, before there is a signature)."""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if text_ok and "product" in doc and "manifest" not in doc:
        return doc
    if doc.get("format") != 1:
        raise SystemExit(f"{path}: the envelope format is {doc.get('format')!r}, not 1")
    try:
        return json.loads(doc["manifest"])
    except (KeyError, TypeError, ValueError) as e:
        raise SystemExit(f"{path}: the envelope holds no readable manifest ({e})")


def main(argv):
    if len(argv) != 3:
        raise SystemExit(__doc__)
    old, new = load(argv[1]), load(argv[2], text_ok=True)
    if old.get("version") != new.get("version"):
        raise SystemExit(f"the version changed: {old.get('version')} -> {new.get('version')}")
    for key in sorted((set(old) | set(new)) - set(CHANGEABLE)):
        if old.get(key) != new.get(key):
            raise SystemExit(f"{key} changed, and only {', '.join(CHANGEABLE)} may")
    before, after = old.get("revision", 0), new.get("revision", 0)
    if after != before + 1:
        raise SystemExit(f"the revision is {after}; it must be {before + 1} (one higher than the published {before})")
    undone = set(old.get("withdrawn", [])) - set(new.get("withdrawn", []))
    if undone:
        raise SystemExit(f"withdrawn versions taken back: {', '.join(sorted(undone))}")
    print(f"re-signed manifest for {new['version']}: revision {before} -> {after}; only {', '.join(CHANGEABLE)} differ")


if __name__ == "__main__":
    main(sys.argv)

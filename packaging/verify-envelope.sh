#!/usr/bin/env bash
# Verifies an update-manifest.json envelope (ADR-0125) with the stock `minisign` and stock Python, nothing compiled:
# the signature over the exact manifest text must verify against one of the repository's public key slots, and its
# trusted comment must name the manifest's version. Run from a checkout; the keys are read from this repository.
#
#   packaging/verify-envelope.sh <update-manifest.json>
set -euo pipefail
envelope=${1:?usage: verify-envelope.sh <update-manifest.json>}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
python=$(command -v python3 || command -v python)
version=$("$python" - "$envelope" "$work" <<'PY'
import json, sys
e = json.load(open(sys.argv[1], encoding="utf-8"))
if e.get("format") != 1:
    sys.exit(f"{sys.argv[1]}: envelope format {e.get('format')!r}, not 1")
with open(sys.argv[2] + "/m.json", "w", encoding="utf-8", newline="") as f:
    f.write(e["manifest"])
with open(sys.argv[2] + "/m.json.minisig", "w", encoding="utf-8", newline="") as f:
    f.write(e["signature"])
print(json.loads(e["manifest"])["version"])
PY
)
verified=""
for key in "$root/packaging/update-key.pub" "$root/packaging/update-key-next.pub"; do
  line=$(grep -v '^untrusted comment:' "$key" | grep -v '^none$' | head -n 1 || true)
  if [ -n "$line" ] && minisign -V -m "$work/m.json" -x "$work/m.json.minisig" -P "$line" >"$work/verify.txt" 2>&1; then
    verified=$key
    break
  fi
done
if [ -z "$verified" ]; then
  echo "::error::$envelope is not signed by a trusted update key" >&2
  exit 1
fi
if ! grep -qxF "Trusted comment: photosquirrel-update ${version}" "$work/verify.txt"; then
  echo "::error::the signature of $envelope does not name photosquirrel-update ${version}" >&2
  exit 1
fi
echo "$envelope: version ${version}, signature verified with $(basename "$verified")"

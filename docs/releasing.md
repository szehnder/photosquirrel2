# Releasing PhotoSquirrel

How a release is built and published is in `.github/workflows/release.yml` (ADR-0030). This runbook covers the
parts that need the owner: cutting a release, the macOS signing certificate (ADR-0128), the update key (ADR-0125),
how a release reaches installed copies and how to pause or withdraw it (ADR-0131), and what to do when a key is lost
or exposed.

## Cutting a release

1. Bump `version` in the root `Cargo.toml`, update `packaging/release-notes.md`, and commit. Rename "What's new
   since <previous>" to "What's new in <version>": that section becomes the in-app update notes (cut at a whole
   bullet past 4,000 characters). Check `packaging/rollout.toml` (see Rollout below): its schedule goes into the
   signed manifest of this release, so it is part of the tag.
2. Push the tag `v<version>`. The workflow builds every platform, then waits for approval of the `macos_signing`
   and `release-signing` deployments. Approve them in the run's page.
3. The previous release that has an updater updates itself to this one on Linux, macOS and Windows
   (`update-roundtrip`). When that and the release job are green, the GitHub Release is published with
   `update-manifest.json`, and from then on installed copies find the new version within about a day.

### Release candidates

Before a release that changes how updates install, cut candidates: `0.4.0-rc.1`, then `0.4.0-rc.2`. A candidate is
published as a normal release, not a GitHub pre-release, because installed copies read only the latest release (with
`publish = "beta"` in `packaging/rollout.toml` a candidate is published dark instead, and only the beta channel
finds it; see Rollout):

- Installed `rc.1` copies (with updates on) find `rc.2` within a day, and its notes come from the "What's new in
  0.4.0" section (a candidate's own "What's new in 0.4.0-rc.2" section wins if there is one).
- The `rc.2` run's round trip installs the published `rc.1` and updates it to `rc.2` for real on all three OSes.
- While a candidate is the latest release, the README's download links point to it. A copy of `0.3.1` or older has
  no updater and is not offered anything.
- A stable installation is never offered a candidate; a candidate installation is offered the final release.
- Debian sorts `0.4.0-rc.1` above `0.4.0`; to move a `.deb` candidate to the final release, install it with
  `sudo apt install --allow-downgrades ./PhotoSquirrel-0.4.0-linux-x86_64.deb`.

When the candidates are good, bump to `0.4.0` and tag it from `main`.

A manual run (`Actions → Release → Run workflow`) is a dry run: it builds and checks everything and uploads the files
as workflow artifacts, without publishing. It also rehearses the update round trip: on each OS the candidate is
installed, must start, and must refuse the dry run's manifest (signed by a throwaway key) and stay unchanged. Tick
**sign_macos** to sign and notarize as well. The ref must be one the `macos_signing` environment admits.

## macOS signing (ADR-0128)

The macOS app and DMG are signed with a Developer ID Application certificate, notarized and stapled by the
`sign-macos` job. It is the only job that can read the secrets below, and it compiles nothing. `verify-macos` then
checks the result without secrets. None of this needs a Mac: the certificate and key are made on any computer with
OpenSSL and a browser.

### Secrets and variable

Six secrets in the environment `macos_signing` (Settings → Environments). Its rules: the owner is required reviewer,
and its deployment branches and tags are `main` and `v*`.

| Secret | Content |
|---|---|
| `MACOS_CERTIFICATE_P12_BASE64` | the Developer ID Application certificate, its private key and Apple's G2 intermediate, as a `.p12` (3DES, SHA-1 MAC), base64 |
| `MACOS_CERTIFICATE_PASSWORD` | the `.p12` export password |
| `MACOS_SIGNING_IDENTITY` | `Developer ID Application: <Name> (<TEAMID>)`, the certificate's CN |
| `APPLE_API_KEY_ID` | App Store Connect team API key ID (Developer access), for `notarytool` |
| `APPLE_API_ISSUER_ID` | its issuer ID |
| `APPLE_API_KEY_P8` | the `AuthKey_<KEYID>.p8` text |

Repository variable (not secret): `APPLE_TEAM_ID`, the 10-character Team ID. `verify-macos` fails a signature by any
other team.

### Making the certificate (Windows, Linux or macOS, with OpenSSL)

1. Create the key, once: `openssl genrsa -out devid.key 2048`. Running it again replaces the key and makes every
   certificate issued for the old one useless.
2. Create the CSR: `openssl req -new -key devid.key -out devid.csr -subj "/emailAddress=<apple id>/CN=<name>/C=<country>"`.
3. On developer.apple.com → Certificates → **+** → **Developer ID Application** (G2 Sub-CA when offered), upload the
   CSR, and download the `.cer`. Only the Account Holder can do this.
4. Check it is the new one and matches the key. `notBefore` must be today, and both hashes must be equal:
   - `openssl x509 -inform DER -in developerID_application.cer -noout -issuer -startdate -enddate`
   - `openssl x509 -inform DER -in developerID_application.cer -pubkey -noout | openssl sha256`
   - `openssl rsa -in devid.key -pubout | openssl sha256`
5. Download Apple's intermediate: `https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer`.
6. Build the `.p12`. Use 3DES: macOS `security import` cannot read OpenSSL 3's default AES PKCS#12.
   - `openssl x509 -inform DER -in developerID_application.cer -out devid.pem`
   - `openssl x509 -inform DER -in DeveloperIDG2CA.cer -out g2.pem`
   - `openssl pkcs12 -export -inkey devid.key -in devid.pem -certfile g2.pem -name "PhotoSquirrel Developer ID" -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 -out devid.p12`
7. Base64 it into `MACOS_CERTIFICATE_P12_BASE64`. In PowerShell:
   `[Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\devid.p12"))`. On Unix: `base64 -i devid.p12`.

On Windows, Git for Windows ships OpenSSL in `C:\Program Files\Git\ucrt64\bin` (older versions: `usr\bin`).

### The notarization key

App Store Connect → Users and Access → Integrations → App Store Connect API → **Team Keys** → generate a key with
**Developer** access. The `.p8` can be downloaded only once. Note its Key ID and the Issuer ID.

### Back up

Keep `devid.key`, `devid.p12` with its password, and the `.p8` in a password manager or other encrypted storage, then
delete the working copies.

### Renewal (about yearly)

Apple issues Developer ID certificates for about 13 months. A month before `notAfter`, restore `devid.key`, repeat
steps 2-7 (the same key may be reused), and replace `MACOS_CERTIFICATE_P12_BASE64` and
`MACOS_CERTIFICATE_PASSWORD`. Releases already signed (with a secure timestamp) and stapled keep opening after the
certificate expires.

### Do not revoke a certificate that signed a release

Revoking a Developer ID certificate can stop apps already signed with it from opening. Revoke only a certificate
that never signed anything, or one that leaked.

### If the certificate or the key leaks

1. Revoke the certificate at developer.apple.com.
2. Create a new key and certificate (steps 1-7) and replace the two certificate secrets.
3. Cut a release.

If the API key leaks, revoke it in App Store Connect, generate a new one, and replace its three secrets.

### Notarization problems

`sign-macos` waits up to 45 minutes for Apple. A timeout fails the job: rerun it. A rejected submission prints
Apple's log, which names each file and the reason (usually a Mach-O file signed without the hardened runtime or
timestamp).

## The update key (ADR-0125)

Updates are trusted only through `update-manifest.json`, an envelope holding the manifest text and a minisign
signature of exactly that text. The app has the public keys of `packaging/update-key.pub` and
`packaging/update-key-next.pub` built in (a slot reads `none` when empty). A tagged release fails to package while
`packaging/update-key.pub` holds no key.

### Making the key (once)

Any OS with [minisign](https://jedisct1.github.io/minisign/) (Windows: the release zip, or `scoop install minisign`):

1. `minisign -G -p update-key.pub -s update-key.sec`, with a long password.
2. Commit `update-key.pub` as `packaging/update-key.pub`. The public key is not a secret.
3. In GitHub, Settings → Environments → **New environment** `release-signing`. Set **Required reviewers** to the
   owner, and **Deployment branches and tags** to the tag pattern `v*`. Add two environment secrets:
   `UPDATE_SIGNING_KEY` (the whole text of `update-key.sec`) and `UPDATE_SIGNING_PASSWORD`.
4. Back up `update-key.sec` and its password offline (a password manager and a second copy). Without it,
   installed copies cannot be moved to a new release.

Only the `update-manifest` job reads these secrets, for a pushed tag, after the owner's approval. Like `sign-macos`
it compiles nothing (ADR-0132): it runs the distribution's `minisign` and `packaging/sign-update-manifest.sh` on the
manifest text that a job without secrets wrote. A dry run runs the same script with a throwaway key it generates
(`dry-run-update-key.pub` in its artifacts).

### Checking a manifest by hand

```bash
jq -r .manifest update-manifest.json > m.json
jq -r .signature update-manifest.json > m.json.minisig
minisign -Vm m.json -p packaging/update-key.pub
```

The trusted comment must read `photosquirrel-update <version>`.

## Rollout (ADR-0131)

A release does not have to reach every installed copy within a day. The signed manifest of a release carries a
schedule, and each copy decides from it, with no server. Everything here is for installations that know about
rollouts (see below for the others).

### The schedule: `packaging/rollout.toml`

Committed with the version bump, so the schedule of a release is in its tag. `cargo xtask update-manifest` reads and
validates it (a bad file fails the release before anything is built):

```toml
publish = "stable"                       # or "beta": publish dark (below)
urgent = false                           # true: every copy at once; for the fix of a bad release
steps = [[0, 5], [48, 25], [120, 100]]   # [hours after the release, percent offered]
withdrawn = []                           # versions never to offer again (below)
```

The default is 5% at the release, 25% after 48 hours and everyone after 120 hours. Each copy has a random number
for each version, kept only on that computer, and is offered the version when its number is below the percentage in
force. Time comes from GitHub's own reply to the check, not the computer's clock. A copy that is not offered yet
reads "up to date"; **Check for updates** in Settings, the palette or the CLI gets the release at once (a pause
excepted), and so does the beta channel. After the last step everyone has it. A check happens about once a day, so a
step reaches a copy up to a day late.

### Publishing dark: `publish = "beta"`

A dark release is published as a GitHub **pre-release**, so the latest release (what stable copies read) is
unchanged, and its manifest is also copied to one fixed address: the asset `update-manifest.json` of the release
`beta-channel`. Copies on the **beta** channel (Settings > General > Updates) read that address as well as the latest
release, take the release at once and also accept release candidates. A version with a suffix other than `-rc.N`
(`0.7.0-beta.1`) is always published dark. The default, `"stable"`, publishes as the latest release as before.

Create the `beta-channel` release once, before the first dark release (the release job refuses to publish dark
without it). It is a pointer, not a download, and must stay a pre-release so that it is never the latest release:

```bash
gh release create beta-channel --prerelease --title "Beta channel pointer (not a download)" \
  --notes "Holds only update-manifest.json, the manifest of the newest dark release. Not a download." \
  update-manifest.json   # the current release's manifest, from its release page
curl -sIL https://github.com/szehnder/photosquirrel2/releases/download/beta-channel/update-manifest.json | grep -i '^HTTP'
gh release list --limit 3    # the newest stable release must still be marked Latest
```

### Controlling a rollout: the Rollout workflow

Actions > Rollout (`.github/workflows/rollout.yml`) re-signs a published release's manifest with a changed schedule
and replaces the release's asset. Copies see the change at their next daily check. Start it **from the release's
tag**, because the `release-signing` environment admits only `v*` tags (any release tag at or after the first one
with rollouts will do; the workflow file of that tag is the one that runs):

```bash
gh workflow run rollout.yml --ref v0.6.1 -f version=0.6.1 -f action=promote
gh workflow run rollout.yml --ref v0.6.1 -f version=0.6.1 -f action=pause
gh workflow run rollout.yml --ref v0.6.1 -f version=0.6.1 -f action=resume
gh workflow run rollout.yml --ref v0.6.1 -f version=0.6.1 -f action=complete
gh workflow run rollout.yml --ref v0.6.1 -f version=0.6.1 -f action=withdraw -f fallback=0.6.0
```

| Action | What it does | Release flags |
|---|---|---|
| `promote` | A dark release becomes the latest release; its schedule restarts now. `-f steps=0:10,24:100` replaces the schedule. If the release is paused (one 0% step) and no `steps` are given, the schedule of `packaging/rollout.toml` in the tag you run from is used, never the pause; refused when that file is a pause or unusable (give `steps`, or use `complete`). | pre-release off, latest |
| `pause` | 0% for everyone: nobody is offered it, not even by "Check for updates"; a copy that has it staged holds it. | none |
| `resume` | The schedule restarts now (the copies reached before the pause are the first again): the manifest's own schedule, or, when it is paused (one 0% step) and no `steps` are given, that of `packaging/rollout.toml` in the tag you run from; refused when that is a pause or unusable (give `steps`, or use `complete`). | none |
| `complete` | 100% now. | none |
| `withdraw` | Never offer the version again (below). `fallback` is the last good version. | the version: pre-release; the fallback: latest |

Unsure: **pause**. Bad: **withdraw**.

Do not start the Rollout workflow while a release run is publishing: the release job also replaces the
`beta-channel` asset and is not in the Rollout concurrency group, so wait for it to finish (two runs of the Rollout
workflow never overlap). A dry run (`-f dry_run=true`, any ref, for example `--ref main`) rehearses the
whole workflow with a throwaway key: it never reads the update key and changes nothing.

On the approval page of the `release-signing` deployment, check the inputs: the version, the action and, for
withdraw, the fallback. The workflow's jobs follow the release's: `resign-text` (no secret) verifies the published
manifest against `packaging/update-key.pub` and writes the new text, changing only `rollout`, `revision` (one
higher) and `withdrawn`; `resign` (the only job with the key, read-only, compiling nothing) signs it with
`packaging/sign-update-manifest.sh`; `publish` (the only job with write permission, no key) checks the signature and
that nothing else changed (`packaging/check-resign.py`), replaces the asset, then sets the flags. It cannot sign new
packages, notes or a new version. If `publish` fails part way, run the same action again.

Why a signed `revision`: a copy ignores a manifest of a version it knows with a lower revision, so an older
manifest of the same version (for example the 100% one after a pause) cannot undo a pause on a copy that saw the
pause.

### Seeing the ramp: `cargo xtask rollout-status`

```bash
cargo xtask rollout-status                  # the latest release
cargo xtask rollout-status --tag v0.6.1
```

It prints the manifest's revision, the steps, the percentage in force now and GitHub's public download counts of
the manifest and of each package. It asks GitHub, never an installation: the app reports nothing about itself. Read
the counts like this:

- The manifest's count on the latest release rises by about one per stable check, so its daily increase is roughly
  the number of installations that check. The `beta-channel` asset's daily increase is the beta ones.
- The macOS `.app.tar.gz` is downloaded only by the updater, so it is the cleanest sign that copies are taking the
  release. The AppImage and the Windows setup mix updater and browser downloads.
- Payload downloads divided by the daily checks should follow the schedule: near 5% in the first two days, then 25%,
  then the rest.
- Replacing an asset restarts its count, so the manifest's count restarts at each control action. Resumed
  downloads, bots and mirrors inflate counts, and GitHub's counts can lag by hours.
- This shows that a ramp is moving, not that the new version works. Nothing here measures failures: a person
  decides to pause.

### What reaches installed versions before staged rollouts

Versions released before this feature ignore `rollout`, `revision` and `withdrawn`: they take every stable release at
once, cannot be paused and read only the latest release. Only the GitHub pre-release flag stops them. A dark release
protects them too (they never see it). The first release with rollouts cannot be ramped (its audience is all of
those versions); the first ramped release is the one after it, and only for copies already on the first. Leave a week
or two between them.

## Telemetry collector and symbols (ADR-0130, ADR-0137, ADR-0138)

The app can send opt-in anonymous reports to a collector (`collector/`, a Cloudflare Worker). **No hostname exists
yet**: `ps_telemetry::BUILT_IN_ENDPOINT` is empty, so no released version sends or records anything until you
set it. Everything below is the owner's, and nothing in the repository does it for you.

### One-time set-up (owner tasks 1.4 and 6.4)

1. Create a Cloudflare account (free plan) and choose the hostname, for example `telemetry.<your domain>`, with the
   domain's DNS on Cloudflare. Record it in `openspec/changes/update-telemetry/design.md`.
2. From `collector/`: `npx wrangler d1 create photosquirrel-telemetry`, put the printed `database_id` into
   `collector/wrangler.jsonc`, then `npx wrangler d1 migrations apply DATABASE --remote`.
3. In the Cloudflare dashboard, confirm **Workers Logs are off** for the Worker (new Workers have them on by
   default; the config sets `observability.enabled = false`, whose effect Cloudflare's page does not state) and that
   no Logpush job exists. Add a rate-limiting rule per IP (the free plan has one rule).
4. In GitHub: create the environment `telemetry-collector` (required reviewers, deployment only from tags) with the
   secrets `CLOUDFLARE_API_TOKEN` (the "Edit Cloudflare Workers" template, scoped to the one account; D1 edit is
   needed for migrations) and `CLOUDFLARE_ACCOUNT_ID`. Tag a release: the `Telemetry collector deploy` workflow
   runs the tests, applies the migrations and deploys. It skips with a notice while the token is empty.
5. Bind the hostname to the Worker: add to `collector/wrangler.jsonc`
   `"routes": [{ "pattern": "<hostname>", "custom_domain": true }]` (or a zone route) and deploy. The config sets
   `workers_dev: false` and `preview_urls: false` on purpose (Wrangler's own default for `workers_dev` is true), so
   until this step the Worker has no address at all; after it, check in the dashboard that no `*.workers.dev`
   hostname is enabled for it. Then check:
   `curl -i -X POST https://<hostname>/v1/report -H 'content-type: application/json' --data @collector/fixtures/valid/report-active-day.json`
   answers `204` (use a recent `day`), and the same with an extra field answers `400`.
6. Work through "Before setting a real endpoint" below, then set `BUILT_IN_ENDPOINT` to `"https://<hostname>"` (no
   path), update `docs/telemetry.md` and the README, ship.

### Before setting a real endpoint (owner checklist)

Do not set `BUILT_IN_ENDPOINT` until every item is done and ticked in
`openspec/changes/update-telemetry/tasks.md`:

- [ ] Re-read the gate review's findings and the fixes for them (consent tied to the address, no `workers.dev`, the
  collector's allowlists and caps, the exact-header test, the Privacy group above Updates); decide anything open.
- [ ] `strings target/release/photosquirrel | grep <hostname>` finds the address in the desktop binary, and
  `strings target/release/photosquirrel-cli | grep <hostname>` finds nothing (the CLI never carries it).
- [ ] The first real send, from a release candidate on your own machine, with the headers observed live (for
  example through a request catcher you control, or `curl --trace-ascii` against the collector from the same
  request): they are exactly the set the `scenario_telemetry_request_carries_no_identifiers` test asserts, and the
  answers are `204` for a valid report and `400` for one with an extra field.
- [ ] In the Cloudflare dashboard: Workers Logs off, no Logpush job, no `*.workers.dev` hostname for the Worker, and
  the per-IP rate-limiting rule is active.
- [ ] `docs/telemetry.md`, the README and the question card name the real hostname and say what is true about it.
- [ ] ADR-0138 (crash backend) is accepted by you, or changed.

### Release table of the collector

The collector accepts only plausible app versions: those of `collector/releases.json` and a small margin above the
highest one (see `docs/telemetry.md`, "What bounds the collector"). **In the release commit, before tagging**, add the
new version to `released` in `collector/releases.json` and run `npm test` in `collector/`. A release that is not in
the table is still accepted for the patch versions and the next minor within the margin, so a late edit does not
silence reports, but a skipped edit for two releases in a row does.

### Retiring or moving it

Set the Worker variable `RETIRED=1` (`npx wrangler secret put RETIRED` or a dashboard variable): every `POST` is then
answered `410` and installed apps stop sending until a newer version. To move, point the hostname elsewhere: no
client release is needed.

### Reading the counts

`cargo xtask telemetry-report --out <csv>` reads the `counts` table through Cloudflare's API with
`CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_D1_DATABASE_ID` from your environment (never a file in
the repository). Or use `npx wrangler d1 execute DATABASE --remote --command 'select * from counts order by day desc limit 100'`.

### Adoption from GitHub's public data (stage 0)

`cargo xtask release-stats --out release-stats.csv` appends one dated row per release asset;
`cargo xtask release-stats --summary release-stats.csv` prints totals per package kind. The scheduled workflow
`stats.yml` does it daily and pushes to the orphan branch `stats`; it does nothing until you create that branch:
`git switch --orphan stats && git commit --allow-empty -m "stats branch" && git push origin stats`, then protect
`main` from the workflow's token. A download is not an installation.

### Symbol files (crash reports)

Packages stay stripped. `cargo xtask symbols --out target/symbols` builds the `dist-symbols` profile (the `dist`
settings with line tables, not stripped) and keeps the debug information of `photosquirrel` per version and platform.
Keep those files with the release records. `cargo xtask symbolicate <crash.json> --symbols <file>` resolves a stack
with `nm` and `addr2line`. Check once per release that a known panic location resolves (the symbols build must
reproduce the packaged code: same commit and flags except debug information).

## Withdrawing a release

Unsure whether a release is bad: **pause** it (Rollout above) while you look. To stop offering a bad release:

1. Run the Rollout workflow with `action=withdraw`, `version` the bad release and `fallback` the last good one. It
   re-signs the fallback's manifest with the bad version in its `withdrawn` list, replaces that asset, flags the bad
   release **Set as a pre-release** and the fallback as the latest release, and points the `beta-channel` pointer at
   the fallback's manifest when it held the bad version. By hand, the flag alone does the first part: edit the bad
   release on GitHub and tick **Set as a pre-release** (or delete its `update-manifest.json` asset), so that "latest"
   falls back to the previous release.
2. What that reaches:
   - Versions with staged rollouts drop the offer **and the staged file** of the withdrawn version at their next
     daily check, even when they already downloaded it, and never offer it again, not by "Check for updates"
     either. A copy that is running the withdrawn version says so once and offers the guarded **Go back to** the
     kept previous version (refused when a catalog upgrade makes that unsafe).
   - The fallback reaches only copies that never saw the bad version. A copy that checked while the bad version was
     the latest release holds its newest accepted version at it (the replay floor), so it is not offered the
     fallback, which is older, and stays where it is until a version newer than the bad one is published. The floor
     is deliberately not lowered: that is what stops an old manifest from being replayed. Likewise, a beta user who
     saw a beta version and switches back to stable is not offered a stable version below it.
   - Versions before staged rollouts only stop by the pre-release flag (step 1): copies that already staged the
     bad update install it at their next quit. Nothing in this runbook reaches them.
   - Nothing removes, disables or downgrades a version that is installed: versions only move forward, and an older
     build may not open a catalog a newer one migrated. The `withdrawn` list stops offers and says so; it does not
     remove anything.
3. Ship the fix as a higher version **as soon as possible**, published `urgent`: set `urgent = true` in
   `packaging/rollout.toml` for that commit (every copy is offered it at once) and add the bad version to its
   `withdrawn` list, so that a copy that was offline during the incident, and still has the bad update staged, drops
   it when it sees the fix. Set `urgent` back to `false` in the next commit. Copies that already installed the bad
   version are moved to the fix, not back; a version that failed to start was already put back by itself.

## Rotating the update key

1. Make a new key (as above) and commit its public key as `packaging/update-key-next.pub`. Release that version:
   it trusts both keys.
2. Two releases later, when most copies trust both, store the new secret key in `release-signing` (replacing
   `UPDATE_SIGNING_KEY` and `UPDATE_SIGNING_PASSWORD`) and move it to `packaging/update-key.pub`, with
   `update-key-next.pub` back to `none`.

## A lost or exposed update key

- **Exposed:** rotate at once (above), signing the next release with the old key one last time so copies learn
  the new one. Until they update, copies still trust the exposed key: say so in the release notes and keep the
  release cadence short.
- **Lost:** installed copies cannot be moved forward. Make a new key, release, and ask users (release notes,
  README) to download that version by hand once; from it on, updates work again.

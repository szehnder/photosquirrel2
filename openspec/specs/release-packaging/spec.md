# release-packaging Specification

## Purpose
Turns a tagged version into installable, verifiable packages for macOS, Windows and Linux, published as a GitHub
Release together with documentation that shows the user what they are installing.

## Requirements

### Requirement: Platform package formats
Packaging SHALL produce, per host platform: Linux an AppImage, a Debian package and a .tar.gz archive; macOS a DMG and a .tar.gz archive; Windows an installer executable and a .zip archive.

#### Scenario: Package formats per platform
- **WHEN** the package kinds for Linux, macOS and Windows are listed
- **THEN** Linux has AppImage, deb and tar.gz; macOS has dmg and tar.gz; Windows has setup and zip, with only the archive produced outside the installer tool

### Requirement: App and CLI in every package
Every package SHALL contain the desktop application as its main binary and the headless CLI.

#### Scenario: Packages contain the app and the CLI
- **WHEN** the packager configuration is read
- **THEN** the desktop application is the only main binary and the CLI binary is included

### Requirement: Third-party licence notices
Every package SHALL contain a `THIRD-PARTY-LICENSES` file generated from `Cargo.lock` for the shipped binaries, giving each third-party licence text and the components it covers, and packaging SHALL fail if the notices do not acknowledge mozjpeg-sys under each of IJG, Zlib and BSD-3-Clause or if a finished package lacks the file.

#### Scenario: Licence notices acknowledge mozjpeg-sys
- **WHEN** the licence reports of the app and the CLI are merged and rendered
- **THEN** the notices list mozjpeg-sys under IJG, Zlib and BSD-3-Clause with each licence text, leave out PhotoSquirrel's own crates, and the check fails when one of the three is missing

### Requirement: LGPL source offer
For every statically linked LGPL component, `THIRD-PARTY-LICENSES` SHALL open with a section giving where its source and the complete source of the release are and how to relink, LGPL SHALL be accepted only for components so covered, and the release SHALL attach each such component's source and fail without it.

#### Scenario: LGPL components offer their source
- **WHEN** the notices for a dependency graph with rawler under LGPL-2.1 are rendered and the licence configuration and release workflow are read
- **THEN** the notices open with an LGPL section naming rawler, its crates.io source, the release tag URL, `Cargo.lock`, the toolchain, `[patch.crates-io]` and `cargo build --profile dist`; LGPL-2.1 is accepted for rawler only; and the release job downloads, checks and attaches the crate source

### Requirement: Self-contained packages
Packages SHALL bundle no shared library that their notices do not name, and the Windows programs SHALL not import the Visual C++ runtime, which the packages do not carry; packaging SHALL fail otherwise.

#### Scenario: AppImage bundles no library without a notice
- **WHEN** an extracted AppImage listing contains shared libraries that the notices do not name
- **THEN** the check lists them, it passes when the notices name them, and the packager configuration excludes the system libraries every desktop has

#### Scenario: Windows programs do not import the MSVC runtime
- **WHEN** the import table of a Windows program lists `VCRUNTIME140.dll` or `MSVCP140.dll`
- **THEN** the check fails naming the DLL and the static CRT, it passes for system DLLs only, and the Windows target links the CRT statically

### Requirement: Artifact naming
Artifacts SHALL be named `PhotoSquirrel-<version>-<os>-<arch>` followed by the format's extension, with `-setup.exe` for the Windows installer and `universal` as the macOS architecture.

#### Scenario: Artifact names include version, OS and architecture
- **WHEN** artifact names are computed for version 0.1.0
- **THEN** they are `PhotoSquirrel-0.1.0-linux-x86_64.AppImage`, `PhotoSquirrel-0.1.0-windows-x86_64-setup.exe` and `PhotoSquirrel-0.1.0-macos-universal.dmg`

### Requirement: Checksums
Every artifact SHALL have a `.sha256` file beside it in the format accepted by `sha256sum -c`.

#### Scenario: Every artifact has a checksum
- **WHEN** a checksum file is written for an artifact
- **THEN** it contains the SHA-256 hex digest and the file name, and `sha256sum -c` accepts it

### Requirement: Tag matches version
A release build for a tag SHALL require the tag to be `v` followed by the workspace version and SHALL fail otherwise.

#### Scenario: Mismatched tag is rejected
- **WHEN** packaging runs with tag `v0.2.0` for workspace version 0.1.0, or with tag `0.1.0` without the `v`
- **THEN** it fails with a message naming the tag and the version

### Requirement: Linux runtime dependencies
The Debian package SHALL declare the system libraries the application needs at runtime (D-Bus, xcb, xkbcommon, xkbcommon-x11, Vulkan loader), and Linux packages SHALL be built against glibc 2.35.

#### Scenario: Debian package declares runtime libraries
- **WHEN** the Debian dependency list is read
- **THEN** it includes `libdbus-1-3`, `libxcb1`, `libxkbcommon0`, `libxkbcommon-x11-0` and `libvulkan1`

#### Scenario: Linux build image pins glibc floor
- **WHEN** the Linux packaging image definition is read
- **THEN** it is based on Ubuntu 22.04, pinned to an image digest

### Requirement: Packaged binary smoke test
After packaging, the packaged CLI SHALL be run with `--version` and packaging SHALL fail unless it prints `photosquirrel-cli` and the expected version.

#### Scenario: Wrong binary fails the smoke test
- **WHEN** the smoke check receives `photosquirrel-cli 0.0.9`, `photosquirrel 0.1.0` or empty output while expecting 0.1.0
- **THEN** it fails, and it passes for `photosquirrel-cli 0.1.0`

### Requirement: Tagged release workflow
Pushing a `v<version>` tag SHALL build packages on Linux, macOS and Windows, sign an update manifest for them, and publish one GitHub Release containing every artifact, checksum, the manifest and its signature, with release notes generated from the template, which SHALL explain per platform how HEIC photos are decoded. Only a pushed tag SHALL publish; the workflows SHALL hold a read-only token except in the publishing job, keep no credentials in the checkout and pin every action to a commit.

#### Scenario: Release workflow covers every platform
- **WHEN** the release workflow definition is read
- **THEN** it triggers on `v*` tags, packages on Linux, macOS and Windows, signs the update manifest in a job without write permission, and publishes all eight packages, the manifest and its signature in one release job that runs only for a pushed `v` tag, is the only job with write permission, and every checkout has `persist-credentials: false` and every action a commit SHA

#### Scenario: HEIC fallback noted
- **WHEN** the release notes template, the release workflow and a platform's packaging output are read
- **THEN** the template has a HEIC and AVIF section covering macOS, Windows with both extensions and Linux with the per-distribution install, packaging writes no note about a build without HEIC, and the workflow appends none

### Requirement: README with screenshots
The repository README SHALL describe what PhotoSquirrel does, its safety guarantees (sources read-only, copy-only export, no telemetry), installation per platform including first launch of unsigned builds, how updates work for each package (what a check sends, how to turn checks off, which packages update themselves), and SHALL show current screenshots of the main views.

#### Scenario: README screenshots exist
- **WHEN** the README is checked
- **THEN** every image it references exists in the repository and it shows at least the gallery, scan dashboard, duplicate review and export views

#### Scenario: README explains updates
- **WHEN** the README is checked
- **THEN** it has an Updates section that states what an update check sends, how to turn checks off, which packages install updates themselves and the `.deb` command

### Requirement: Pinned AppImage runtime
The AppImage SHALL embed only the runtime whose checksum is pinned in the repository, and packaging SHALL fail if the runtime embedded in a built AppImage, ignoring the sections the AppImage tooling fills in, has a different checksum than the pin.

#### Scenario: Changed AppImage runtime fails packaging
- **WHEN** the runtime embedded in a built AppImage has a different checksum than the pin, while its update-information and signature sections alone differ in a second AppImage
- **THEN** the check fails for the first, naming the pinned and the found checksum and the files to update, and passes for the second

### Requirement: AppImage runtime notice
The licence notices SHALL contain an AppImage runtime section naming the runtime and its version and every component it contains with its licence text, and packaging SHALL fail if the components the embedded runtime declares differ from those the notice names.

#### Scenario: AppImage runtime notice matches the pinned runtime
- **WHEN** the notices are rendered from the runtime pin and compared with the component list a runtime declares
- **THEN** the notices name the runtime, musl, libfuse with its version under LGPL-2.1, squashfuse, zstd, zlib and the AppRun launcher, each with its licence text; and a runtime declaring a component the pin does not list fails the check

### Requirement: AppImage runtime LGPL source
The release SHALL attach the source of the LGPL library inside the AppImage runtime at the version the pin names and, for relinking against a modified copy, the source of the code linked with it (the runtime program at its pinned commit and squashfuse), each from a byte-stable source and checked against the pinned checksum, and SHALL fail without them.

#### Scenario: Release attaches the AppImage runtime LGPL source
- **WHEN** the release workflow and the runtime pin are read
- **THEN** the release workflow fetches the libfuse source, the runtime's source and the squashfuse source the pin names, checks each checksum (and the runtime commit's tree), attaches them to the release and fails when a fetch or a check fails

### Requirement: Per-platform LGPL source lists
Each platform's package job SHALL write its LGPL source list under a name unique to that platform, and the release job SHALL merge the lists into their union and fail if any platform's list is missing or differs from the union.

#### Scenario: LGPL source lists merged per platform
- **WHEN** the release job merges identical LGPL source lists from Linux, macOS and Windows
- **THEN** one merged list holds each component once and every platform's list survives under its own name

#### Scenario: Differing LGPL source lists fail the release
- **WHEN** one platform's LGPL source list names a component the others do not, or a platform's list is missing
- **THEN** the merge fails naming the platform and the difference

### Requirement: No HEVC decoder in packages
Packaging SHALL fail if a crate of the shipped programs' dependency graph names an HEVC decoder or libheif anywhere in its name, if such a crate's `links` key names one, or if a shipped program links the HEIF library or an HEVC decoder (Linux `NEEDED`, macOS `otool -L`, Windows imports); the programs SHALL load the system HEIF library only at run time, and no release binary SHALL contain the fake test decoder.

#### Scenario: Bundled HEVC decoder fails packaging
- **WHEN** the dependency check reads dependency graphs with such a crate name at the start or inside the name, `cargo metadata` packages with `links = "heif"` and `links = "avcodec"`, the dynamic section of a Linux program that needs the HEIF library, `otool -L` output listing libheif and Windows imports of `avcodec-61.dll` and `libde265.dll`
- **THEN** each check fails naming the component or library, and every check passes for the graph and programs of the current release

### Requirement: AV1 decoder notice
Every package's `THIRD-PARTY-LICENSES` SHALL include the bundled AV1 decoder with its licence text, and packaging SHALL fail if it is missing.

#### Scenario: Notices name the AV1 decoder
- **WHEN** the licence reports of the app and the CLI are merged and rendered
- **THEN** the notices list the AV1 decoder under BSD-2-Clause with its licence text, and the check fails when it is absent

### Requirement: Signed and notarized macOS packages
For a tagged release, the macOS app and every Mach-O file inside it SHALL be signed with the project's Developer ID Application certificate, with the hardened runtime and a secure timestamp. The app and the DMG SHALL be notarized and stapled. The binaries in the macOS archives SHALL be the signed ones, and the release SHALL fail when any check of this fails.

#### Scenario: Signed app accepted by Gatekeeper
- **WHEN** the signing check reads recorded `codesign -dvv`, `codesign --verify --strict`, `spctl --assess` and `stapler validate` output of a correctly signed, notarized and stapled app and DMG
- **THEN** it passes, reporting the Developer ID authority, the expected Team ID, the hardened runtime flag, a secure timestamp, "Notarized Developer ID" for both and a stapled ticket for both

#### Scenario: Unsigned or wrongly signed app fails the release
- **WHEN** the signing check reads recorded output of an ad-hoc signed app, an app signed without the hardened runtime, an app with another Team ID, an app rejected by Gatekeeper, or a DMG without a stapled ticket
- **THEN** each fails naming the file and the failed property

#### Scenario: Archive binaries come from the signed app
- **WHEN** the macOS archives are rebuilt from a signed app
- **THEN** each program in the `.tar.gz` (and the update payload) is byte-identical to the one in the signed app's `Contents/MacOS`, and each archive has a new `.sha256` that `sha256sum -c` accepts

### Requirement: macOS signing secrets kept out of the build
The Developer ID certificate, its password and the notarization key SHALL be readable only by one signing job. That job SHALL run in a protected environment, compile nothing, have read-only repository permissions, and delete its temporary keychain and key files when it ends, also on failure.

#### Scenario: Signing job isolated from the build
- **WHEN** the release workflow and the signing script are read
- **THEN** only the macOS signing job references the signing secrets, it runs in the `macos_signing` environment, runs no `cargo` command, has `contents: read`, and its clean-up step runs on every outcome, deleting the keychain, the certificate file and the key file

### Requirement: Unsigned dry runs and signed tags
A tagged release SHALL take its macOS packages only from the verified signed output and SHALL fail without them. A manual dry run SHALL sign only when its signing input is set, for a ref the protected environment admits. Otherwise it SHALL use the unsigned packages and state in its summary that they are unsigned.

#### Scenario: Release requires the signed macOS packages
- **WHEN** the release workflow definition is read
- **THEN** the publishing job needs the macOS verification job for a tag, downloads the macOS packages from its output only, and fails when they are missing

#### Scenario: Dry run without signing says so
- **WHEN** the release workflow definition is read for a manual run without the signing input
- **THEN** the signing and verification jobs are skipped, the unsigned macOS packages are used, and the summary step writes that the macOS packages are not signed

### Requirement: README first launch matches signing
The README and the release notes SHALL describe first launch on macOS as a signed, notarized app that opens after the standard "downloaded from the internet" confirmation, with no instructions to remove quarantine attributes, while keeping the Windows SmartScreen note until Windows packages are signed.

#### Scenario: No quarantine workaround for macOS
- **WHEN** the README and the release notes template are checked
- **THEN** neither contains `xattr` or "is damaged", the macOS first-launch text names the notarized app, and the Windows SmartScreen note is present

### Requirement: Signed update manifest
Every release SHALL carry `update-manifest.json`, holding the manifest text and a minisign signature of that exact text by the update key. The manifest SHALL list each package's file name, size, SHA-256 and download address under the release's tag, with the version, release time, short notes and release page. The release SHALL fail on any mismatch with the built packages.

#### Scenario: Manifest matches the packages
- **WHEN** the manifest is generated for a set of built packages and checked
- **THEN** it lists all eight packages with their sizes and SHA-256 sums, every address is under the tag's download path, its signature verifies with the repository's public update key, and changing any package or address fails the check naming it

#### Scenario: Notes taken from the release notes
- **WHEN** the manifest is generated from the release notes template
- **THEN** its notes are the "What's new in <version>" section; a longer one is cut before the first bullet that does not fit in 4,000 characters and points to the release page; and generation fails when that section is missing

### Requirement: Update signing key kept apart
The update signing key SHALL be used only by a signing job that runs in a protected environment, compiles nothing, and has no write permission; the text it signs SHALL be written by a job that holds no secret. A dry run SHALL sign with a throwaway key it generates and SHALL NOT read the release key. Release binaries SHALL embed only the repository's public update keys and never the test key.

#### Scenario: Signing job isolated
- **WHEN** the release workflow definition is read
- **THEN** only the sign job references the signing key secret, it runs in the protected environment only for a pushed tag, it has read-only permissions and runs no cargo, toolchain or cache step, the manifest text comes from a job without secrets, and a dry run signs with the same script and a key it generates

#### Scenario: Release binaries embed only the release key
- **WHEN** the packaging check reads a built application and CLI
- **THEN** each contains the public keys from the repository and does not contain the test key, and the check fails naming the binary otherwise

### Requirement: macOS update payload
macOS packaging SHALL produce `PhotoSquirrel-<version>-macos-universal.app.tar.gz`, holding exactly the application bundle that the DMG holds, with its checksum.

#### Scenario: App archive matches the DMG's bundle
- **WHEN** the macOS packages are built
- **THEN** the `.app.tar.gz` unpacks to one `PhotoSquirrel.app` whose files equal the DMG's bundle, its bundle version is the workspace version, and it has a `.sha256`

### Requirement: Update round trip before publishing
For a tagged release, the workflow SHALL, on Linux (AppImage), macOS (bundle) and Windows (per-user installer), install the previous published release that has an updater, update it to the candidate through the signed manifest served locally, and check that the candidate starts and reports its version, before the release is published. It SHALL fail the release otherwise.

#### Scenario: Previous release updates to the candidate
- **WHEN** the release workflow definition and the round-trip script are read
- **THEN** a job per OS installs the previous release, points it at the candidate's manifest, runs the update, checks the new version's `--version` and trial start, the publishing job needs it, and the job is skipped with a note only when no previous release has an updater

### Requirement: Round trip rehearsed on dry runs
A dry run, whose manifest no release trusts, SHALL rehearse the round trip on the same three systems: the candidate is installed, starts and reports its version, refuses the dry run's manifest for its signature, and is unchanged afterwards. A dry run SHALL NOT pass without it.

#### Scenario: Dry run rehearses the round trip
- **WHEN** the release workflow definition and the round-trip script are read
- **THEN** a dry run runs the same job per OS in rehearsal mode, which installs the candidate, checks its version, requires `--update-now` to fail with the signature error and nothing staged, and requires the installed version to be unchanged; and the dry run does not pass without it

### Requirement: Release runbook
The repository SHALL document, in `docs/releasing.md`, how to cut a release, how to withdraw a bad release so updaters stop offering it, how to rotate the update key through its two slots, and what to do if the key is lost or exposed.

#### Scenario: Runbook covers withdrawal and key events
- **WHEN** the runbook is checked
- **THEN** it has sections for releasing, withdrawing a release, rotating the key, and a lost or exposed key, and names the public key file and the protected environment

### Requirement: Rollout in the signed manifest
A release's update manifest SHALL carry revision 0, a rollout that starts at the release time with the steps of `packaging/rollout.toml`, that file's urgent flag and its withdrawn versions. The envelope format and the signed comment SHALL stay unchanged, so versions without rollout support accept the manifest. Generation SHALL fail on an invalid schedule.

#### Scenario: Manifest carries the schedule
- **WHEN** the manifest is generated with a `packaging/rollout.toml` that has the steps 5% at 0 h, 25% at 48 h and 100% at 120 h, `urgent = false` and one withdrawn version
- **THEN** the signed manifest has revision 0, a rollout whose start equals its release time with those three steps, `urgent` false and that withdrawn version, its envelope format is 1 and its signed comment is `photosquirrel-update <version>`

#### Scenario: Invalid schedule fails generation
- **WHEN** `packaging/rollout.toml` has a percentage above 100, steps out of time order, a falling percentage, no step at hour 0 or more than eight steps
- **THEN** generation fails naming the file and the rule, and no manifest is written

#### Scenario: Version without rollout support accepts the manifest
- **WHEN** a manifest with a rollout, a revision and a withdrawn list is verified and read with the manifest type of the last release without rollout support
- **THEN** it verifies and reads with the same version, packages and urgent flag

### Requirement: Beta-first publication
The release job SHALL publish a release as a GitHub pre-release and copy its manifest to the beta manifest address when `packaging/rollout.toml` says `publish = "beta"` or the version has a pre-release part that is not a release candidate. Otherwise it SHALL publish it as the latest release. The beta address SHALL be the asset `update-manifest.json` of one fixed release, `beta-channel`, that is flagged pre-release and holds nothing else.

#### Scenario: Release job publishes to beta or stable
- **WHEN** the release workflow definition is read
- **THEN** the publishing job reads `publish` from `packaging/rollout.toml`, creates a pre-release and replaces the `beta-channel` asset for `beta` or a version with a pre-release part other than `-rc.N`, creates the latest release otherwise, and fails on any other value

### Requirement: Rollout control workflow
A manually started workflow SHALL promote, pause, resume, complete or withdraw a published release by re-signing a manifest with a higher revision. Only a job in the protected signing environment, with read-only permission, that compiles nothing SHALL read the update key. A separate job without the key SHALL check the result and replace the release asset. No client and no server SHALL be needed to change a rollout.

#### Scenario: Control workflow isolated
- **WHEN** the rollout control workflow definition is read
- **THEN** it starts only by `workflow_dispatch`, refuses a ref that is not a `v` tag, its signing job is the only one that references the update key, runs in the protected environment, compiles nothing and has read-only permissions, its publishing job is the only one with write permission and runs only after the check, and every checkout has `persist-credentials: false` and every action a commit SHA

### Requirement: Re-signing changes only rollout fields
Re-signing SHALL first verify the published manifest against the repository's public update keys, SHALL change only the rollout, the revision and the withdrawn list, and SHALL raise the revision by one. The check before publishing SHALL fail when anything else differs, when the signature does not verify, or when the revision has not risen.

#### Scenario: Re-signed manifest keeps the release
- **WHEN** a signed manifest is re-signed for each of promote, pause, resume, complete and withdraw
- **THEN** each result verifies with the public update key, has the same version, release time, notes and packages, a revision one higher, and respectively a schedule restarted at the signing time, a single 0% step, a schedule restarted at the signing time, a single 100% step, and the named version added to the withdrawn list

#### Scenario: Altered or unsigned manifest refused
- **WHEN** the manifest given for re-signing does not verify, or the re-signed manifest given to the check differs from the published one in a package's SHA-256, or has the same revision
- **THEN** re-signing or the check fails naming the reason, and nothing is uploaded

### Requirement: Resuming a paused release restores a ramp
Resuming or promoting a paused manifest SHALL restart the schedule given, or else that of the tag's `packaging/rollout.toml`, and SHALL refuse when neither is a usable schedule, so that a pause is never re-signed as a resume.

#### Scenario: Resuming a paused release restores the ramp
- **WHEN** a manifest that was paused (one 0% step) is re-signed for resume or promote with no schedule given, with explicit steps, or for complete, and the tag's file holds a 5%, 25%, 100% schedule or none
- **THEN** resume and promote restart that schedule now, explicit steps win, complete is a single 100% step, and with no usable schedule the re-signing is refused naming the paused manifest

### Requirement: Rollout status command
`cargo xtask rollout-status` SHALL print, for a release, its revision, its rollout with the percentage in force, and GitHub's public download counts of its manifest and of each package. It SHALL use no data from installations.

#### Scenario: Status from recorded release data
- **WHEN** the command is run on a recorded GitHub release description and its manifest
- **THEN** it prints the revision, each step, the percentage in force at the given time, and the download count of the manifest and of each of the eight packages

### Requirement: Rollout runbook
`docs/releasing.md` SHALL document publishing to beta first, promoting, pausing, resuming, completing and withdrawing a release, what each of them does for installed versions without rollout support, and how to read the download counts.

#### Scenario: Runbook covers rollout control
- **WHEN** the runbook is checked
- **THEN** it has a rollout section naming the control workflow, its five actions, `packaging/rollout.toml`, the `beta-channel` release and `cargo xtask rollout-status`, and its withdrawal section says what reaches versions without rollout support

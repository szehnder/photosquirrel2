Native installers for macOS, Windows and Linux. You don't need Rust or any developer tools to try PhotoSquirrel;
download the file for your system below.

| System | Download | Notes |
|---|---|---|
| macOS 11+ (Apple silicon and Intel) | `PhotoSquirrel-{{version}}-macos-universal.dmg` | Open it and drag PhotoSquirrel to Applications |
| Windows 10/11 (x64) | `PhotoSquirrel-{{version}}-windows-x86_64-setup.exe` | Installs for your user; no admin rights needed |
| Linux, any distro (x64) | `PhotoSquirrel-{{version}}-linux-x86_64.AppImage` | `chmod +x` it, then run it |
| Debian, Ubuntu (x64) | `PhotoSquirrel-{{version}}-linux-x86_64.deb` | `sudo apt install ./PhotoSquirrel-{{version}}-linux-x86_64.deb` |
| Anything else | `.tar.gz` / `.zip` | Both programs, unpacked and ready to run |

Every package contains the desktop app (`photosquirrel`), the headless CLI (`photosquirrel-cli`) and the license
notices of the open-source components they include (`THIRD-PARTY-LICENSES`). Each file has a
`.sha256` beside it; check it with `sha256sum -c <file>.sha256` (on macOS, `shasum -a 256 -c`).

### Privacy

PhotoSquirrel sends nothing about you or your photos. Anonymous health reports and crash reports exist, and each is
**off unless you turn it on** (Settings > General > Privacy). Each report is shown word for word before and after
it is sent, contains no ID, name, path or anything about your photos, and the full list of what it can hold is in
[docs/telemetry.md](https://github.com/szehnder/photosquirrel2/blob/main/docs/telemetry.md).

### HEIC and AVIF photos

PhotoSquirrel decodes HEIC/HEIF (iPhone photos) with your system's own decoder and ships no HEVC decoder of its
own. Run `photosquirrel-cli doctor` to see what your machine has, and the exact command for your system.

- **macOS:** works out of the box (Apple's ImageIO); nothing to install.
- **Windows 10 (version 1809 or newer) and 11:** install the free
  [HEIF Image Extensions](https://apps.microsoft.com/detail/9pmmsr1cgpwg) and an HEVC decoder: the
  [HEVC Video Extensions](https://apps.microsoft.com/detail/9nmzlz57r3t7) ($0.99), or, if your PC maker provides it,
  the free [HEVC Video Extensions from Device Manufacturer](https://apps.microsoft.com/detail/9n4wgh0z6vhq). On a
  Windows "N" edition, add the Media Feature Pack first (Settings > Apps > Optional features).
- **Linux:** install libheif 1.12 or newer with its HEVC decoder:
  - Ubuntu 24.04+, Debian 13+: `sudo apt install libheif1 libheif-plugin-libde265`
  - Ubuntu 22.04, Debian 12: `sudo apt install libheif1`
  - Fedora (its own libheif has no HEVC decoder): enable RPM Fusion free
    (`sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm`),
    then `sudo dnf install libheif-freeworld`
  - Arch, Manjaro, EndeavourOS: `sudo pacman -S --needed libheif libde265`
  - openSUSE (its libheif has no HEVC decoder): add the
    [Packman repository](https://en.opensuse.org/Additional_package_repositories#Packman) and install `libheif1`
    and `libheif-ffmpeg` from it
  - Anything else: libheif 1.12 or newer with an HEVC (libde265) decoder from your distribution
- **AVIF:** works everywhere, with no install (a bundled AV1 decoder, rav1d).

Without a decoder, HEIC photos are still found, catalogued, de-duplicated as exact copies and exported; they show
"No HEIC decoder on this system" instead of a preview, and the scan summary says how to enable previews. After the
install, restart PhotoSquirrel and rescan: only those photos are read again, and they get previews and are matched
to their resized or re-exported JPEG copies.

### What's new in 0.7.0

- **Two drives that mount at the same place are no longer mixed up (macOS and Windows).** PhotoSquirrel now records
  which volume a folder is on, as it already did on Linux. If another drive is mounted where one of your sources
  was, that source stays offline and says "Another drive is at this path": nothing of the other drive is scanned
  and none of your photos is marked missing. Folders added with an older version record their volume at their next
  scan. The Sources list shows each drive's label and when an offline drive was last seen.
- macOS and Windows now know whether a drive is an SSD, a hard disk or a network share when a scan starts, so a hard
  disk is read by fewer readers from the first second.
- **A folder that cannot be read no longer makes its photos "missing".** If a rescan cannot open a folder (a
  permission change, a cable or share that hiccups), the photos already catalogued under it stay exactly as they
  were: not missing, same duplicate groups, same best copies. The scan summary names the folders that were not read;
  scan again once they can be read, and photos that are really gone are marked missing then. A scan whose results
  could not be compared with, or written to, the catalog is now shown as incomplete and can be resumed, instead of
  looking finished.
- **Export no longer waits for an unplugged drive when the same file is on a connected one.** If the best copy of
  a photo is on a drive that is not connected and a byte-identical copy is on one that is, the export reads that
  copy; the library file is the same and nothing is copied twice when the drive returns. The plan says how many
  files are read this way and which drives to connect for the rest, by their label. A lesser (resized or re-saved)
  copy is never exported instead, pairs stay whole, and videos over 256 MB still wait for their own drive. The
  Duplicates view now marks copies that are on a drive that is not connected.
- **Several folders of one drive no longer compete.** Folders added separately from the same drive are now read
  by one set of readers, one folder after the other, instead of one set each; on a hard disk the sets made each
  other seek. The second folder's row shows no readers until the first is done. Folders on different drives are
  still read at the same time.

- **"Is this drive safe to wipe?" has an answer.** Under every source, the Sources view now says how many of its
  photos exist nowhere else, how many are also on which other drive (connected or not) and how many are already in
  the library, before any export and without reading the drive. "Safe to wipe" is said only when every photo on the
  drive has a verified copy in the library; identical copies on other drives are named separately, and a resized
  copy elsewhere never counts as a copy of an original. *Show the photos only on this drive* opens them in the
  Library. On the command line: `photosquirrel-cli sources summary`.

- **Backups of what was already scanned go much faster.** A file whose exact bytes PhotoSquirrel has already
  analysed on another drive or in another folder is still read in full and compared, but no longer decoded a second
  time: it takes the preview and the look-alike fingerprint of the copy already known. Its dates and its place in
  folders stay its own. In our measurement a drive of byte copies of 12-megapixel JPEGs scanned 12 times faster.

### What's new in 0.6.1

- **Updates arrive gradually, and there is a beta channel.** A new release is offered to a few installations first
  and to everyone within about five days; **Check for updates** gets it at once. Settings → General → Updates has an
  **Update channel**: Beta gets early versions at once, and may have faults. A beta check is two requests that carry
  nothing about you.
- **A reconnected drive shows up online again.** If a network drive or USB-C drive was away when you started
  PhotoSquirrel, its source stayed offline even after you plugged it back in. Now **Refresh** in the Sources
  header (and "Refresh sources" in the command palette) checks again, and PhotoSquirrel checks by itself when you
  come back to its window while a source is offline. Nothing is scanned or changed by it.

### What's new in 0.6.0

- **Stacks of similar shots.** Bursts and near-identical frames taken seconds apart are stacked in **Duplicates >
  Stacks** (press **T**), so you review a moment once. Each stack's best shot is marked **Best of**: the sharpest,
  then the best exposed. Pick another with a number key; take a shot out with **S**. Stacks never change a group or
  a file.
- **You decide how aggressive.** **Within** (1-60 s) and **Similarity** (Strict, Balanced, Loose) are in the Stacks
  header and in **Settings > Review**, and recount the stacks at once.
- **Best of in the Library and in exports.** A **Best of** filter shows one shot per stack. Export can copy the best
  of each stack only, or everything plus a `Best of/` folder. Shots left out are reported as not picked and are
  never cleaned up; nothing is deleted.
- **From the command line:** `stacks list`, `stacks pick`, `stacks take-out` and `export run --best-of only|both`.

### What's new in 0.5.2

- **Keep none of a duplicate group.** In Duplicates, press **E**, or use **Exclude group…** to add a reason, when
  you want no copy of a photo at all. Every copy is left out of the library and marked "excluded by you", the group
  counts as reviewed, and the next group opens. It stays out even if a later scan finds a better copy. Nothing is
  deleted or moved: **Undo** right away, or **Include again** later, puts it back. From the command line:
  `groups exclude <group>` and `groups include <group>`.

### What's new in 0.5.1

- **See how much review is left.** The Duplicates list opens with a card showing the groups left to review, and the
  sidebar counts down as you mark groups reviewed, with a check mark when you are done.
- **Review only what you care about.** If you use AI insights, the Duplicates list has the same AI filters as the
  gallery: people, children, pets, a category, or groups not described yet. The progress card adds "Matching: 4 of
  12 reviewed", and **R** moves to the next matching group. In AI Review, **Review duplicates of these** opens the
  duplicates of what you filtered there. The AI still never decides what is kept. `photosquirrel-cli groups list`
  takes the same filters.
- **Similar shots explain themselves.** The first time you open Similar shots, a short note says how they are found,
  with the actual limits, and which shots are not listed. Every pair says why it was kept apart in plain words, for
  example "Look the same, but taken 41 s apart".
- **Faster on big libraries.** After you mark a group reviewed, change a filter, or a new AI description arrives, the
  Duplicates list refreshes in about 50 ms instead of up to a second on a 1M-file catalog.
- **Fixed:** the "In this group" lines in "Why this copy" no longer run past the panel's edge.
- **Videos in the loupe.** A video now opens as a sharp, full-size frame with a play mark and its duration, instead
  of a blurry thumbnail under "Large preview unavailable (video)". Without ffmpeg, the loupe says why, as the grid
  does.
- **Open in player.** Press **O** in the loupe, or use the play button on a video copy in the inspector, to watch
  the video in your system's default player. PhotoSquirrel does not play videos itself (ADR-0134).
- **btrfs sources.** Folders on btrfs subvolumes (Fedora, openSUSE, Manjaro) are now identified: their drive's
  UUID and SSD or HDD type are recorded, so scans start with the right number of readers and an unplugged drive is
  recognised. Sources added before this release pick it up at their next scan.

### What's new in 0.4.0

- **PhotoSquirrel keeps itself up to date, if you want it to.** It asks once whether to check for updates;
  nothing is sent before you answer. A check downloads one small signed file from GitHub and sends nothing about
  you. Updates download in the background, are checked against the project's signature, and install when you
  quit, never during a scan, export or cleanup. If a new version cannot start, the previous one is put back by
  itself. The Debian package gets the verified `.deb` and the `apt` command; the archives get a link. See
  "Updates" below. This is the last version you need to download by hand.
- **The macOS app is signed and notarized.** It opens without the "damaged" warning or any Terminal command.
- **Pause and cancel answer faster.** A scan stops within a few hundredths of a second instead of up to a quarter
  of a second, also in the middle of a JPEG, and nothing it already read is lost.

### What's new in 0.3.1

- **Adding a big folder no longer seems to freeze.** The folder shows at once as "Adding <folder>…" in the status bar,
  and as an "Adding…" row in the source list where it is shown, whichever way you add it (Sources, the Library,
  Ctrl+O, the first-launch screen or the command palette), and its scan starts straight away. Adding no longer reads
  the folder twice: it used to walk the whole tree and read up to 64 of its files (about 1.3 GB on a large drive)
  before the scan even started; the first scan now records the drive's fingerprint from what it reads anyway. The
  status bar follows the scan from every add path and says "Walking folders" while it lists the folder. A folder added
  while a scan runs is queued ("Queued, scans next"; "then 1 more source" in the status bar) and scanned next, without
  rescanning the folder that just finished; whenever a folder has never been scanned, the Sources view's main button
  scans only the new ones. A new setting, **Scan new sources right away** (on by default), lets you add folders now
  and scan them later.
- **Large catalogs stay quick to open after the update.** Upgrading a catalog of hundreds of thousands of photos
  writes a temporary file of a gigabyte or more beside it, which every later launch would have read before showing the
  gallery (about 0.7 s more on a million photos). PhotoSquirrel now folds that file back into the catalog in the
  background, once the app has been open for about 15 seconds, and keeps it small after every scan, so later launches
  are as quick as before.
- **Videos get their poster frames after you install ffmpeg.** Videos catalogued without ffmpeg showed "needs a
  poster-frame tool" for good; now **Fill in previews** (or the next rescan) gives each of them its frame once
  ffmpeg is on your PATH or set in Settings, with no restart: up to two ffmpeg calls per video (at most 10 s each;
  the second at the clip's start when the first finds no frame), two calls at a time (one on a hard disk or network
  share, also while a scan analyses new videos), none of its bytes read by PhotoSquirrel, nothing else about it
  changed. A video ffmpeg cannot read shows "poster frame failed" with ffmpeg's error instead of asking you to
  install what you have, and is not tried again on every run; a call that times out, or whose drive is unplugged,
  leaves the video waiting instead. **Try again** in the "Why no preview?" dialog (`photosquirrel-cli previews fill
  --reason poster_failed`) runs ffmpeg once more on such videos and says how many; without ffmpeg it shows how to
  install it.
- **Adobe RGB and wide-gamut photos look right.** Canon `_MG_` JPEGs and the previews of their CR2s, recorded in
  Adobe RGB, no longer look flat next to their `IMG_` neighbours: thumbnails, the filmstrip and the loupe are
  converted to sRGB, as are JPEGs with an embedded colour profile (an iPhone's Display P3 JPEG). The inspector names
  the colour space ("Colour: Adobe RGB (1998)"). Duplicate grouping does not change: matching still looks at the
  photo as recorded. The first rescan after updating reads the first 256 KB of each catalogued file whose name
  starts with `_` once, and makes the thumbnail again of those in Adobe RGB: from a RAW's embedded preview (its
  sensor data is not read), from a JPEG read once in full; nothing else is read. The scan summary says how much it
  read. Large previews are made again the first time they are viewed. Files are exported unchanged, as always.
  HEIC, AVIF, TIFF, PNG and WebP colour profiles are not applied yet.
- **A RAW file cut short, for example by a card pulled while writing, is shown as damaged and counted, not as
  "not supported yet".** The scan summary, the run summary and the completion report ("100% accounted for, 1
  damaged") name such files and say to keep the original card until you have checked them; they are still
  catalogued and copied as is, never grouped with their camera JPEG, and cleanup never moves them. A RAW from a
  camera this version does not know says which camera. The first rescan after updating reads each RAW that has no
  preview once in full, and checks each RAW that has one for a cut once, reading only its first 64 KB and its
  directories (about 70 KB per file); a RAW found cut loses its preview and is separated from its camera JPEG. Until
  a source is rescanned, cleanup asks you to rescan it first, and before every move it checks a RAW, and the
  library copy that makes a file safe, for a cut again. Not checked for a cut: Minolta MRW, Sigma X3F, Canon CRW,
  the Sony DSLR-A100's ARW and Panasonic RW2 files with a compression other than the usual one; a RAW over 64 MB is
  not labelled damaged by a scan (it has no preview anyway), and cleanup checks it from its directories, so one
  whose directories lie beyond the check's read limits (none of the real files tried) is moved unjudged; and a cut
  that removes only padding at the very end of a file is no cut to the check.
- **Quieter command line:** a scan of a Canon card no longer prints a wall of "No lens definition found in
  database" lines from the RAW decoder; only its errors are shown. `RUST_LOG=warn,nom_exif=error,rawler=warn` brings
  its warnings back for a bug report.
- **SD cards rescan quickly after a remount:** unplugging a FAT or exFAT card (or USB stick) and inserting it again
  no longer makes the next rescan read many of its files again; FAT's whole-hour time shifts after a time-zone change
  (up to 26 hours) are not changes either. So on FAT a photo replaced by one of the same size whose time differs by
  a whole number of hours (or, on FAT and exFAT, lies within the same 2 seconds) is not noticed by a rescan; export
  and cleanup still check every file's content. NTFS drives (ntfs-3g) keep their file ids. The first rescan after
  updating reads nothing new. `sources list --json` shows `stable_file_ids`.

### Upgrading from 0.3.0

Rescan your sources once after the update. That rescan checks every catalogued RAW once for a cut (about 70 KB per
file, a RAW without a preview read once in full) and the first 256 KB of each file whose name starts with `_` for
Adobe RGB, as described above; nothing else is read again. Until a source is rescanned, cleanup asks you to rescan it
first. Videos waiting for ffmpeg get their frames from that rescan or from **Fill in previews**. On a large catalog,
the first launch after the update takes a few seconds longer while the catalog is upgraded, and later launches are as
fast as before. Once 0.3.1 has opened a catalog, 0.3.0 no longer opens it: it says the catalog was written by a newer
PhotoSquirrel and leaves it unchanged.

### What's new in 0.3.0

- **Burst frames are kept apart.** A RAW burst converted to DNG (Adobe's converter drops the first frame's
  `00` sub-second time) could put one frame in the next frame's group, so that frame was never exported. Files that
  record different frames (the DNG's original file name, the Canon file number) are now never one photo, and two
  files that record the same frame still are.
- **TIFF photos** are fully supported: scans, previews and look-matching, including large and tiled TIFFs, in
  bounded memory.
- **HEIC through your system's decoder**, with guidance for your system when a decoder is missing (see above).
- **AVIF** is decoded everywhere by a bundled AV1 decoder.
- **Previews filled in after an install:** once a decoder is available, the next rescan reads only the photos that
  waited for it and gives them previews, perceptual hashes and duplicate matching.
- **Photos without a preview say why:** placeholder tiles show the format and a mark (needs a library, ready to
  fill in, not supported yet, damaged), and "Why no preview?" explains each one. **Fill in previews** reads only
  the files that can get a preview now, such as TIFFs catalogued by 0.2.0 that stayed blank
  (`previews fill` on the command line).
- **Better copies are offered, never copied twice:** when a photo already in your library gets a better copy later
  (a HEIC decoded at last, another keeper you chose, a better copy on a new drive), the export copies nothing for it
  and lists it as a better copy; `export run --upgrade` (or the option in the Export view) copies it beside the
  library copy, which is never removed or replaced.
- **The Excluded view has filters:** every excluded file has one category (yours, an accepted AI suggestion by kind,
  thumbnail caches, graphics, too small, could not be read, not a supported file) with a chip and a count; files
  that are not photos at all are hidden until you ask. Search, sort, List and Grid modes with thumbnails, and put
  back the selection or everything shown in one step (`report excluded` on the command line).

### Upgrading from 0.2.0

Rescan your sources once after the update. The rescan re-reads the headers of RAW files and of the camera files
shot in the same second (read-only, a few hundred KB each), splits any merged burst frames, and lists the
separated frames as pending so the next export copies them. Until that rescan, cleanup asks you to rescan first
and the report marks the affected sources "not confirmed: rescan first". A file already in quarantine whose
group changed is reported as pending, with `cleanup undo` (or Restore) to put it back.

### LGPL components

{{lgpl}} (LGPL-2.1) is linked statically into both programs. Its source is attached to this release as a `.crate`
file (a gzipped tar, also on [crates.io](https://crates.io/crates/rawler)), and the complete source of this
release, with the `Cargo.lock` and Rust toolchain it was built with, is the
[`v{{version}}` tag](https://github.com/szehnder/photosquirrel2/tree/v{{version}}). To relink against a modified
copy, unpack both, point the workspace at your copy with `[patch.crates-io]` and run
`cargo build --profile dist`; `THIRD-PARTY-LICENSES` has the details.

The Linux AppImage also starts with the AppImage runtime (the program that mounts the image), which links libfuse
(LGPL-2.1) statically, together with musl, squashfuse, zstd and zlib. Attached to this release
({{runtime_sources}}): the libfuse source it was built from and the patch the runtime applies to it, and, to relink
the runtime against a modified libfuse, the source of the runtime itself and of squashfuse. The AppImage's
`THIRD-PARTY-LICENSES` names every component of the runtime with its version and license and says how to relink.

### Updates

PhotoSquirrel asks once whether to keep itself up to date; nothing is sent before you answer, and you can change
it in Settings → General → Updates (Automatic, Tell me, or Off). A check, at most once a day, downloads
`update-manifest.json` from this project's GitHub Releases and sends no identifier and nothing about your photos.
Every update is checked against the project's update signature before it is installed. The macOS app, the
Windows installation and the AppImage update themselves when you quit; the Debian package gets the verified
`.deb` and `sudo apt install '<file>'`; the `.tar.gz` and `.zip` archives get a link to the new version.

### First launch

- **macOS:** the app is signed with a Developer ID and notarized by Apple. The first time you open it, macOS only
  asks whether to open an app downloaded from the internet; click **Open**.
- **Windows:** the installer is not code-signed yet, so SmartScreen says it "protected your PC". Click
  **More info → Run anyway**.

### Requirements

- **Linux:** glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, Fedora 36+), a Vulkan driver (Mesa is fine), and
  a Secret Service keyring such as GNOME Keyring or KWallet for saved API keys (optional).
- **x86_64:** a CPU from about 2009 or later (x86-64-v2: SSE4.2 and POPCNT).
- **Optional:** `ffmpeg` on your PATH for video poster frames; [LM Studio](https://lmstudio.ai) with a vision model
  for local AI insights.

PhotoSquirrel never modifies or deletes your source files: it copies the best copies into a library folder you
choose. The optional cleanup moves files that are already safe in your library into a quarantine folder on the same
drive, only after you confirm, and every move can be undone. See the
[README](https://github.com/szehnder/photosquirrel2#readme).

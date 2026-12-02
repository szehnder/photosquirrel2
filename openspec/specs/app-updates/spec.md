# app-updates Specification

## Purpose
Keeps PhotoSquirrel current on macOS, Windows and Linux. The app learns about new versions only with the user's
consent, accepts only updates signed by the project, installs them without interrupting work or touching the user's
photos and catalogs, and puts the previous version back when a new one cannot start.

## Requirements

### Requirement: No update request without an answer
The application SHALL NOT send any update request while the update mode is undecided. Undecided is the state of a new settings file, and of one upgraded from a version without updates, until the user answers the update question.

#### Scenario: Undecided mode sends nothing
- **WHEN** the application starts with an undecided update mode and runs for 48 hours of app time with the update transport recorded
- **THEN** no update request was made and the update status reads "undecided"

### Requirement: Update question asked once
The application SHALL ask the update question once: in onboarding on a first launch, or as a one-time card at the first start after an upgrade from a version without updates. "Keep me up to date" SHALL be preselected and set the mode to automatic. "No thanks" SHALL set it to off. Either answer SHALL be saved, and the question SHALL NOT be asked again.

#### Scenario: Upgraded user asked once
- **WHEN** the application starts on a version-3 settings file, the user chooses "No thanks", and the application is restarted
- **THEN** the card was shown on the first start only, the mode is off, and no update request was made

#### Scenario: Keep me up to date enables automatic updates
- **WHEN** the user accepts the preselected choice on the first-launch update question
- **THEN** the update mode is automatic and the card is not shown on the next start

### Requirement: Check schedule
With mode automatic or notify, the application SHALL make its first update check no earlier than 60 seconds after start. It SHALL then check at most once per 24 hours, counted across restarts from the last completed check, with up to one hour of random delay added. A check SHALL never block the interface.

#### Scenario: First check after 60 seconds
- **WHEN** the application starts with mode automatic and no previous check, with the update transport recorded
- **THEN** no request is made in the first 60 s of app time and exactly one manifest request is made within the following 5 minutes

#### Scenario: At most one check a day across restarts
- **WHEN** a check completed 3 hours ago and the application is restarted with mode notify
- **THEN** no request is made until at least 21 hours later

### Requirement: Nothing about the user is sent
An update check SHALL be one HTTPS GET of a fixed manifest address with no query string, no cookie, no identifier, and no information about the installation, the catalog or the photos; a check on the beta channel SHALL be two such GETs, of two fixed addresses. The user agent SHALL be the product name alone, without a version. A download SHALL send the same headers plus a byte range when resuming.

#### Scenario: Check request carries no identifiers
- **WHEN** a check is made against a recording test server
- **THEN** the request has no query string and no cookie, its user agent is exactly `PhotoSquirrel`, and no request header contains the version, the host name, the user name or a path

### Requirement: Restricted transport
Update requests SHALL use HTTPS with certificate verification. They SHALL follow at most five redirects, and only to HTTPS addresses on the project's release hosts. Any other redirect, plain HTTP, or a response larger than the expected size SHALL fail the request without retrying elsewhere.

#### Scenario: Redirect to an unknown host refused
- **WHEN** the manifest address answers with a redirect to an HTTPS host outside the release hosts, or to plain HTTP
- **THEN** the check fails with "redirect to an untrusted host", that host is never contacted, and the update status shows the failure

#### Scenario: Oversized response cut off
- **WHEN** the manifest response is larger than 64 KiB, or a payload response runs past the size the manifest states
- **THEN** reading stops at the limit and the check or download fails without writing the excess

### Requirement: Signed manifest
The application SHALL accept an update manifest only when the signature carried in the same file verifies over the exact manifest text it carries, against a key built into the application, and its signed comment names the manifest's version. A manifest that is unsigned, carries a bad signature, is signed by another key, or names another version SHALL be rejected, and nothing it lists SHALL be downloaded.

#### Scenario: Tampered manifest rejected
- **WHEN** a manifest's payload SHA-256 is changed after signing, or the manifest is signed by a key that is not built in
- **THEN** the check reports "update manifest signature is not valid", no payload is downloaded, and the status keeps the previous result

#### Scenario: Either built-in key accepted
- **WHEN** one manifest is signed with the first built-in key and another with the second
- **THEN** both are accepted

### Requirement: Only newer versions
The application SHALL offer only a manifest whose version is newer than the installed version and not older than the newest version it has previously accepted, comparing versions by semantic-versioning precedence. A version that has a pre-release part SHALL be offered only when the installed version also has one or the installation is on the beta channel.

#### Scenario: Older or replayed manifest ignored
- **WHEN** version 0.4.2 is installed, 0.4.3 was accepted earlier, and a validly signed manifest for 0.4.1 or 0.4.2 is served
- **THEN** no update is offered and the status reads "up to date"

#### Scenario: Stable install ignores a release candidate
- **WHEN** 0.4.0 is installed and a validly signed manifest for 0.5.0-rc.1 is served
- **THEN** no update is offered

### Requirement: Verified payload
A payload SHALL count as downloaded only when its size and SHA-256 equal the values in the accepted manifest. A partial or mismatching file SHALL never be installed or shown to the user as ready. A mismatching file SHALL be deleted, and the download SHALL be retried at the next check.

#### Scenario: Corrupted download never installed
- **WHEN** the served payload has one byte changed
- **THEN** the download fails with "downloaded update does not match its signature", the file is removed, no update is marked ready, and the next check downloads it again

### Requirement: Resumable bounded download
Downloads SHALL run in the background into the application's own update folder, resume from the bytes already received, start only when free space there is at least three times the payload size, and keep at most one staged update, removing older staged files.

#### Scenario: Interrupted download resumes
- **WHEN** the connection drops after 40% of a payload and the next check runs
- **THEN** the download continues from the received bytes with a range request, and the finished file verifies

#### Scenario: Low disk space defers the download
- **WHEN** free space in the update folder is below three times the payload size
- **THEN** nothing is downloaded and the status says how much space is needed

### Requirement: Installation kind detected
The application SHALL work out how it was installed: AppImage, a macOS app bundle, a Windows per-user installation, a Debian package, a plain archive, or a developer build. It SHALL install updates itself only for an AppImage, a bundle or a per-user installation, and only when it can write to the installed location and the bundle is not translocated or on a read-only volume.

#### Scenario: Installation kinds reported
- **WHEN** the update status is read for fake installations of each kind in temporary folders: an AppImage with its environment, a bundle in a writable folder, a bundle on a read-only path, a translocated bundle, a per-user installation registered for the user, a package-owned path, and a plain unpacked archive
- **THEN** each reports its kind, the first, second and fifth can install themselves, and each of the others gives its reason

### Requirement: Updates for installations it cannot change
For an installation it does not change, the application SHALL show the new version with a link to its release page. For a Debian package it SHALL offer to download and verify the new package, then reveal the file and show the exact install command. It SHALL NOT run a privileged command itself.

#### Scenario: Debian package gets a verified file and a command
- **WHEN** an update is available to a Debian-package installation and the user chooses "Download"
- **THEN** the verified `.deb` is saved as a new file in the user's Downloads folder, revealed, and the command `sudo apt install` with that file's path is shown with a copy button, and no process is started with elevated rights

#### Scenario: Archive installation notified only
- **WHEN** an update is available to a plain-archive installation with mode automatic
- **THEN** a notice names the new version with links to its release notes and download page, and nothing is downloaded

### Requirement: Developer builds never check
A build not made by the release packaging SHALL report the installation kind "developer build" and SHALL never check for updates, even when asked to.

#### Scenario: Developer build refuses to check
- **WHEN** a developer build runs with mode automatic and "Check for updates" is chosen
- **THEN** no request is made and the status reads "updates are off in developer builds"

### Requirement: Installing never interrupts work
An update SHALL be installed only after the application has exited: when the user quits, or through "Restart now". "Restart now" SHALL be unavailable while a scan, export or cleanup is running, and say why. Quitting with a ready update SHALL leave interrupted scans resumable as on any other quit.

#### Scenario: Restart now waits for a scan
- **WHEN** an update is ready and a scan is running
- **THEN** "Restart now" is disabled with "Available when the scan finishes", and it becomes enabled when the scan completes

#### Scenario: Quit installs a ready update
- **WHEN** an update is ready, mode is automatic, and the user quits
- **THEN** the installer starts after the application process has exited, the next start runs the new version, and the catalog and settings are unchanged by the install

### Requirement: Install waits for every program of the installation
The installer SHALL replace files only when no program of that installation (application or CLI) is running. It SHALL wait up to 10 minutes. If they are still running, it SHALL leave the installation unchanged, keep the update ready for the next quit, and record why.

#### Scenario: Running CLI postpones the install
- **WHEN** an install is started while a CLI program of the same installation is running and keeps running for 10 minutes
- **THEN** no installed file has changed, the update is still ready, and the update history records "postponed: PhotoSquirrel is still running"

### Requirement: Install keeps the previous version and checks the new one
Before replacing anything, the installer SHALL keep a complete copy of the installed version. After installing, it SHALL run the new application, and the CLI where the package exposes it (bundle and Windows installation), with `--version`. If one does not print the manifest's version, it SHALL put the kept copy back. The installation SHALL never be left with a mix of the two versions.

#### Scenario: Broken new binary rolled back at install
- **WHEN** a fake installation is updated to a payload whose CLI prints the wrong version
- **THEN** the installed files equal the previous version byte for byte, the update history records the failed check, and the user is told the version they are still on

#### Scenario: Swap is complete or not at all
- **WHEN** the installer is killed at each step of the install of a fake AppImage, bundle and per-user installation, then the install is run again
- **THEN** after every kill the installation is either fully the previous or fully the new version and starts, and the repeated install completes

### Requirement: Failed start restores the previous version
The new version's first starts SHALL be trial starts. A trial succeeds when the window draws its first frame, and on a trial start the catalog SHALL NOT be opened for writing before that. When two trial starts in a row end without success, the next start SHALL restore the kept version, start it, tell the user, and never offer the failed version again, unless the catalog was upgraded past what the kept version opens.

#### Scenario: New version that cannot start is rolled back
- **WHEN** an installed update exits before its first frame on two starts in a row
- **THEN** the third start restores the previous version, which starts and shows "PhotoSquirrel <new> could not start, so <previous> was put back", and that version is not offered again

#### Scenario: Trial start opens the catalog after the first frame
- **WHEN** an installed update starts for the first time on a catalog that needs a migration
- **THEN** the catalog is not opened for writing until the first frame is drawn and the trial is recorded, and is migrated after that

#### Scenario: Successful trial keeps the new version
- **WHEN** the new version draws its first frame on its first start
- **THEN** the trial is recorded as successful, a one-time "Updated to <version>" notice with "What's new" is shown, and the kept copy stays until the next successful update replaces it

### Requirement: Guarded manual rollback
The user SHALL be able to go back to the kept previous version from Settings or the CLI. This SHALL be refused, with the reason, when the catalog has been upgraded past the newest catalog format the previous version opens.

#### Scenario: Rollback refused after a catalog upgrade
- **WHEN** the new version has migrated the catalog to a format newer than the kept version supports and rollback is requested
- **THEN** the rollback is refused with "the catalog was upgraded by <new>; <previous> cannot open it", and nothing is changed

#### Scenario: Rollback before a catalog upgrade
- **WHEN** rollback is requested and the catalog format is one the kept version opens
- **THEN** the kept version is restored, starts, and the newer version is not offered again automatically

### Requirement: Updates touch only the installation
The updater SHALL create, replace or remove files only in the installation it updates and in its own update folder; elsewhere it SHALL only create new files in the user's Downloads folder, never replacing one. It SHALL NOT touch any source, library, quarantine, catalog, thumbnail store or settings file.

#### Scenario: User data untouched by install and rollback
- **WHEN** a fake installation is updated and rolled back with a scanned corpus, an exported library and a quarantine present
- **THEN** the trees of every source, the library, the quarantine and the data directory are byte-identical before and after, apart from the update folder

### Requirement: Notify mode
With mode notify, the application SHALL check and show an available update with its notes, and download and install it only when the user chooses "Install and restart" or "Install on quit".

#### Scenario: Notify mode waits for the user
- **WHEN** a newer version is published and mode is notify
- **THEN** a notice shows the version, its "What's new" shows the notes, no payload is downloaded until the user chooses to install, and then the install proceeds as in automatic mode

### Requirement: Off mode and manual checks
With mode off, the application SHALL never check on its own. "Check for updates" SHALL make one check whatever the mode, and report the result: up to date, available, or the failure.

#### Scenario: Manual check with mode off
- **WHEN** mode is off and the user chooses "Check for updates"
- **THEN** exactly one manifest request is made, the result is shown, and no further request is made in the next 48 hours of app time

### Requirement: Clear update notices
Every update notice SHALL name the versions involved. A failure SHALL say in plain words what failed, that the user is still on their version, and where the details are. Scheduled checks that fail SHALL show nothing until three days in a row have failed.

#### Scenario: Offline user is not nagged
- **WHEN** scheduled checks fail for lack of network on two consecutive days
- **THEN** no notice is shown, and Settings shows the last failure and the time of the last successful check

#### Scenario: Failed install explained
- **WHEN** an install is rolled back
- **THEN** the next start shows "Couldn't install PhotoSquirrel <new>. You're still on <current>." with a Details action that opens the update history

### Requirement: Release notes behind What's new
A notice of an offered version SHALL be one plain line that names the version and what happens next, without the release notes. Its "What's new" SHALL show that version's notes in the app, formatted with bold headlines and no Markdown markers, from the manifest already checked and without a request, with a link to the release page.

#### Scenario: Notes shown in the app, not in the notice
- **WHEN** an update is ready and the user chooses "What's new" on its notice
- **THEN** the notice reads "PhotoSquirrel <version> is ready. It installs when you quit." with no notes under it, and a dialog titled "What's new in PhotoSquirrel <version>" shows each bullet of the notes as plain text with its headline bold, opens the release page from its footer, makes no request, and closes back to the notice

### Requirement: Urgent updates
A manifest marked urgent SHALL be shown as a banner that stays until it is acted on or dismissed, even in notify mode. Urgency SHALL NOT change what is downloaded or when it is installed.

#### Scenario: Urgent notice persists
- **WHEN** an urgent update is available with mode notify and the user dismisses nothing
- **THEN** the banner is shown on every start until the update is installed or dismissed for that version

### Requirement: Update history
The application SHALL record each check, download, install, trial, rollback and failure, with time and versions, as lines in a history file in its update folder that the user can read. It SHALL keep the last 200 entries.

#### Scenario: History records an update's life
- **WHEN** a check, download, install and successful trial complete
- **THEN** the history file has one line for each in order, with versions and times, and the CLI's update status lists the last ones

### Requirement: Signed bundles keep their signer
When the installed macOS bundle is signed with a Developer ID, the application SHALL install a new bundle only when its code signature verifies strictly and its Team ID equals the installed bundle's. Otherwise it SHALL refuse the update and keep the installed version.

#### Scenario: Bundle from another signer refused
- **WHEN** a signed fake bundle is offered a payload that passes the manifest checks but is ad-hoc signed or signed with another Team ID
- **THEN** the install is refused with "the update is not signed by the same developer", the installed bundle is unchanged, and the version is skipped

### Requirement: Blocked bundle swap falls back
When the operating system refuses to let the application replace its own bundle, the application SHALL keep the installed version unchanged, and offer the verified update in the downloads folder with instructions to replace the app by hand. It SHALL ask once, not on every quit.

#### Scenario: Refused swap falls back to a manual install
- **WHEN** the bundle swap of a fake bundle fails with a permission error
- **THEN** the installed bundle is unchanged, the verified update is saved to the downloads folder and revealed, and further quits do not retry that version

### Requirement: Rollout schedule
The application SHALL read an optional `rollout` from a verified manifest: a start time and one to eight steps, each a number of hours after the start and a percentage. The percentage in force SHALL be that of the last step whose time has come. A manifest without a rollout SHALL count as 100 percent. A rollout that breaks these rules SHALL fail the check as a manifest that cannot be read.

#### Scenario: Percentage follows the schedule
- **WHEN** a manifest's rollout starts at time T with the steps 5% at 0 h, 25% at 48 h and 100% at 120 h, and it is evaluated at T-1 h, T+1 h, T+47 h, T+48 h and T+121 h
- **THEN** the percentages in force are 5, 5, 5, 25 and 100

#### Scenario: Manifest without a rollout reaches everyone
- **WHEN** a verified manifest for a newer version has no rollout and a scheduled check runs on an installation whose bucket is 99
- **THEN** the version is offered

#### Scenario: Malformed rollout rejected
- **WHEN** a validly signed manifest carries a rollout with a percentage of 140, with steps out of time order, with a percentage that falls, with no step at hour 0, with no step at all, or with nine steps
- **THEN** each check fails with "the update manifest cannot be read", nothing is offered, and an earlier offer is unchanged

### Requirement: Rollout bucket
Each installation SHALL keep a random rollout seed in its update state, drawn once from the operating system's random source. Its bucket for a version SHALL be a number from 0 to 99 computed from the seed and that version: the same for one version every time, and unrelated between versions. The seed and the bucket SHALL NOT be sent, logged or stored anywhere else.

#### Scenario: Bucket is stable for a version and differs between versions
- **WHEN** the buckets for versions 0.5.1 and 0.5.2 are computed twice, with the update state reloaded in between, for 10,000 generated seeds
- **THEN** every seed gives the same bucket for the same version both times, between 3% and 7% of the seeds have a bucket below 5 for each version, and fewer than 1% have a bucket below 5 for both

#### Scenario: Rollout adds nothing to a request
- **WHEN** two installations on the stable channel with different seeds each make a check against a recording test server that serves a manifest with a rollout
- **THEN** their requests are identical byte for byte, and neither seed or bucket appears in a request, a log line or the update history

### Requirement: Gradual automatic offers
A scheduled check SHALL offer a version that has a rollout only when the installation's bucket for that version is below the percentage in force. Otherwise it SHALL report "up to date", download nothing, and decide again at each later check.

#### Scenario: Installation outside the first step waits
- **WHEN** a version rolls out at 5% from the start and 100% after 120 h, and an installation whose bucket is 40 makes scheduled checks 1 h and 121 h after the start
- **THEN** the first check offers nothing and downloads nothing, and the second offers the version

#### Scenario: Installation inside the first step is offered at once
- **WHEN** the same manifest is checked 1 h after the start by an installation whose bucket is 3
- **THEN** the version is offered and handled like any available update

### Requirement: Rollout time comes from the check
The time used to evaluate a rollout SHALL be the date the release host states in its first response to the check, not the computer's clock. When that response states no readable date, or one more than a day from the computer's clock, the time since the start SHALL be taken as the time since this installation first saw the version, so a clock set ahead gains nothing.

#### Scenario: Clock set ahead gets nothing early
- **WHEN** the computer's clock is 30 days ahead, the response's date is 1 h after the rollout's start, and the installation's bucket is 40 with 5% in force for the first 120 h
- **THEN** a scheduled check offers nothing

#### Scenario: Response without a date
- **WHEN** the response states no date, the computer's clock is 30 days ahead of the rollout's start, and this installation first saw the version 1 h ago with a bucket of 40 and the same schedule
- **THEN** a scheduled check offers nothing, and a scheduled check 120 h after the first sighting offers the version

#### Scenario: Date far from the clock is ignored
- **WHEN** the rollout began 30 days before the computer's clock says it is now, the response's date is that old, and the installation's bucket is 40 with 5% in force for the first 120 h
- **THEN** a scheduled check offers nothing, and one 121 h after the first sighting offers the version

### Requirement: Manual check skips the ramp
"Check for updates", in the application or the CLI, SHALL offer a newer version whatever the installation's bucket, unless its rollout is paused or the version is withdrawn. A version offered this way SHALL stay offered at later scheduled checks.

#### Scenario: Manual check offers a version outside the bucket
- **WHEN** an installation whose bucket is 40 chooses "Check for updates" while 5% is in force, and a scheduled check runs a day later with 5% still in force
- **THEN** the manual check offers the version, and it is still offered after the scheduled check

### Requirement: Urgent releases skip the ramp
A manifest marked urgent SHALL be offered as if the percentage in force were 100, unless its rollout is paused.

#### Scenario: Urgent release reaches every bucket
- **WHEN** an urgent manifest with 5% in force is found by a scheduled check on an installation whose bucket is 99
- **THEN** the version is offered

### Requirement: Paused rollout
While a rollout's percentage in force is 0, the version SHALL be offered to nobody: not by a manual check, not when urgent, not on the beta channel. An offer of it that is not yet installed SHALL be held: nothing is downloaded or installed, a staged payload is kept, and the status says the version is paused. The offer SHALL continue when a later manifest raises the percentage.

#### Scenario: Pause holds a staged update
- **WHEN** an installation has 0.5.1 staged to install on quit, a check accepts a higher revision of the 0.5.1 manifest whose rollout is 0%, and the user quits
- **THEN** 0.5.1 is not installed, the staged file is still there, and the status reads "PhotoSquirrel 0.5.1 is paused by its publisher"

#### Scenario: Resume continues the held offer
- **WHEN** a later check accepts a still higher revision of the 0.5.1 manifest with 100% in force, and the user quits
- **THEN** 0.5.1 is installed from the staged file without a new download

#### Scenario: Manual check during a pause
- **WHEN** the newest manifest's rollout is 0% and the user chooses "Check for updates"
- **THEN** nothing is offered and the result names the paused version

### Requirement: Manifest revision
A manifest MAY carry a signed revision number, counted as 0 when absent. For the newest version the installation has accepted, a manifest with a lower revision than the one accepted SHALL be ignored and change nothing. One with a higher revision SHALL replace what is stored for that version, its rollout included.

#### Scenario: Replayed earlier revision ignored
- **WHEN** an installation accepted revision 2 of the 0.5.1 manifest, which is paused, and a validly signed revision 1 with 100% in force is then served
- **THEN** nothing is offered, the stored revision is still 2, and the check reads "up to date"

#### Scenario: Higher revision widens the ramp
- **WHEN** an installation whose bucket is 40 saw revision 0 of a manifest with 5% in force, and a scheduled check then finds revision 1 with 100% in force
- **THEN** the version is offered

### Requirement: Withdrawn versions
A verified manifest MAY list withdrawn versions. The application SHALL honour the list of every verified manifest, whatever that manifest's own version: a withdrawn version SHALL never be offered, not by a manual check either, and an offer or staged payload of it SHALL be dropped. The list SHALL NOT cause an installed version to be removed, replaced or downgraded.

#### Scenario: Withdrawal drops a staged update
- **WHEN** an installation of 0.5.0 has 0.5.1 staged, and a check finds the 0.5.0 manifest at revision 1 listing 0.5.1 as withdrawn
- **THEN** the staged file is removed, nothing is installed at quit, a manual check does not offer 0.5.1, and 0.5.2 is offered once it is published

#### Scenario: Withdrawal leaves a copy that saw the bad version where it is
- **WHEN** an installation of 0.5.0 saw 0.5.2 while it was the latest release, and the latest release is then 0.5.1 with 0.5.2 withdrawn
- **THEN** the copy is not offered 0.5.1, its newest accepted version stays 0.5.2, and a copy that never saw 0.5.2 is offered 0.5.1

#### Scenario: Withdrawal never downgrades
- **WHEN** an installation running 0.5.1 accepts a manifest that lists 0.5.1 as withdrawn
- **THEN** no file of the installation changes and no version is installed

### Requirement: Notice on a withdrawn installed version
When the installed version is listed as withdrawn, the application SHALL show a notice, once per version and dismissible, that names the version, says that a corrected version will be installed as soon as it is published when automatic updates are on and offered otherwise, and offers the guarded "Go back to <previous>" when a previous version is kept.

#### Scenario: Installed withdrawn version shows a notice
- **WHEN** an installation running 0.5.1 with 0.5.0 kept accepts a manifest that lists 0.5.1 as withdrawn, and is restarted after the notice is dismissed
- **THEN** the notice names 0.5.1 and offers "Go back to 0.5.0", it says a corrected version will be installed with automatic updates on and offered with Tell me or Off, and it is not shown again after the restart

### Requirement: Update channels
The application SHALL have a stable and a beta update channel. On stable, a check SHALL request the stable manifest address only. On beta, it SHALL also request one fixed beta manifest address on the same host, apply every manifest rule to both, and use the manifest with the newer version, then revision. Beta SHALL accept versions with a pre-release part and SHALL treat a rollout that is not paused as 100 percent.

#### Scenario: Stable channel never requests the beta address
- **WHEN** an installation on the stable channel runs for 48 hours of app time with the update transport recorded
- **THEN** every request is for the stable manifest address or a payload, and none is for the beta address

#### Scenario: Dark release reaches beta only
- **WHEN** the stable address serves 0.5.0 and the beta address serves 0.5.1 with 5% in force, and installations of 0.5.0 with a bucket of 99 check on each channel
- **THEN** the beta installation is offered 0.5.1, and the stable installation reads "up to date"

#### Scenario: Beta channel accepts a release candidate
- **WHEN** the beta address serves a validly signed manifest for 0.6.0-rc.1 and an installation of 0.5.0 on the beta channel checks
- **THEN** 0.6.0-rc.1 is offered

#### Scenario: Beta address unavailable
- **WHEN** the beta address answers 404 and the stable address serves a newer version to an installation on the beta channel
- **THEN** the stable version is offered and the status notes that the beta check failed

#### Scenario: Beta check carries no identifiers
- **WHEN** an installation on the beta channel checks against a recording test server
- **THEN** exactly two manifest requests are made, each without a query string, a cookie or a header naming the version, the channel, the seed or the bucket

### Requirement: Rollout never widens trust
Rollout, revision, withdrawal and channel rules SHALL only remove offers. A version SHALL be offered only when the signature, version-order and payload rules would allow it without them. None of these fields SHALL make the application install a version that is not newer than the installed one, accept a manifest no built-in key signed, or contact a host outside the release hosts.

#### Scenario: Beta channel keeps the signature and version rules
- **WHEN** the beta address serves a manifest signed by a key that is not built in, and then a validly signed, urgent manifest with 100% in force for a version older than the installed one
- **THEN** the first check reports "update manifest signature is not valid", the second reads "up to date", and nothing is downloaded

### Requirement: Rollout shown in the update status
The update status, in Settings and the CLI, SHALL show the channel. For a newer version this installation is not offered yet, it SHALL say that the version is rolling out and that "Check for updates" gets it now, or that it is paused. It SHALL NOT show the seed or the bucket, and SHALL NOT call a version paused unless its percentage in force is known to be 0.

#### Scenario: Unknown time does not read as a pause
- **WHEN** a manifest's schedule has 0% at hour 0 and a ramp after it, and the check has neither a usable date nor a first sighting of that version
- **THEN** the status says the version is rolling out, and a schedule of a single 0% step still reads as paused

#### Scenario: Status names a version that is rolling out
- **WHEN** a scheduled check on the stable channel finds 0.5.1 with 5% in force on an installation whose bucket is 40, and the update status is read
- **THEN** it shows the channel "stable" and "PhotoSquirrel 0.5.1 is rolling out; Check for updates gets it now", and contains neither the seed nor the bucket

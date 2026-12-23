## ADDED Requirements

### Requirement: Volume identified on macOS and Windows
On macOS and Windows a source SHALL record the identifier, the label, the filesystem type and the device class of the volume its root is on, as on Linux, without starting another program and without opening or writing any file of the source. A volume the system gives no identifier for SHALL be recorded without one.

#### Scenario: Volume of a folder identified on macOS and Windows
- **WHEN** the volume of a folder on a local disk is looked up on macOS or Windows
- **THEN** it has an identifier, a filesystem type and a device, and looking it up again gives the same identifier

#### Scenario: Two disk images at one mount point are two volumes
- **WHEN** two disk images with different labels are mounted one after the other at the same folder
- **THEN** each reports its own identifier and its own label, and the same image mounted again reports the identifier it had

### Requirement: Another drive at a source's path is not that source
A source whose recorded volume identifier differs from the identifier of the volume now at its root SHALL be offline, on every platform, and SHALL be reported as having another drive at its path so that a re-link can be offered. It SHALL go online again when its own volume is back.

#### Scenario: Another drive at the same path is refused
- **WHEN** a source's root is a folder on a volume with another identifier than the recorded one and the sources are refreshed
- **THEN** the source is offline and reported as another drive at its path, and once the recorded volume is back a refresh reports it online without that mark

#### Scenario: Real second drive at the mount point is refused
- **WHEN** a source is added on a mounted disk image, that image is unmounted and another image with the same folders is mounted at the same place
- **THEN** a refresh reports the source offline with another drive at its path, and after the first image is mounted there again a refresh reports it online

### Requirement: Sources report the volume label and when they were last seen
A source SHALL report its volume's label, when the volume has one, and the time its root was last found online. The time SHALL be recorded when a scan starts on the source, when it is re-linked and when a refresh finds it online, and SHALL NOT advance while the source is offline. Neither SHALL need a change of the catalog's format.

#### Scenario: Label and last seen reported
- **WHEN** a source is added and scanned
- **THEN** it reports the label its volume has and a last-seen time not earlier than the start of the scan

#### Scenario: Last seen does not advance while offline
- **WHEN** a scanned source's root goes away and the sources are refreshed later
- **THEN** the source is offline and its last-seen time is the one recorded while it was online

#### Scenario: Label with separators survives storage
- **WHEN** a volume label contains a semicolon, a percent sign or an equals sign
- **THEN** the stored source reports the same label and its device class and file-id facts are unchanged

#### Scenario: Sources row shows the volume label and last seen
- **WHEN** the Sources view lists an offline source with a volume label and a last-seen time, and another whose path holds another drive
- **THEN** the first row names the label and how long ago the drive was seen, and the second says another drive is at this path and offers the re-link

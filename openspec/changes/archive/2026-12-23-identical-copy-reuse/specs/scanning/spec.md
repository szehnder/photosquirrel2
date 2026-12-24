## ADDED Requirements

### Requirement: Byte-identical files are not decoded twice
When a file's full content identity is already catalogued by a file that was analysed to the end with a real preview, the scan SHALL give the file that file's perceptual hashes and the preview stored for those bytes instead of decoding it, and SHALL NOT call the poster-frame tool for a video whose poster frame is stored. The file SHALL still be read once in full, and the row written SHALL equal the row a decode would have written. The run summary SHALL count the files that took over an analysis.

#### Scenario: Identical copy takes over the analysis
- **WHEN** a source is scanned whose photos are byte copies, under other folders and names, of photos of a source scanned before, beside one photo of its own
- **THEN** every copy is counted as taken over, has the hashes of its original and a real preview, no second preview is stored, its own photo is decoded, every row and its metadata equal those of a scan that decodes every file, and an unchanged rescan reads nothing

#### Scenario: Copy of a video takes its poster frame
- **WHEN** a source holds a copy of a video whose poster frame is stored, and a video of its own
- **THEN** the poster-frame tool is called for its own video only, and both end with a poster frame

#### Scenario: Copy takes the shot quality score
- **WHEN** a copy of a scored photo is scanned
- **THEN** the copy has the score of the original's row

#### Scenario: Identical backup scan within budget
- **WHEN** the benchmark scans a source of byte copies of an already scanned source
- **THEN** the time per file is reported as the `rescan-identical-backup` measurement and is within its budget, with the same scan decoded reported beside it

### Requirement: Only a current, complete analysis is taken over
An analysis SHALL be taken over only from a file analysed to the end with a real preview made from the asking file's colour space, not waiting for a decoder or a retry, with perceptual hashes of the current version for a still, and only while the preview store holds that preview. A file identified by samples SHALL never give or take an analysis. Otherwise the file SHALL be decoded as if no copy were catalogued.

#### Scenario: Only a current complete row is taken over
- **WHEN** the catalogued file's row has hashes of another version or none, a colour space that is unknown, unchecked, unconverted or another one, waits for a decoder or a retry, has a placeholder, is not analysed to the end, or is identified by samples
- **THEN** it is not taken over, while the row of a freshly analysed photo is

#### Scenario: Copy of a file without a preview is decoded itself
- **WHEN** a copy of a file that waits for a decoder is scanned
- **THEN** nothing is taken over, and the copy is analysed and waits for the decoder too

#### Scenario: Copy whose preview is not stored is decoded
- **WHEN** the preview store no longer holds the preview of a catalogued photo and a copy of it is scanned
- **THEN** the copy is decoded and its preview is stored

### Requirement: A copy keeps what its own path and header say
A file that takes over an analysis SHALL get its metadata from its own header and its capture date from its own path and file time, by the rules that apply to every file, and its class from its own probe and path.

#### Scenario: Copy keeps the dates of its own path
- **WHEN** a photo without an embedded date lies in an undated folder on one source and its copy in a dated folder on another
- **THEN** the original is dated by its file time and the copy by its folder, and a copy of a photo with an embedded date keeps that date and its camera

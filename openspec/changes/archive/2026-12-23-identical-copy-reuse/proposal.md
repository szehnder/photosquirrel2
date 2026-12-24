# Proposal

## Why

A backup drive is mostly files the catalog has already seen on another drive. Today every one of them is decoded
again: the analysis reads the file, computes its content identity, decodes it, hashes the pixels and encodes a
thumbnail, and then the thumbnail store keeps the pixels it already had for that content. The decode is most of the
cost of a scan (1.65 ms of wall time per 12 MP JPEG on 17 workers on the development Mac) and, for a file whose
bytes are already analysed, all of it is wasted.

## What Changes

- When a file's **full** content identity is already catalogued by a row that was analysed to the end with real
  preview pixels, the file takes that row's perceptual hashes and the preview already stored for those bytes, and is
  not decoded. For a video this is the stored poster frame: the poster-frame tool is not called.
- Only a current, complete row is taken over: not one waiting for a decoder or for a retry, not one with a
  placeholder, not one whose hashes are of another version, not one whose preview was made before colour spaces
  were read or from another colour space, and never across a sampled identity. The preview must really be in the
  store. Otherwise the file is decoded as before.
- Everything read from the file itself stays the file's own: its metadata is read from its own header, and its
  capture date is resolved with its own path and file time (folder dates, ADR-0069), as before. Its class is decided
  from its own probe and path, as before.
- The shot-quality pass at the end of a scan gives files of one content one score: a file takes the score another
  file with the same content already has instead of decoding the stored thumbnail again.
- The run summary counts the files that took over an analysis (`reused`).
- New budget `rescan-identical-backup`: scanning a second source that is a byte copy of one already scanned.

## Out of scope

- Skipping the read: the whole file is still read once, because the full identity is what proves the bytes are the
  same. A sampled identity, a size or a name never is.
- Copying the stored metadata. It is read again from the bytes in hand (see design D3).
- TIFF files the reader decodes while it reads them (ADR-0086): that decode happens before the identity is known.
- Any catalog format change, any change to grouping, keepers or what a rescan re-reads.
- The scan dashboard: it does not show the count.

## Impact

Capability: `scanning`. Crates: `ps-scan` (analysis step, shot-quality pass, run summary, options), `ps-catalog`
(two read queries). Depends on ADR-0008 (thumbnail before `thumbed`), ADR-0010 (one read), ADR-0011 (content
identity), ADR-0012 (hash version), ADR-0016 (one thumbnail per content), ADR-0026 (budgets), ADR-0069 and ADR-0071
(path dates), ADR-0091 and ADR-0098 (waiting for a decoder, failed decodes), ADR-0109 (placeholders and decoder
generations), ADR-0113 (colour), ADR-0114 and ADR-0120 (poster frames), ADR-0135 (shot quality). New: ADR-0144.

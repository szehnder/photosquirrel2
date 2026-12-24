# 0153. A PNG decode honours pause and cancel between rows; a pause wakes a reader waiting for a buffer

- Status: accepted
- Date: 2026-12-24
- Deciders: maintainers
- Amends: [0017](0017-format-support.md) (PNG rows through the `png` crate), builds on
  [0008](0008-resumable-staged-pipeline.md), [0009](0009-threaded-pipeline-with-io-lanes.md)

## Context
ADR-0008 promises that a pause or a cancel takes effect within 250 ms. A JPEG decode asks its stop check every 16
rows and a TIFF decode before every strip or tile, but PNG, GIF, WebP and BMP were decoded by one call of the
`image` crate that nothing interrupts. Measured on the development Mac (release build, three CPU workers, the small
test corpus, the scanner instrumented to log when each busy thread parked after a pause):

- a 2400x1600 PNG (6.5 MB) decoded for 36 ms between two stop checks, a 1632x1224 one for about 15 ms. By
  proportion a 24-megapixel PNG would hold a pause for about a quarter of a second on this machine, longer on a
  slower one (not measured). Of the 21 times a worker was still busy more than 8 ms after a pause or a cancel, 18
  were PNG decodes; the other three were DNG files, 8 to 11 ms.
- the other thread still busy after a pause was a **reader waiting for a buffer slot** (ADR-0009: two buffers per
  reader): it waited on the budget's condition variable for up to 20 ms, counted as busy, and neither a pause nor a
  cancel woke it. That wait was the 21 ms that `control-latency-p95` measured on CI runners, and 27 to 31 ms on the
  Mac, where timed waits end late.

Identical-copy reuse (ADR-0144) made the first visible: `control-latency-p95` rose from 21 ms to 44-59 ms on the
Linux runner. The corpus' second drive holds PNG edits among byte copies of the first drive. With the copies costing
nothing, the scan spends its time on that drive inside those PNG decodes, so a pause or cancel triggered at a file
count there lands in one almost every time instead of now and then (docs/performance.md, "Control latency").

## Decision
- **PNG rows are read by the `png` crate directly** (`ps_media::decode::decode_png_with`), configured as `image`
  configures it (the same allocation limit, text chunks read, 16-bit samples kept), with the stop check asked every
  16 rows and once more before the pixels are converted. The finished buffer goes through `image`'s own conversion
  to 8-bit RGBA and the same compositing over white, so the pixels are those of the one-call decode. `png` 0.18 is
  the version `image` 0.25 already builds; it becomes a direct dependency of `ps-media`.
- **What the row path does not read is left to the one-call decode, which decides as before**: interlaced and
  animated PNGs, a buffer above the decode cap, and any file on which the row path fails (so a damaged PNG gets the
  same error text as before, at the cost of a second attempt).
- **A RAW's embedded JPEG preview is decoded with the stop check** of a JPEG decode, and the check is asked once
  more before rawler is tried.
- **A pause or a cancel wakes the readers waiting for a buffer slot**: `Control::on_interrupt` registers a waker,
  the run registers `ByteBudget::wake`, and a waiter that was woken runs its checkpoint (it parks, or gives up on a
  cancel) instead of waiting out its 20 ms. The wake is counted under the budget's lock, so a waiter between its
  check and its wait cannot miss it. The 20 ms stays as the fallback interval.

## Alternatives considered
- **Change the test, not the product** (measure at positions without PNGs, or with reuse off) — the pause a user
  presses while a large PNG decodes waits the same way; the test found a real gap in ADR-0008.
- **Decode PNGs on a helper thread and abandon it on a pause** (as AV1, ADR-0097) — a thread and an accounting
  problem for a decoder that can simply be asked row by row.
- **A stop check through `image`** — its decoders expose no row-wise read in 0.25.
- **Re-implement the conversions** (palette, 16-bit, alpha) to avoid the intermediate buffer — the hashes of
  already catalogued PNGs depend on those pixels; `image`'s own code keeps them identical by construction, and a
  test compares every colour type and bit depth with the one-call decode.
- **A shorter poll in the buffer wait** (2 ms) — wakes eight readers 500 times a second while they wait, and still
  adds latency.

## Consequences
- A pause or cancel reaches a PNG decode within 16 rows. Interlaced and animated PNGs, GIF, WebP and BMP still
  decode in one call; so do rawler's own previews and the conversion, resize and thumbnail encode after any decode
  (about 5 ms for a 2400x1600 PNG on the Mac).
- On the Mac, three CPU workers, 20 alternating pause/cancel trials per run, runs with reuse on and off alternated:
  the p95 fell from 27.9 ms (reuse on) and 30.1 ms (reuse off), medians of 8 runs each (three of them with the
  logging), to 12.1 ms and 12.4 ms, medians of 10 runs each, while another build was running on the machine (single
  runs between 3.5 and 161 ms).
- The decode budget (ADR-0095) and the poster slots (ADR-0120) still wait in 20 ms steps without a wake; no scan in
  the test corpus waits there.

## Revisit when
`image` gains a row-wise or cancellable decode (drop the direct `png` path), or a GIF, WebP or BMP large enough to
hold a pause shows up in a real library.

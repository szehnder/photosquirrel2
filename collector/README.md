# PhotoSquirrel telemetry collector

A single-file Cloudflare Worker (`src/index.ts`) with a D1 database. It receives the opt-in reports described in
[docs/telemetry.md](../docs/telemetry.md) (ADR-0130, ADR-0138):

- `POST /v1/report` (health report) and `POST /v1/crash` (crash report). `204` on success; `400` for anything over
  16 KiB, not JSON, or not matching the schema exactly; `410` for every POST when the `RETIRED` variable is set.
- It stores **counters only**: `counts` (a row per UTC day and combination of documented values, with `n`) and
  `crashes` (a row per fingerprint, one copy of the stack, with `n`). It reads no request header, logs nothing,
  sets no cookie and keeps no address, body or arrival time.

`fixtures/` holds complete request bodies (`report-*.json`, `crash-*.json`) that the Rust tests in
`crates/ps-telemetry` read too, so the client and the collector agree on the schema. Their days are relative to
2027-03-02, which the tests fix as the current date.

## Tests

```
npm ci && npm test
```

The tests run in a local workerd with a simulated D1; they need no Cloudflare account. `npm run typecheck` checks types.

## Deployment

Documented in [docs/releasing.md](../docs/releasing.md). No hostname is configured yet: `wrangler.jsonc` has no route,
no custom domain and a placeholder database id.

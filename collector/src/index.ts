// PhotoSquirrel telemetry collector: a single-file Cloudflare Worker (ADR-0130, ADR-0138; docs/telemetry.md).
//
// Rules this file keeps:
// - It never reads a request header (no address, no user agent, nothing) and never logs.
// - It stores counters only: no address, header, raw body or arrival time. The "day" is the one the sender wrote
//   in the event, and it is checked against the current UTC date only to reject nonsense.
// - A body is accepted only if it matches the schema EXACTLY (closed value sets, no unknown key). Else 400, dropped.

import releases from "../releases.json";

export interface Env {
  DATABASE: D1Database;
  /** The most crash fingerprints kept (default 2000). A NEW fingerprint beyond it is answered 429; known ones still count. */
  CRASH_ROW_LIMIT?: string;
  /** When set (non-empty) every POST is answered 410: the app stops sending until a newer version. */
  RETIRED?: string;
}

const MAX_BYTES = 16384;
const MAX_EVENTS = 50;
const MAX_FRAMES = 64;
const DEFAULT_CRASH_ROW_LIMIT = 2000;
const MAX_RC = 20;

const FAMILY = ["linux", "macos", "windows"];
const DISTRIBUTION = [
  "ubuntu", "debian", "fedora", "arch", "manjaro", "linuxmint", "pop", "opensuse-leap", "opensuse-tumbleweed",
  "elementary", "rhel", "rocky", "almalinux", "centos", "nixos", "endeavouros", "zorin", "other",
];
const ARCH = ["x86_64", "aarch64"];
const KIND = ["appimage", "mac_app", "windows_setup", "deb", "archive"];
const UPDATE_MODE = ["undecided", "automatic", "notify", "off"];
const CHECK_RESULT = ["up_to_date", "available", "failed"];
const DOWNLOAD_RESULT = ["ok", "failed"];
const INSTALL_RESULT = ["ok", "failed", "rolled_back"];
const REASON = [
  "network", "http_status", "untrusted_redirect", "signature", "hash_mismatch", "no_space", "os_refused",
  "version_check", "start_failed", "user", "io", "other",
];
const THREAD = ["main", "scan", "decode", "export", "update", "ai", "other"];

const VERSION = /^\d{1,4}\.\d{1,4}\.\d{1,4}(-rc\.\d{1,3})?$/;
const OS_VERSION = /^\d{1,3}(\.\d{1,3})?$/;
const DAY = /^(\d{4})-(\d{2})-(\d{2})$/;
// The shapes the client rewrites a panic location to (ps_telemetry::crash::rewrite_location): a workspace path, a
// registry crate (`name-1.2.3/...`) or the standard library (`rustc/library/...`). Nothing else is stored.
const LOC_TAIL = "[A-Za-z0-9_.+/-]{1,140}\\.rs:\\d{1,6}:\\d{1,4}";
const LOCATION_SHAPES = [
  new RegExp(`^(?:crates|xtask)/${LOC_TAIL}$`),
  new RegExp(`^[A-Za-z0-9_+-]{1,64}-\\d{1,4}\\.\\d{1,4}\\.\\d{1,4}(?:-[A-Za-z0-9.]{1,16})?(?:\\+[A-Za-z0-9.]{1,16})?/${LOC_TAIL}$`),
  new RegExp(`^rustc/library/${LOC_TAIL}$`),
];
const OFFSET = /^-?0x[0-9a-f]{1,8}$/;

type Obj = Record<string, unknown>;

function isObj(v: unknown): v is Obj {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** The object has every key in `required` and no key outside `required` and `optional`. */
function keysOk(o: Obj, required: string[], optional: string[] = []): boolean {
  for (const r of required) if (!Object.prototype.hasOwnProperty.call(o, r)) return false;
  return Object.keys(o).every((k) => required.includes(k) || optional.includes(k));
}

function oneOf(v: unknown, set: string[]): v is string {
  return typeof v === "string" && set.includes(v);
}

/**
 * A version is accepted when it is plausible: its MAJOR.MINOR.PATCH is a final release in releases.json, or is
 * within the margin above the highest one (the same MINOR with at most `margin.patch` more patches, or the next
 * MINOR with at most `margin.patch` patches); a `-rc.N` has N from 1 to 20. This bounds the number of distinct
 * version values a sender can invent. The table is updated by the release process, before a tag.
 */
const RELEASED = new Set<string>(releases.released);
const HIGHEST = releases.released
  .map((v) => v.split(".").map(Number))
  .reduce((a, b) => ((a[0] - b[0] || a[1] - b[1] || a[2] - b[2]) >= 0 ? a : b));

function plausible(base: number[], text: string): boolean {
  if (RELEASED.has(text)) return true;
  const [maj, min, pat] = base;
  const margin = releases.margin.patch;
  if (maj !== HIGHEST[0]) return false;
  if (min === HIGHEST[1]) return pat > HIGHEST[2] && pat <= HIGHEST[2] + margin;
  return min === HIGHEST[1] + 1 && pat <= margin;
}

function versionOk(v: unknown): v is string {
  if (typeof v !== "string" || !VERSION.test(v)) return false;
  const [base, rc] = v.split("-rc.");
  if (rc !== undefined) {
    const n = Number(rc);
    if (n < 1 || n > MAX_RC) return false;
  }
  return plausible(base.split(".").map(Number), base);
}

/** `day` is YYYY-MM-DD, a real date, from 31 days before to 1 day after the current UTC date. */
function dayOk(v: unknown, nowMs: number): v is string {
  if (typeof v !== "string") return false;
  const m = DAY.exec(v);
  if (!m) return false;
  const y = Number(m[1]);
  const mo = Number(m[2]);
  const d = Number(m[3]);
  const t = Date.UTC(y, mo - 1, d);
  const back = new Date(t);
  if (back.getUTCFullYear() !== y || back.getUTCMonth() !== mo - 1 || back.getUTCDate() !== d) return false;
  const now = new Date(nowMs);
  const today = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  const DAY_MS = 86_400_000;
  return t >= today - 31 * DAY_MS && t <= today + DAY_MS;
}

interface Os {
  family: string;
  distribution: string;
  version: string;
}

function parseOs(v: unknown): Os | null {
  if (!isObj(v) || !keysOk(v, ["family"], ["distribution", "version"])) return null;
  if (!oneOf(v.family, FAMILY)) return null;
  let distribution = "";
  if ("distribution" in v) {
    if (v.family !== "linux" || !oneOf(v.distribution, DISTRIBUTION)) return null;
    distribution = v.distribution;
  }
  let version = "";
  if ("version" in v) {
    if (typeof v.version !== "string" || !OS_VERSION.test(v.version)) return null;
    version = v.version;
  }
  return { family: v.family, distribution, version };
}

/** One row for `counts`; `a`, `b`, `c` are the event's own values (see eventRow). */
interface Row {
  day: string;
  name: string;
  app: string;
  a: string;
  b: string;
  c: string;
}

/**
 * Mapping of an event's own closed values onto the columns a, b, c ('' when absent):
 *   active_day      a = update_mode
 *   update_check    a = result, b = reason
 *   update_download a = result, b = reason, c = target
 *   update_install  a = result, b = reason, c = "<previous>><target>" (two versions, so one cell holds both)
 * `day`, `name` and `app` are columns of their own.
 */
function eventRow(e: unknown, nowMs: number): Row | null {
  if (!isObj(e) || typeof e.name !== "string") return null;
  if (!dayOk(e.day, nowMs) || !versionOk(e.app)) return null;
  const base = { day: e.day, name: e.name, app: e.app };
  // `reason` goes with failed and rolled_back and with nothing else (as in the client schema): required there,
  // refused elsewhere. "" when absent, null when invalid.
  const reasonOf = (): string | null => {
    const failed = e.result === "failed" || e.result === "rolled_back";
    if (!("reason" in e)) return failed ? null : "";
    if (!failed) return null;
    return oneOf(e.reason, REASON) ? e.reason : null;
  };
  switch (e.name) {
    case "active_day":
      if (!keysOk(e, ["name", "day", "app", "update_mode"]) || !oneOf(e.update_mode, UPDATE_MODE)) return null;
      return { ...base, a: e.update_mode, b: "", c: "" };
    case "update_check": {
      if (!keysOk(e, ["name", "day", "app", "result"], ["reason"]) || !oneOf(e.result, CHECK_RESULT)) return null;
      const r = reasonOf();
      return r === null ? null : { ...base, a: e.result, b: r, c: "" };
    }
    case "update_download": {
      if (!keysOk(e, ["name", "day", "app", "target", "result"], ["reason"])) return null;
      if (!versionOk(e.target) || !oneOf(e.result, DOWNLOAD_RESULT)) return null;
      const r = reasonOf();
      return r === null ? null : { ...base, a: e.result, b: r, c: e.target };
    }
    case "update_install": {
      if (!keysOk(e, ["name", "day", "app", "previous", "target", "result"], ["reason"])) return null;
      if (!versionOk(e.previous) || !versionOk(e.target) || !oneOf(e.result, INSTALL_RESULT)) return null;
      const r = reasonOf();
      return r === null ? null : { ...base, a: e.result, b: r, c: `${e.previous}>${e.target}` };
    }
    default:
      return null;
  }
}

interface Health {
  os: Os;
  arch: string;
  kind: string;
  rows: Row[];
}

function parseHealth(v: unknown, nowMs: number): Health | null {
  if (!isObj(v) || !keysOk(v, ["schema", "os", "arch", "kind", "events"])) return null;
  if (v.schema !== 1 || !oneOf(v.arch, ARCH) || !oneOf(v.kind, KIND)) return null;
  const os = parseOs(v.os);
  if (!os || !Array.isArray(v.events) || v.events.length < 1 || v.events.length > MAX_EVENTS) return null;
  const rows: Row[] = [];
  for (const e of v.events) {
    const row = eventRow(e, nowMs);
    if (!row) return null;
    rows.push(row);
  }
  return { os, arch: v.arch, kind: v.kind, rows };
}

interface Frame {
  module: string;
  offset: string;
}

interface Crash {
  app: string;
  osFamily: string;
  arch: string;
  kind: string;
  thread: string;
  location: string;
  /** Canonical JSON of the validated frames (built here, not the request body). */
  stack: string;
  frames: Frame[];
}

function locationOk(s: string): boolean {
  return s.length <= 160 && !s.includes("..") && !s.includes("//") && LOCATION_SHAPES.some((r) => r.test(s));
}

function parseCrash(v: unknown): Crash | null {
  if (!isObj(v) || !keysOk(v, ["schema", "app", "os", "arch", "kind", "thread", "stack"], ["location"])) return null;
  if (v.schema !== 1 || !versionOk(v.app) || !oneOf(v.arch, ARCH) || !oneOf(v.kind, KIND)) return null;
  if (!oneOf(v.thread, THREAD)) return null;
  const os = parseOs(v.os);
  if (!os) return null;
  let location = "";
  if ("location" in v) {
    if (typeof v.location !== "string" || !locationOk(v.location)) return null;
    location = v.location;
  }
  if (!Array.isArray(v.stack) || v.stack.length > MAX_FRAMES) return null;
  const frames: Frame[] = [];
  for (const f of v.stack) {
    if (!isObj(f) || !keysOk(f, ["module"], ["offset"])) return null;
    if (f.module === "photosquirrel") {
      if (typeof f.offset !== "string" || !OFFSET.test(f.offset)) return null;
      frames.push({ module: f.module, offset: f.offset });
    } else if (f.module === "other") {
      if ("offset" in f) return null;
      frames.push({ module: f.module, offset: "" });
    } else {
      return null;
    }
  }
  const stack = JSON.stringify(frames.map((f) => (f.offset ? { module: f.module, offset: f.offset } : { module: f.module })));
  return { app: v.app, osFamily: os.family, arch: v.arch, kind: v.kind, thread: v.thread, location, stack, frames };
}

async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Read at most MAX_BYTES of the body; null when it is larger or not UTF-8. Never reads a header. */
async function readBody(request: Request): Promise<string | null> {
  if (!request.body) return "";
  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > MAX_BYTES) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
  const all = new Uint8Array(total);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.byteLength;
  }
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(all);
  } catch {
    return null;
  }
}

const empty = (status: number, headers?: Record<string, string>) => new Response(null, { status, headers });

async function storeHealth(db: D1Database, h: Health): Promise<void> {
  const sql =
    "INSERT INTO counts (day, name, app, os_family, os_distribution, os_version, arch, kind, a, b, c, n) " +
    "VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) " +
    "ON CONFLICT (day, name, app, os_family, os_distribution, os_version, arch, kind, a, b, c) " +
    "DO UPDATE SET n = n + ?12";
  // Identical events of one report are one write that adds their number (at most 50 writes per request).
  const merged = new Map<string, { row: Row; n: number }>();
  for (const r of h.rows) {
    const key = JSON.stringify([r.day, r.name, r.app, r.a, r.b, r.c]);
    const hit = merged.get(key);
    if (hit) hit.n += 1;
    else merged.set(key, { row: r, n: 1 });
  }
  await db.batch(
    [...merged.values()].map(({ row: r, n }) =>
      db
        .prepare(sql)
        .bind(r.day, r.name, r.app, h.os.family, h.os.distribution, h.os.version, h.arch, h.kind, r.a, r.b, r.c, n),
    ),
  );
}

/** Whether the crash was counted: false when it is a NEW fingerprint and the row limit is reached. */
async function storeCrash(db: D1Database, c: Crash, limit: number): Promise<boolean> {
  const first5 = c.frames.slice(0, 5).map((f) => `${f.module}:${f.offset}`).join(",");
  const fingerprint = await sha256Hex(`${c.app}\n${c.location}\n${first5}`);
  // A known fingerprint is always counted (one write).
  const known = await db.prepare("UPDATE crashes SET n = n + 1 WHERE fingerprint = ?1").bind(fingerprint).run();
  if (known.meta.changes > 0) return true;
  // A new one is inserted only while the counter is below the limit (one read, then at most two writes).
  const added = await db
    .prepare(
      "INSERT INTO crashes (fingerprint, app, os_family, arch, kind, thread, location, stack, n) " +
        "SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1 " +
        "WHERE (SELECT n FROM limits WHERE name = 'crash_rows') < ?9 " +
        "ON CONFLICT (fingerprint) DO UPDATE SET n = n + 1",
    )
    .bind(fingerprint, c.app, c.osFamily, c.arch, c.kind, c.thread, c.location, c.stack, limit)
    .run();
  if (added.meta.changes === 0) return false;
  await db.prepare("UPDATE limits SET n = (SELECT COUNT(*) FROM crashes) WHERE name = 'crash_rows'").run();
  return true;
}

function crashLimit(env: Env): number {
  const n = Number(env.CRASH_ROW_LIMIT);
  return Number.isInteger(n) && n > 0 ? n : DEFAULT_CRASH_ROW_LIMIT;
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const { pathname } = new URL(request.url);
    const route = pathname === "/v1/report" ? "report" : pathname === "/v1/crash" ? "crash" : null;
    if (request.method === "POST" && env.RETIRED) return empty(410);
    if (!route) return empty(404);
    if (request.method !== "POST") return empty(405, { Allow: "POST" });

    const text = await readBody(request);
    if (text === null) return empty(400);
    let json: unknown;
    try {
      json = JSON.parse(text);
    } catch {
      return empty(400);
    }
    try {
      if (route === "report") {
        const h = parseHealth(json, Date.now());
        if (!h) return empty(400);
        await storeHealth(env.DATABASE, h);
      } else {
        const c = parseCrash(json);
        if (!c) return empty(400);
        if (!(await storeCrash(env.DATABASE, c, crashLimit(env)))) return empty(429);
      }
    } catch {
      return empty(500);
    }
    return empty(204);
  },
} satisfies ExportedHandler<Env>;

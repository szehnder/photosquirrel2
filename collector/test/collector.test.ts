import { env } from "cloudflare:workers";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import worker from "../src/index";

// The fixtures are shared with the Rust tests in crates/ps-telemetry. `report-*` go to /v1/report, `crash-*` to
// /v1/crash. Their `day` values are relative to this fixed date.
const NOW = "2027-03-02T12:00:00Z";

const valid = import.meta.glob("../fixtures/valid/*.json", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const invalid = import.meta.glob("../fixtures/invalid/*.json", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

const name = (path: string) => path.split("/").pop()!;
const endpoint = (file: string) => (file.startsWith("crash-") ? "/v1/crash" : "/v1/report");

function post(path: string, body: string, headers: Record<string, string> = {}, e: Partial<Cloudflare.Env> = {}) {
  const request = new Request(`https://collector.invalid${path}`, { method: "POST", body, headers });
  return worker.fetch(request, { ...env, ...e });
}

async function rows(sql: string) {
  return (await env.DATABASE.prepare(sql).all()).results as Record<string, unknown>[];
}

async function totalStored(): Promise<number> {
  const c = await rows("SELECT COALESCE(SUM(n), 0) AS n FROM counts");
  const k = await rows("SELECT COALESCE(SUM(n), 0) AS n FROM crashes");
  return (c[0].n as number) + (k[0].n as number);
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(NOW));
  await env.DATABASE.exec("DELETE FROM counts");
  await env.DATABASE.exec("DELETE FROM crashes");
  await env.DATABASE.exec("UPDATE limits SET n = 0");
});
afterEach(() => {
  vi.useRealTimers();
});

describe("fixtures", () => {
  it("has enough shared fixtures", () => {
    expect(Object.keys(valid).length).toBeGreaterThanOrEqual(12);
    expect(Object.keys(invalid).length).toBeGreaterThanOrEqual(20);
  });

  for (const [path, body] of Object.entries(valid)) {
    it(`accepts valid/${name(path)} with 204 and no body`, async () => {
      const res = await post(endpoint(name(path)), body);
      expect(res.status).toBe(204);
      expect(await res.text()).toBe("");
      expect(await totalStored()).toBeGreaterThan(0);
    });
  }

  for (const [path, body] of Object.entries(invalid)) {
    it(`rejects invalid/${name(path)} with 400 and stores nothing`, async () => {
      const res = await post(endpoint(name(path)), body);
      expect(res.status).toBe(400);
      expect(await res.text()).toBe("");
      expect(await totalStored()).toBe(0);
    });
  }
});

describe("scenarios", () => {
  it("scenario_telemetry_unknown_field_rejected", async () => {
    const report = JSON.parse(valid["../fixtures/valid/report-active-day.json"]);
    report.installation_id = "abc";
    const res = await post("/v1/report", JSON.stringify(report));
    expect(res.status).toBe(400);
    expect(await totalStored()).toBe(0);
    const event = JSON.parse(valid["../fixtures/valid/report-active-day.json"]);
    event.events[0].locale = "en-US";
    expect((await post("/v1/report", JSON.stringify(event))).status).toBe(400);
    expect(await totalStored()).toBe(0);
  });

  it("scenario_telemetry_only_counters_stored", async () => {
    const body = valid["../fixtures/valid/report-update-check-failed-with-reason.json"];
    const a = await post("/v1/report", body, { "CF-Connecting-IP": "203.0.113.7", "User-Agent": "a" });
    const b = await post("/v1/report", body, { "CF-Connecting-IP": "198.51.100.9", "User-Agent": "b" });
    expect(a.status).toBe(204);
    expect(b.status).toBe(204);
    const counts = await rows("SELECT * FROM counts");
    expect(counts).toHaveLength(1);
    expect(counts[0].n).toBe(2);
    expect(counts[0]).toMatchObject({ name: "update_check", a: "failed", b: "network", c: "" });
    expect(JSON.stringify(counts)).not.toContain("203.0.113.7");
    expect(JSON.stringify(counts)).not.toContain("198.51.100.9");

    const columns = async (table: string) =>
      (await rows(`SELECT name FROM pragma_table_info('${table}')`)).map((r) => r.name);
    expect(await columns("counts")).toEqual([
      "day", "name", "app", "os_family", "os_distribution", "os_version", "arch", "kind", "a", "b", "c", "n",
    ]);
    expect(await columns("crashes")).toEqual([
      "fingerprint", "app", "os_family", "arch", "kind", "thread", "location", "stack", "n",
    ]);
    const tables = (await rows("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_cf_%' AND name <> 'd1_migrations'")).map((r) => r.name);
    expect(tables.sort()).toEqual(["counts", "crashes", "limits"]);
    expect(await columns("limits")).toEqual(["name", "n"]);
  });
});

describe("counting", () => {
  it("maps each event's own values onto a, b, c", async () => {
    const res = await post("/v1/report", valid["../fixtures/valid/report-full-day-four-events.json"]);
    expect(res.status).toBe(204);
    const r = await rows("SELECT name, a, b, c, n FROM counts ORDER BY name");
    expect(r).toEqual([
      { name: "active_day", a: "automatic", b: "", c: "", n: 1 },
      { name: "update_check", a: "available", b: "", c: "", n: 1 },
      { name: "update_download", a: "ok", b: "", c: "0.5.2", n: 1 },
      { name: "update_install", a: "ok", b: "", c: "0.5.1>0.5.2", n: 1 },
    ]);
  });

  it("counts repeated events inside one report", async () => {
    await post("/v1/report", valid["../fixtures/valid/report-fifty-events.json"]);
    const r = await rows("SELECT n FROM counts");
    expect(r).toEqual([{ n: 50 }]);
  });

  it("counts two identical crash reports as n=2 with one stack copy", async () => {
    const body = valid["../fixtures/valid/crash-with-location.json"];
    expect((await post("/v1/crash", body)).status).toBe(204);
    expect((await post("/v1/crash", body)).status).toBe(204);
    const r = await rows("SELECT * FROM crashes");
    expect(r).toHaveLength(1);
    expect(r[0].n).toBe(2);
    expect(r[0].fingerprint).toMatch(/^[0-9a-f]{64}$/);
    expect(JSON.parse(r[0].stack as string)).toEqual(JSON.parse(body).stack);
    expect(r[0].location).toBe("crates/ps-scan/src/walk.rs:212:17");
    expect(r[0]).not.toHaveProperty("message");
  });

  it("gives a different fingerprint to a different location", async () => {
    const a = JSON.parse(valid["../fixtures/valid/crash-with-location.json"]);
    const b = { ...a, location: "crates/ps-scan/src/walk.rs:213:17" };
    await post("/v1/crash", JSON.stringify(a));
    await post("/v1/crash", JSON.stringify(b));
    expect(await rows("SELECT n FROM crashes")).toHaveLength(2);
  });
});

describe("cardinality limits", () => {
  const crashAt = (location: string) => {
    const c = JSON.parse(valid["../fixtures/valid/crash-with-location.json"]);
    c.location = location;
    return JSON.stringify(c);
  };

  it("scenario_telemetry_crash_rows_are_capped: a new fingerprint beyond the limit is refused, a known one still counts", async () => {
    const limit = { CRASH_ROW_LIMIT: "2" };
    expect((await post("/v1/crash", crashAt("crates/a/src/a.rs:1:1"), {}, limit)).status).toBe(204);
    expect((await post("/v1/crash", crashAt("crates/b/src/b.rs:1:1"), {}, limit)).status).toBe(204);
    const refused = await post("/v1/crash", crashAt("crates/c/src/c.rs:1:1"), {}, limit);
    expect(refused.status).toBe(429);
    expect(await refused.text()).toBe("");
    expect((await post("/v1/crash", crashAt("crates/a/src/a.rs:1:1"), {}, limit)).status).toBe(204);
    const r = await rows("SELECT location, n FROM crashes ORDER BY location");
    expect(r).toEqual([
      { location: "crates/a/src/a.rs:1:1", n: 2 },
      { location: "crates/b/src/b.rs:1:1", n: 1 },
    ]);
  });

  it("keeps 2000 crash rows by default", async () => {
    await env.DATABASE.exec("UPDATE limits SET n = 2000");
    const res = await post("/v1/crash", crashAt("crates/z/src/z.rs:9:9"));
    expect(res.status).toBe(429);
    expect(await rows("SELECT n FROM crashes")).toEqual([]);
  });

  it("writes one statement for identical events and at most one per distinct event", async () => {
    let prepared = 0;
    const counting = new Proxy(env.DATABASE, {
      get(target, prop) {
        const v = Reflect.get(target, prop);
        if (prop === "prepare") {
          return (q: string) => {
            prepared += 1;
            return target.prepare(q);
          };
        }
        return typeof v === "function" ? v.bind(target) : v;
      },
    });
    const body = valid["../fixtures/valid/report-fifty-events.json"];
    expect((await post("/v1/report", body, {}, { DATABASE: counting })).status).toBe(204);
    expect(prepared).toBe(1);
    expect(await rows("SELECT n FROM counts")).toEqual([{ n: 50 }]);
    prepared = 0;
    await post("/v1/report", valid["../fixtures/valid/report-full-day-four-events.json"], {}, { DATABASE: counting });
    expect(prepared).toBe(4);
  });

  it("accepts versions of the release table and its margin, nothing else", async () => {
    const one = (app: string) =>
      JSON.stringify({ ...JSON.parse(valid["../fixtures/valid/report-active-day.json"]), events: [{ name: "active_day", day: "2027-03-02", app, update_mode: "off" }] });
    for (const app of ["0.1.0", "0.6.0", "0.6.1", "0.6.3", "0.7.0", "0.7.3", "0.7.1-rc.20", "0.6.0-rc.1"]) {
      expect((await post("/v1/report", one(app))).status, app).toBe(204);
    }
    for (const app of ["0.6.4", "0.7.4", "0.8.0", "1.0.0", "0.5.9", "0.6.0-rc.0", "0.6.0-rc.21", "0.0.1", "99.99.99"]) {
      expect((await post("/v1/report", one(app))).status, app).toBe(400);
    }
  });

  it("refuses a failed result without a reason and a reason without a failure", async () => {
    const mk = (event: object) =>
      JSON.stringify({ ...JSON.parse(valid["../fixtures/valid/report-active-day.json"]), events: [event] });
    const day = "2027-03-02";
    expect((await post("/v1/report", mk({ name: "update_check", day, app: "0.5.1", result: "failed" }))).status).toBe(400);
    expect((await post("/v1/report", mk({ name: "update_check", day, app: "0.5.1", result: "failed", reason: "network" }))).status).toBe(204);
    expect((await post("/v1/report", mk({ name: "update_check", day, app: "0.5.1", result: "available", reason: "network" }))).status).toBe(400);
  });
});

describe("protocol", () => {
  it("answers 404 for other paths and 405 for other methods", async () => {
    const get = (path: string, method = "GET") =>
      worker.fetch(new Request(`https://collector.invalid${path}`, { method }), env);
    expect((await get("/")).status).toBe(404);
    expect((await get("/v1/other")).status).toBe(404);
    expect((await get("/v1/report/")).status).toBe(404);
    expect((await post("/v2/report", "{}")).status).toBe(404);
    expect((await get("/v1/report")).status).toBe(405);
    expect((await get("/v1/crash", "PUT")).status).toBe(405);
    expect((await get("/v1/report", "DELETE")).status).toBe(405);
  });

  it("answers 400 to a body over 16 KiB, even if it is valid JSON", async () => {
    const report = JSON.parse(valid["../fixtures/valid/report-active-day.json"]);
    const big = JSON.stringify(report) + " ".repeat(16384);
    expect(big.length).toBeGreaterThan(16384);
    const res = await post("/v1/report", big);
    expect(res.status).toBe(400);
    expect(await totalStored()).toBe(0);
  });

  it("accepts a body of exactly 16 KiB", async () => {
    const report = JSON.stringify(JSON.parse(valid["../fixtures/valid/report-active-day.json"]));
    const body = report + " ".repeat(16384 - report.length);
    expect(body.length).toBe(16384);
    expect((await post("/v1/report", body)).status).toBe(204);
  });

  it("answers 400 to bodies that are not JSON", async () => {
    for (const body of ["", "not json", "{", "null", "[]", "1", '"x"']) {
      expect((await post("/v1/report", body)).status).toBe(400);
      expect((await post("/v1/crash", body)).status).toBe(400);
    }
    const bad = await worker.fetch(
      new Request("https://collector.invalid/v1/report", { method: "POST", body: new Uint8Array([0xff, 0xfe]) }),
      env,
    );
    expect(bad.status).toBe(400);
  });

  it("sends no Set-Cookie and no body", async () => {
    for (const [path, body] of [
      ["/v1/report", valid["../fixtures/valid/report-active-day.json"]],
      ["/v1/crash", valid["../fixtures/valid/crash-with-location.json"]],
      ["/v1/report", "x"],
    ]) {
      const res = await post(path, body);
      expect(res.headers.get("Set-Cookie")).toBeNull();
      expect(await res.text()).toBe("");
    }
  });

  it("answers 410 to every POST when RETIRED is set, and stores nothing", async () => {
    const body = valid["../fixtures/valid/report-active-day.json"];
    expect((await post("/v1/report", body, {}, { RETIRED: "1" })).status).toBe(410);
    expect((await post("/v1/crash", valid["../fixtures/valid/crash-with-location.json"], {}, { RETIRED: "1" })).status).toBe(410);
    expect((await post("/v1/report", "garbage", {}, { RETIRED: "yes" })).status).toBe(410);
    expect(await totalStored()).toBe(0);
    expect((await post("/v1/report", body, {}, { RETIRED: "" })).status).toBe(204);
  });

  it("checks the day against the current UTC date", async () => {
    const make = (day: string) =>
      JSON.stringify({ ...JSON.parse(valid["../fixtures/valid/report-active-day.json"]), events: [{ name: "active_day", day, app: "0.5.1", update_mode: "off" }] });
    expect((await post("/v1/report", make("2027-01-30"))).status).toBe(204); // 31 days before
    expect((await post("/v1/report", make("2027-01-29"))).status).toBe(400); // 32 days before
    expect((await post("/v1/report", make("2027-03-03"))).status).toBe(204); // 1 day after
    expect((await post("/v1/report", make("2027-03-04"))).status).toBe(400); // 2 days after
  });
});

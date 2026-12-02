declare namespace Cloudflare {
  interface Env {
    DATABASE: D1Database;
    RETIRED?: string;
    CRASH_ROW_LIMIT?: string;
    TEST_MIGRATIONS: import("cloudflare:test").D1Migration[];
  }
}

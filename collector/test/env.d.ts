declare namespace Cloudflare {
  interface Env {
    DATABASE: D1Database;
    RETIRED?: string;
    TEST_MIGRATIONS: import("cloudflare:test").D1Migration[];
  }
}

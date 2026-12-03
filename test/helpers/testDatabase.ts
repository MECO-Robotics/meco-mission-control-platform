export function testDatabaseUrl(value: string | undefined): string {
  if (!value) throw new Error("Use npm test or set TEST_DATABASE_URL to a prepared local test database.");
  const url = new URL(value);
  if (!["postgres:", "postgresql:"].includes(url.protocol) ||
      !["127.0.0.1", "localhost", "[::1]"].includes(url.hostname) ||
      !/^\/[A-Za-z0-9_-]+_test$/.test(url.pathname) ||
      [...url.searchParams].some(([key, option]) => key !== "schema" || option !== "public")) {
    throw new Error("TEST_DATABASE_URL must target a dedicated loopback PostgreSQL database ending in _test, with the public schema.");
  }
  return value;
}

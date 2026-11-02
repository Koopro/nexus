import { describe } from 'vitest';

/**
 * Resolves the disposable database for integration suites. Only loopback databases whose name
 * starts with a NEXUS test prefix are accepted, so a production URL can never be truncated by a
 * test. With NEXUS_REQUIRE_DATABASE_TESTS=true a missing URL fails instead of silently skipping.
 */
export function testDatabaseUrl() {
  const url = process.env.NEXUS_TEST_DATABASE_URL;
  if (!url) {
    if (process.env.NEXUS_REQUIRE_DATABASE_TESTS === 'true')
      throw new Error('NEXUS_TEST_DATABASE_URL is required for this verification run');
    return undefined;
  }
  const parsed = new URL(url);
  if (
    !['localhost', '127.0.0.1', '[::1]'].includes(parsed.hostname) ||
    !/^\/nexus_[a-z0-9]+_test/.test(parsed.pathname)
  )
    throw new Error('NEXUS_TEST_DATABASE_URL must use a local disposable nexus_*_test database');
  return url;
}

export const describeWithDatabase = (name: string, suite: () => void) =>
  describe.skipIf(!testDatabaseUrl())(name, suite);

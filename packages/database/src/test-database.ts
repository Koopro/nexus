import { describe } from 'vitest';
import { testDatabaseUrl } from './test-database-url.js';

export { testDatabaseUrl };

export const describeWithDatabase = (name: string, suite: () => void) =>
  describe.skipIf(!testDatabaseUrl())(name, suite);

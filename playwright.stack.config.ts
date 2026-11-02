import { defineConfig } from '@playwright/test';

// Started by scripts/stack-e2e.mjs against the production images. Journeys share one database.
export default defineConfig({
  testDir: './tests/stack',
  workers: 1,
  timeout: 240_000,
  use: { baseURL: process.env.NEXUS_STACK_URL },
});

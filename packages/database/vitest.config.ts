import { defineConfig } from 'vitest/config';

// Integration suites share one disposable database and assert on global tables.
export default defineConfig({ test: { fileParallelism: false } });

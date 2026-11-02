// Builds the self-contained JavaScript that runtime images and the host collector execute.
import { build } from 'esbuild';

const shared = {
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node22',
  logLevel: 'warning',
  // Bundled CommonJS dependencies call require, which ESM output does not define.
  banner: {
    js: "import { createRequire } from 'node:module'; const require = createRequire(import.meta.url);",
  },
  // Optional native driver that pg only loads on request.
  external: ['pg-native'],
};

await Promise.all(
  [
    ['apps/api/src/server.ts', 'dist/api/server.mjs'],
    ['packages/database/src/migrate.ts', 'dist/api/migrate.mjs'],
    ['apps/worker/src/index.ts', 'dist/worker/worker.mjs'],
    ['apps/collector/src/server.ts', 'dist/collector/nexus-collector.mjs'],
  ].map(([entry, outfile]) => build({ ...shared, entryPoints: [entry], outfile })),
);

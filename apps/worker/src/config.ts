import { z } from 'zod';
import { ntfyConfiguration } from '@nexus/integrations';
import { normalizeCycleInterval } from './scheduler.js';

const optional = z.string().optional();

const environmentSchema = z.object({
  DATABASE_URL: z.string().regex(/^postgres(ql)?:\/\//, 'must be a PostgreSQL connection URL'),
  CHECK_INTERVAL_MS: optional,
  NEXUS_COLLECTOR_URL: optional,
  NEXUS_COLLECTOR_TOKEN: optional,
  NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS: optional,
  NTFY_BASE_URL: optional,
  NTFY_TOPIC: optional,
  NTFY_TOKEN: optional,
  NTFY_PRIORITY: optional,
  NTFY_TIMEOUT_MS: optional,
});

/**
 * Fails at startup with variable names only. A misconfigured integration would otherwise appear as
 * a silent "unconfigured" state, or as failures hours later when the first alert is due.
 */
export function loadWorkerConfig(env: Record<string, string | undefined> = process.env) {
  const parsed = environmentSchema.safeParse(env);
  const problems = parsed.success
    ? []
    : parsed.error.issues.map((issue) => `${issue.path.join('.')}: ${issue.message}`);
  const collectorUrl = env.NEXUS_COLLECTOR_URL || undefined;
  const collectorToken = env.NEXUS_COLLECTOR_TOKEN || undefined;
  if (collectorUrl && Buffer.byteLength(collectorToken ?? '') < 32)
    problems.push('NEXUS_COLLECTOR_TOKEN: must contain at least 32 bytes');
  if (env.NTFY_TOPIC) {
    if (!ntfyConfiguration(env).configured)
      problems.push('NTFY_BASE_URL: must be an HTTP(S) URL without credentials or query');
    const priority = Number(env.NTFY_PRIORITY ?? 3);
    if (!Number.isInteger(priority) || priority < 1 || priority > 5)
      problems.push('NTFY_PRIORITY: must be an integer from 1 to 5');
    const timeout = Number(env.NTFY_TIMEOUT_MS ?? 8_000);
    if (!Number.isInteger(timeout) || timeout < 500 || timeout > 30_000)
      problems.push('NTFY_TIMEOUT_MS: must be an integer from 500 to 30000');
  }
  const maxAgeSeconds = Number(env.NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS || 180);
  if (!Number.isInteger(maxAgeSeconds) || maxAgeSeconds < 30)
    problems.push('NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS: must be an integer of at least 30');
  if (problems.length) throw new Error(`Invalid worker configuration:\n${problems.join('\n')}`);
  return {
    intervalMs: normalizeCycleInterval(env.CHECK_INTERVAL_MS),
    collector: { url: collectorUrl, token: collectorToken },
    maxInfrastructureAgeSeconds: maxAgeSeconds,
  };
}

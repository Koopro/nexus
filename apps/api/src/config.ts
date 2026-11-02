/** Fails at startup by variable name, never echoing a value. */
export function loadApiConfig(env: Record<string, string | undefined> = process.env) {
  const problems: string[] = [];
  if (!/^postgres(ql)?:\/\//.test(env.DATABASE_URL ?? ''))
    problems.push('DATABASE_URL: must be a PostgreSQL connection URL');
  if (Buffer.byteLength(env.NEXUS_ADMIN_PASSWORD ?? '') < 32)
    problems.push('NEXUS_ADMIN_PASSWORD: must contain at least 32 bytes');
  if (env.NEXUS_BACKUP_REPORT_TOKEN && Buffer.byteLength(env.NEXUS_BACKUP_REPORT_TOKEN) < 32)
    problems.push('NEXUS_BACKUP_REPORT_TOKEN: must contain at least 32 bytes when set');
  if (!['', 'true', 'false'].includes(env.NEXUS_COOKIE_SECURE ?? ''))
    problems.push('NEXUS_COOKIE_SECURE: must be true or false');
  const port = Number(env.API_PORT || 3001);
  if (!Number.isInteger(port) || port < 1 || port > 65_535)
    problems.push('API_PORT: must be a TCP port');
  const maxAge = Number(env.NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS || 180);
  if (!Number.isInteger(maxAge) || maxAge < 30)
    problems.push('NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS: must be an integer of at least 30');
  if (problems.length) throw new Error(`Invalid API configuration:\n${problems.join('\n')}`);
  return { port };
}

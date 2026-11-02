export type Notification = {
  title: string;
  message: string;
  tags?: string[];
  priority?: number;
};

export type NtfyConfig = Record<string, string | undefined>;

export function ntfyConfiguration(config: NtfyConfig = process.env) {
  const topic = config.NTFY_TOPIC;
  const baseUrl = (config.NTFY_BASE_URL || 'https://ntfy.sh').replace(/\/+$/, '');
  let validBaseUrl = false;
  try {
    const parsed = new URL(baseUrl);
    validBaseUrl =
      ['http:', 'https:'].includes(parsed.protocol) &&
      !parsed.username &&
      !parsed.password &&
      !parsed.search &&
      !parsed.hash;
  } catch {
    validBaseUrl = false;
  }
  return {
    configured: Boolean(topic && validBaseUrl),
    serverUrl: validBaseUrl ? baseUrl : '',
    topicConfigured: Boolean(topic),
    authenticationConfigured: Boolean(config.NTFY_TOKEN),
  };
}

export async function notifyNtfy(
  notification: Notification,
  config: NtfyConfig = process.env,
  fetcher: typeof fetch = fetch,
): Promise<boolean> {
  const status = ntfyConfiguration(config);
  if (!status.configured) return false;
  const priority = Number(notification.priority ?? config.NTFY_PRIORITY ?? 3);
  const timeoutMs = Number(config.NTFY_TIMEOUT_MS ?? 8_000);
  if (!Number.isInteger(priority) || priority < 1 || priority > 5)
    throw new Error('ntfy priority configuration is invalid');
  if (!Number.isInteger(timeoutMs) || timeoutMs < 500 || timeoutMs > 30_000)
    throw new Error('ntfy timeout configuration is invalid');
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (config.NTFY_TOKEN) headers.Authorization = `Bearer ${config.NTFY_TOKEN}`;
  // JSON publishing carries names outside Latin-1, which HTTP header publishing cannot.
  const response = await fetcher(`${status.serverUrl}/`, {
    method: 'POST',
    headers,
    body: JSON.stringify({
      topic: config.NTFY_TOPIC,
      title: notification.title.slice(0, 120),
      message: notification.message.slice(0, 1000),
      tags: notification.tags?.length ? notification.tags.slice(0, 10) : ['information'],
      priority,
    }),
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (!response.ok) throw new Error(`ntfy returned HTTP ${response.status}`);
  return true;
}

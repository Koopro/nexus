export type Notification = { title: string; message: string; tags?: string[] };

export async function notifyNtfy(notification: Notification, config = process.env): Promise<void> {
  const topic = config.NTFY_TOPIC;
  if (!topic) return;
  const baseUrl = (config.NTFY_BASE_URL || 'https://ntfy.sh').replace(/\/$/, '');
  const response = await fetch(`${baseUrl}/${encodeURIComponent(topic)}`, {
    method: 'POST',
    headers: { Title: notification.title, Tags: notification.tags?.join(',') ?? 'information' },
    body: notification.message,
    signal: AbortSignal.timeout(8_000),
  });
  if (!response.ok) throw new Error(`ntfy returned ${response.status}`);
}

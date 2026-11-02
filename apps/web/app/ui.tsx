'use client';

import type { ReactNode } from 'react';

type Tone = 'good' | 'warn' | 'bad' | 'unknown' | 'info';

const tones: Record<string, Tone> = {
  healthy: 'good',
  operational: 'good',
  ok: 'good',
  success: 'good',
  sent: 'good',
  running: 'info',
  degraded: 'warn',
  warning: 'warn',
  retrying: 'warn',
  overdue: 'warn',
  stale: 'warn',
  pending: 'unknown',
  critical: 'bad',
  unhealthy: 'bad',
  unreachable: 'bad',
  failure: 'bad',
  failed: 'bad',
  failing: 'bad',
  open: 'bad',
  exited: 'bad',
  dead: 'bad',
};

export function toneOf(status: string): Tone {
  return tones[status] ?? 'unknown';
}

/** Status always carries a text label, so it never depends on color alone. */
export function StatusBadge({ status, label }: { status: string; label?: string }) {
  return (
    <span className={`badge tone-${toneOf(status)}`}>
      <i className="dot" aria-hidden="true" />
      {label ?? status.replaceAll('_', ' ')}
    </span>
  );
}

export function PageHeader({
  title,
  description,
  actions,
}: {
  title: string;
  description: string;
  actions?: ReactNode;
}) {
  return (
    <header className="page-header">
      <div>
        <h1>{title}</h1>
        <p className="muted">{description}</p>
      </div>
      {actions && <div className="page-actions">{actions}</div>}
    </header>
  );
}

/** Loading, failed, and empty states for a page or panel. Renders children once data exists. */
export function DataState({
  loading,
  error,
  hasData,
  empty,
  children,
}: {
  loading: boolean;
  error: string;
  hasData: boolean;
  empty?: ReactNode;
  children: ReactNode;
}) {
  if (!hasData && loading)
    return (
      <div className="empty" role="status">
        Loading…
      </div>
    );
  if (!hasData && error)
    return (
      <div className="notice tone-bad" role="alert">
        {error}
      </div>
    );
  if (!hasData) return <div className="empty">{empty ?? 'Nothing to show yet.'}</div>;
  return (
    <>
      {error && (
        <div className="notice tone-warn" role="alert">
          Showing the last data received. {error}
        </div>
      )}
      {children}
    </>
  );
}

export function formatTime(value: string | null | undefined) {
  return value ? new Date(value).toLocaleString() : 'Never';
}

export function formatAge(value: string | null | undefined, now = Date.now()) {
  if (!value) return 'never';
  const seconds = Math.max(0, Math.floor((now - Date.parse(value)) / 1000));
  if (seconds < 60) return `${seconds}s ago`;
  if (seconds < 3_600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3_600)}h ago`;
  return `${Math.floor(seconds / 86_400)}d ago`;
}

export function formatBytes(value: number) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let amount = value;
  let unit = 0;
  while (amount >= 1024 && unit < units.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount.toFixed(amount >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}

export function formatDuration(seconds: number) {
  const days = Math.floor(seconds / 86_400);
  const hours = Math.floor((seconds % 86_400) / 3_600);
  const minutes = Math.floor((seconds % 3_600) / 60);
  return [days && `${days}d`, hours && `${hours}h`, `${minutes}m`].filter(Boolean).join(' ');
}

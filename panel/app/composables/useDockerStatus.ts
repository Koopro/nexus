import { parseDockerStatus } from '~/utils/dockerStatus'

/** Container status in the panel's language: "Up 5 minutes (healthy)" is "Läuft seit 5 Minuten (gesund)" in German. */
export function dockerStatus(text: string): string {
  const s = parseDockerStatus(text)
  if (!s) return text
  const when = s.ago
    ? new Intl.RelativeTimeFormat(intlLocale()).format(-s.ago.n, s.ago.unit)
    : ''
  const base = s.state === 'up' && when
    // "vor 5 Minuten" and "5 minutes ago" both hold the bare length of time.
    ? tr('docker.status.up', { time: when.replace(/^vor | ago$/g, '') })
    : [tr(`docker.status.${s.state === 'up' ? 'running' : s.state}`), s.code !== undefined ? `(${s.code})` : '', when].filter(Boolean).join(' ')
  return s.note ? `${base} (${tr(`docker.status.${s.note}`)})` : base
}

/** Bare container state ("running", "exited") as a word. */
export function dockerState(state: string): string {
  const known = ['running', 'exited', 'restarting', 'created', 'dead', 'paused']
  return known.includes(state) ? tr(`docker.status.${state}`) : state
}

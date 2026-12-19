/** Build an ordinary HTTP monitor which is saved and run by a second, independent hub. */
export function otherHubMonitor(input: string, receiverHostname: string) {
  function hostKey(host: string) {
    return host.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
  }
  const value = input.trim()
  if (!/^https?:\/\//i.test(value)) return { ok: false, reason: 'invalid' } as const
  let target: URL
  try {
    target = new URL(value)
  } catch {
    return { ok: false, reason: 'invalid' } as const
  }
  if (target.username || target.password || target.pathname !== '/' || target.search || target.hash) {
    return { ok: false, reason: 'invalid' } as const
  }
  const host = hostKey(target.hostname)
  // The check runs on the receiving hub. Loopback and obvious same-host targets would only check it.
  // IP/DNS aliases and shared infrastructure cannot be established from the browser.
  if (!host || host === hostKey(receiverHostname) || host === 'localhost' || host.endsWith('.localhost')
    || host === '::1' || host === '::' || host === '0.0.0.0' || /^127\.[0-9]+\.[0-9]+\.[0-9]+$/.test(host)
    || /^::ffff:(?:7f[0-9a-f]{2}:[0-9a-f]{1,4}|0:0)$/.test(host)) {
    return { ok: false, reason: 'sameHost' } as const
  }
  return {
    ok: true,
    host: target.host,
    check: {
      type: 'http',
      url: new URL('/api/setup', target.origin).href,
      method: 'GET',
      keyword: '"needs_password"',
      invert_keyword: false,
      accepted_status: '200',
      ignore_tls: false,
      cert_expiry_days: 0,
      interval: 60,
      timeout: 5,
      retries: 2,
    },
  } as const
}

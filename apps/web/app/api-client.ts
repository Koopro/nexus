export function apiFetch(input: RequestInfo | URL, init: RequestInit = {}) {
  const method = (init.method ?? 'GET').toUpperCase();
  const headers = new Headers(init.headers);
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method) && typeof document !== 'undefined') {
    const csrfCookie = document.cookie
      .split(';')
      .map((item) => item.trim())
      .find((item) => item.startsWith('nexus_csrf='));
    if (csrfCookie) headers.set('x-nexus-csrf', csrfCookie.slice('nexus_csrf='.length));
  }
  return fetch(input, { ...init, headers, credentials: 'same-origin' });
}

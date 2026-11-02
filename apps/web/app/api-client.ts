'use client';

import { useCallback, useEffect, useRef, useState } from 'react';

export const SESSION_EXPIRED_EVENT = 'nexus:session-expired';

export async function apiFetch(input: RequestInfo | URL, init: RequestInit = {}) {
  const method = (init.method ?? 'GET').toUpperCase();
  const headers = new Headers(init.headers);
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method) && typeof document !== 'undefined') {
    const csrfCookie = document.cookie
      .split(';')
      .map((item) => item.trim())
      .find((item) => item.startsWith('nexus_csrf='));
    if (csrfCookie) headers.set('x-nexus-csrf', csrfCookie.slice('nexus_csrf='.length));
  }
  const response = await fetch(input, { ...init, headers, credentials: 'same-origin' });
  if (response.status === 401 && typeof window !== 'undefined')
    window.dispatchEvent(new Event(SESSION_EXPIRED_EVENT));
  return response;
}

export async function responseError(response: Response, fallback: string) {
  try {
    const body = (await response.json()) as { error?: { message?: string } };
    return body.error?.message ?? fallback;
  } catch {
    return fallback;
  }
}

/** Sends JSON and returns the API's error message, or an empty string on success. */
export async function apiSend(path: string, method: string, body?: unknown) {
  try {
    const response = await apiFetch(path, {
      method,
      ...(body === undefined
        ? {}
        : { headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }),
    });
    return response.ok ? '' : await responseError(response, 'The request failed.');
  } catch {
    return 'Unable to reach the NEXUS API.';
  }
}

/**
 * Polls an endpoint. A failed refresh keeps the last data on screen and reports `error` alongside
 * it, so an outage is never mistaken for an empty or healthy state.
 */
export function usePolledData<T>(path: string, intervalMs = 30_000) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);
  const [updatedAt, setUpdatedAt] = useState<Date | null>(null);
  const current = useRef(path);
  current.current = path;

  const refresh = useCallback(async () => {
    try {
      const response = await apiFetch(path);
      if (!response.ok) throw new Error(await responseError(response, 'Data could not be loaded.'));
      const body = (await response.json()) as { data: T };
      if (current.current !== path) return;
      setData(body.data);
      setError('');
      setUpdatedAt(new Date());
    } catch (cause) {
      if (current.current === path)
        setError(cause instanceof Error ? cause.message : 'Unable to reach the NEXUS API.');
    } finally {
      setLoading(false);
    }
  }, [path]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), intervalMs);
    return () => window.clearInterval(timer);
  }, [refresh, intervalMs]);

  return { data, error, loading, updatedAt, refresh };
}

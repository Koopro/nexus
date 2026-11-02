'use client';

import { useCallback, useEffect, useState } from 'react';
import { SESSION_EXPIRED_EVENT, apiFetch } from './api-client';
import Navigation from './navigation';

type GateState = 'checking' | 'signed-in' | 'signed-out' | 'error';

async function responseMessage(response: Response) {
  try {
    const body = await response.json();
    return body?.error?.message ?? 'Sign-in request failed.';
  } catch {
    return 'Sign-in request failed.';
  }
}

export default function AuthGate({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<GateState>('checking');
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const checkSession = useCallback(async () => {
    try {
      const response = await fetch('/api/v1/auth/session', { cache: 'no-store' });
      if (!response.ok) throw new Error(await responseMessage(response));
      const body: { data: { authenticated: boolean } } = await response.json();
      setState(body.data.authenticated ? 'signed-in' : 'signed-out');
      setError('');
    } catch {
      setState('error');
      setError('Unable to reach the NEXUS sign-in service.');
    }
  }, []);

  useEffect(() => {
    void checkSession();
  }, [checkSession]);

  // Any API call can discover an expired session; return to sign-in instead of data errors.
  useEffect(() => {
    const expire = () => {
      setState((current) => {
        if (current === 'signed-in') setError('Your session has expired. Sign in again.');
        return current === 'signed-in' ? 'signed-out' : current;
      });
    };
    window.addEventListener(SESSION_EXPIRED_EVENT, expire);
    return () => window.removeEventListener(SESSION_EXPIRED_EVENT, expire);
  }, []);

  const signIn = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      const response = await fetch('/api/v1/auth/login', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ password }),
      });
      if (!response.ok) throw new Error(await responseMessage(response));
      setPassword('');
      setState('signed-in');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Sign-in failed.');
    } finally {
      setBusy(false);
    }
  };

  const signOut = async () => {
    setBusy(true);
    try {
      const response = await apiFetch('/api/v1/auth/logout', { method: 'POST' });
      if (!response.ok) throw new Error(await responseMessage(response));
      setState('signed-out');
    } catch {
      setError('Could not sign out. Retry when the API is available.');
    } finally {
      setBusy(false);
    }
  };

  if (state === 'checking')
    return (
      <div className="auth-shell" role="status">
        Checking NEXUS session…
      </div>
    );

  if (state === 'error')
    return (
      <div className="auth-shell">
        <section className="card auth-card">
          <h1>NEXUS</h1>
          <p role="alert">{error}</p>
          <button className="button" onClick={() => void checkSession()}>
            Retry
          </button>
        </section>
      </div>
    );

  if (state === 'signed-out')
    return (
      <div className="auth-shell">
        <form className="card auth-card" onSubmit={signIn}>
          <div className="eyebrow">Private operations control plane</div>
          <h1>NEXUS</h1>
          <p className="muted">Sign in with the locally configured administrator password.</p>
          <label>
            Administrator password
            <input
              type="password"
              autoComplete="current-password"
              required
              maxLength={256}
              value={password}
              onChange={(event) => setPassword(event.target.value)}
            />
          </label>
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          <button className="button" type="submit" disabled={busy}>
            {busy ? 'Signing in…' : 'Sign in'}
          </button>
        </form>
      </div>
    );

  return (
    <div className="app-frame">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Navigation />
      <div className="app-main">
        <div className="auth-toolbar">
          {error && <span role="alert">{error}</span>}
          <button className="button secondary" disabled={busy} onClick={() => void signOut()}>
            Sign out
          </button>
        </div>
        <main id="main" className="shell">
          {children}
        </main>
      </div>
    </div>
  );
}

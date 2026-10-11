import { describe, expect, it } from 'vitest';
import { ADMIN_SESSION_TTL_SECONDS, createAdminAuth } from './auth.js';

const password = 'nexus-test-password-with-at-least-32-bytes';

describe('signed admin sessions', () => {
  it('rejects weak secrets, tampering, expired sessions, and invalid CSRF values', () => {
    expect(() => createAdminAuth('short')).toThrow(/at least 32 bytes/);
    const auth = createAdminAuth(password);
    const now = Date.UTC(2026, 9, 12);
    const session = auth.createSession(now);
    expect(session.expiresAt).toBe(Math.floor(now / 1000) + ADMIN_SESSION_TTL_SECONDS);
    expect(auth.verifySession(session.token, now)).toEqual({
      csrfToken: session.csrfToken,
      expiresAt: session.expiresAt,
    });
    expect(auth.verifySession(`${session.token}x`, now)).toBeNull();
    expect(auth.verifySession(session.token, now + ADMIN_SESSION_TTL_SECONDS * 1000)).toBeNull();
    expect(auth.verifyCsrf(session.csrfToken, session.csrfToken, session.csrfToken)).toBe(true);
    expect(auth.verifyCsrf(session.csrfToken, session.csrfToken, 'tampered')).toBe(false);
  });

  it('accepts signed session timestamps beyond ten-digit Unix seconds', () => {
    const auth = createAdminAuth(password);
    const now = Date.UTC(2300, 0, 1);
    const session = auth.createSession(now);
    expect(session.expiresAt.toString()).toHaveLength(11);
    expect(auth.verifySession(session.token, now)?.expiresAt).toBe(session.expiresAt);
  });
});

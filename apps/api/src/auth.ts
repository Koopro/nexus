import { createHash, createHmac, randomBytes, timingSafeEqual } from 'node:crypto';

export const ADMIN_SESSION_TTL_SECONDS = 12 * 60 * 60;

export type AdminSession = { token: string; csrfToken: string; expiresAt: number };

export function createAdminAuth(password: string) {
  if (Buffer.byteLength(password, 'utf8') < 32)
    throw new Error('NEXUS_ADMIN_PASSWORD must contain at least 32 bytes');

  const secret = createHmac('sha256', Buffer.from(password, 'utf8'))
    .update(randomBytes(32))
    .digest();
  const revokedSessions = new Map<string, number>();
  const sign = (value: string) => createHmac('sha256', secret).update(value).digest('hex');
  const sessionFingerprint = (token: string) => createHash('sha256').update(token).digest('hex');
  const constantTimeEqual = (left: string, right: string) =>
    timingSafeEqual(
      createHash('sha256').update(left).digest(),
      createHash('sha256').update(right).digest(),
    );
  const verifySession = (token: string | undefined, now = Date.now()) => {
    if (!token) return null;
    const match = /^(\d{1,12})\.([a-f0-9]{64})$/.exec(token);
    if (!match) return null;
    const expiresAt = Number(match[1]);
    const currentSeconds = Math.floor(now / 1000);
    if (expiresAt <= currentSeconds || expiresAt > currentSeconds + ADMIN_SESSION_TTL_SECONDS)
      return null;
    const expectedSignature = sign(`session:${match[1]}`);
    if (!constantTimeEqual(match[2]!, expectedSignature)) return null;
    for (const [fingerprint, revokedAt] of revokedSessions)
      if (revokedAt <= currentSeconds) revokedSessions.delete(fingerprint);
    if (revokedSessions.has(sessionFingerprint(token))) return null;
    return { csrfToken: sign(`csrf:${token}`), expiresAt };
  };

  return {
    verifyPassword(candidate: string) {
      return constantTimeEqual(candidate, password);
    },
    createSession(now = Date.now()): AdminSession {
      const expiresAt = Math.floor(now / 1000) + ADMIN_SESSION_TTL_SECONDS;
      const payload = String(expiresAt);
      const token = `${payload}.${sign(`session:${payload}`)}`;
      return { token, csrfToken: sign(`csrf:${token}`), expiresAt };
    },
    verifySession,
    revokeSession(token: string, now = Date.now()) {
      const session = verifySession(token, now);
      if (!session) return false;
      if (revokedSessions.size >= 100_000) return false;
      revokedSessions.set(sessionFingerprint(token), session.expiresAt);
      return true;
    },
    verifyCsrf(expected: string, cookie: string | undefined, header: string | undefined) {
      return (
        typeof cookie === 'string' &&
        typeof header === 'string' &&
        constantTimeEqual(cookie, expected) &&
        constantTimeEqual(header, expected)
      );
    },
  };
}

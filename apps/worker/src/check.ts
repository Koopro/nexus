import { checkDestination, requestPinnedHttp } from './network.js';

const SERVICE_CHECK_TIMEOUT_MS = 8_000;

export type CheckTarget = { url: string; expectedStatus: number };
export type CheckResult = {
  status: 'healthy' | 'unhealthy';
  statusCode?: number;
  latencyMs?: number;
  errorMessage?: string;
};

type HttpProbe = (url: URL) => Promise<number>;

const pinnedGet: HttpProbe = async (url) => {
  const addresses = await checkDestination(url, SERVICE_CHECK_TIMEOUT_MS);
  return requestPinnedHttp(url, addresses, SERVICE_CHECK_TIMEOUT_MS, 'GET');
};

/** Service checks apply the same destination policy and address pinning as network probes. */
export async function checkHttp(
  target: CheckTarget,
  probe: HttpProbe = pinnedGet,
): Promise<CheckResult> {
  const started = performance.now();
  try {
    const statusCode = await probe(new URL(target.url));
    const latencyMs = Math.round(performance.now() - started);
    return statusCode === target.expectedStatus
      ? { status: 'healthy', statusCode, latencyMs }
      : {
          status: 'unhealthy',
          statusCode,
          latencyMs,
          errorMessage: `Expected HTTP ${target.expectedStatus}, got ${statusCode}`,
        };
  } catch (error) {
    const message = error instanceof Error ? error.message : '';
    return {
      status: 'unhealthy',
      latencyMs: Math.round(performance.now() - started),
      errorMessage:
        message === 'PROBE_TIMEOUT'
          ? 'Request timed out'
          : message === 'TARGET_POLICY_BLOCKED'
            ? 'Destination blocked by policy'
            : 'Request failed',
    };
  }
}

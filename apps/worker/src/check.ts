export type CheckTarget = { url: string; expectedStatus: number };
export type CheckResult = {
  status: 'healthy' | 'unhealthy';
  statusCode?: number;
  latencyMs?: number;
  errorMessage?: string;
};

export async function checkHttp(
  target: CheckTarget,
  fetcher: typeof fetch = fetch,
): Promise<CheckResult> {
  const started = performance.now();
  try {
    const response = await fetcher(target.url, {
      method: 'GET',
      redirect: 'manual',
      signal: AbortSignal.timeout(8_000),
    });
    const latencyMs = Math.round(performance.now() - started);
    return response.status === target.expectedStatus
      ? { status: 'healthy', statusCode: response.status, latencyMs }
      : {
          status: 'unhealthy',
          statusCode: response.status,
          latencyMs,
          errorMessage: `Expected HTTP ${target.expectedStatus}, got ${response.status}`,
        };
  } catch (error) {
    return {
      status: 'unhealthy',
      latencyMs: Math.round(performance.now() - started),
      errorMessage:
        error instanceof Error && error.name === 'TimeoutError'
          ? 'Request timed out'
          : 'Request failed',
    };
  }
}

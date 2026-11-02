import { lookup as dnsLookup, Resolver } from 'node:dns/promises';
import { request as httpRequest } from 'node:http';
import { request as httpsRequest } from 'node:https';
import { connect as netConnect } from 'node:net';
import { performance } from 'node:perf_hooks';
import { isDestinationAllowed, isNetworkAddressAllowed } from '@nexus/contracts';
import { isIP } from 'node:net';

export type NetworkCheckTarget = {
  checkType: 'http' | 'tcp' | 'dns';
  host: string;
  url: string | null;
  port: number | null;
  resolver: string | null;
  expectedStatus: number | null;
  timeoutMs: number;
};

type ResolvedAddress = { address: string; family: number };
type ProbeDependencies = {
  lookup?: (host: string) => Promise<ResolvedAddress[]>;
  connect?: (address: ResolvedAddress, port: number, timeoutMs: number) => Promise<void>;
  requestHttp?: (url: URL, addresses: ResolvedAddress[], timeoutMs: number) => Promise<number>;
  resolveDns?: (host: string, resolver: string | null, timeoutMs: number) => Promise<boolean>;
  now?: () => number;
};

export type NetworkProbeResult = {
  status: 'healthy' | 'degraded' | 'unreachable';
  latencyMs: number | null;
  statusCode: number | null;
  errorCode: string | null;
};

export type NetworkTelemetryAdapter<Target = NetworkCheckTarget> = {
  name: string;
  supports: (target: Target) => boolean;
  collectReadOnly: (target: Target) => Promise<Record<string, number | string | null>>;
};

export const networkTelemetryAdapters: readonly NetworkTelemetryAdapter[] = [];

export const isProbeAddressAllowed = isNetworkAddressAllowed;

const safeProbeErrorCodes = new Set([
  'CONNECTION_FAILED',
  'CONNECTION_REFUSED',
  'DNS_NAME_REQUIRED',
  'DNS_NO_ANSWER',
  'PROBE_TIMEOUT',
  'RESOLVER_POLICY_BLOCKED',
  'TARGET_POLICY_BLOCKED',
  'UNEXPECTED_HTTP_STATUS',
]);

function normalizeHost(host: string) {
  return host.replace(/^\[|\]$/g, '');
}

function assertDestinationAllowed(host: string, port?: number) {
  if (!isDestinationAllowed(host, port)) throw new Error('TARGET_POLICY_BLOCKED');
}

async function resolveAddresses(host: string): Promise<ResolvedAddress[]> {
  assertDestinationAllowed(host);
  const literal = normalizeHost(host);
  if (isIP(literal)) return [{ address: literal, family: isIP(literal) }];
  // Containers commonly lack IPv6 routes, so IPv4 answers are tried first.
  const addresses = await dnsLookup(literal, { all: true, order: 'ipv4first' });
  if (!addresses.length) throw new Error('DNS_NO_ANSWER');
  return addresses;
}

function assertAddressesAllowed(addresses: ResolvedAddress[]) {
  if (!addresses.length || addresses.some(({ address }) => !isProbeAddressAllowed(address)))
    throw new Error('TARGET_POLICY_BLOCKED');
}

function connectToAddress(address: ResolvedAddress, port: number, timeoutMs: number) {
  return new Promise<void>((resolve, reject) => {
    const socket = netConnect({ host: address.address, family: address.family, port });
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error('PROBE_TIMEOUT'));
    }, timeoutMs);
    socket.once('connect', () => {
      clearTimeout(timer);
      socket.destroy();
      resolve();
    });
    socket.once('error', (error: NodeJS.ErrnoException) => {
      clearTimeout(timer);
      reject(
        new Error(
          error.code === 'ECONNREFUSED'
            ? 'CONNECTION_REFUSED'
            : error.code === 'ETIMEDOUT'
              ? 'PROBE_TIMEOUT'
              : 'CONNECTION_FAILED',
        ),
      );
    });
  });
}

/** Tries each approved address in order, within one overall time budget. */
async function firstReachable<T>(
  addresses: ResolvedAddress[],
  timeoutMs: number,
  attempt: (address: ResolvedAddress, remainingMs: number) => Promise<T>,
) {
  const deadline = performance.now() + timeoutMs;
  let failure: unknown = new Error('CONNECTION_FAILED');
  for (const address of addresses) {
    const remainingMs = Math.ceil(deadline - performance.now());
    if (remainingMs <= 0) throw new Error('PROBE_TIMEOUT');
    try {
      return await attempt(address, remainingMs);
    } catch (error) {
      failure = error;
    }
  }
  throw failure;
}

/** Resolves and approves every answer for a URL, so a mixed answer set is refused outright. */
export async function checkDestination(url: URL, timeoutMs: number) {
  assertDestinationAllowed(
    url.hostname,
    Number(url.port || (url.protocol === 'https:' ? 443 : 80)),
  );
  const addresses = await withTimeout(resolveAddresses(url.hostname), timeoutMs);
  assertAddressesAllowed(addresses);
  return addresses;
}

async function withTimeout<T>(operation: Promise<T>, timeoutMs: number): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  try {
    return await Promise.race([
      operation,
      new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => reject(new Error('PROBE_TIMEOUT')), timeoutMs);
      }),
    ]);
  } finally {
    if (timer) clearTimeout(timer);
  }
}

export function requestPinnedHttp(
  url: URL,
  addresses: ResolvedAddress[],
  timeoutMs: number,
  method: 'GET' | 'HEAD' = 'HEAD',
) {
  return firstReachable(addresses, timeoutMs, (address, remainingMs) =>
    requestAddress(url, address, remainingMs, method),
  );
}

function requestAddress(
  url: URL,
  address: ResolvedAddress,
  timeoutMs: number,
  method: 'GET' | 'HEAD',
) {
  return new Promise<number>((resolve, reject) => {
    const deadline = setTimeout(() => {
      request.destroy(new Error('PROBE_TIMEOUT'));
    }, timeoutMs);
    const request = (url.protocol === 'https:' ? httpsRequest : httpRequest)(
      url,
      {
        method,
        headers: { 'User-Agent': 'NEXUS-read-only-monitor/1' },
        timeout: timeoutMs,
        // Node's connection racing asks for every address, with a different callback shape.
        lookup: (_hostname, options, callback) => {
          if (options.all) callback(null, [address] as never);
          else callback(null, address.address, address.family);
        },
      },
      (response) => {
        clearTimeout(deadline);
        const status = response.statusCode ?? 0;
        response.destroy();
        resolve(status);
      },
    );
    request.once('timeout', () => {
      request.destroy(new Error('PROBE_TIMEOUT'));
    });
    request.once('error', (error: NodeJS.ErrnoException) => {
      clearTimeout(deadline);
      reject(
        new Error(
          error.message === 'PROBE_TIMEOUT'
            ? 'PROBE_TIMEOUT'
            : error.code === 'ECONNREFUSED'
              ? 'CONNECTION_REFUSED'
              : 'CONNECTION_FAILED',
        ),
      );
    });
    request.end();
  });
}

async function resolveWithServer(host: string, server: string | null, timeoutMs: number) {
  const resolver = new Resolver();
  if (server) {
    const address = normalizeHost(server);
    assertDestinationAllowed(address);
    if (!isIP(address) || !isProbeAddressAllowed(address))
      throw new Error('RESOLVER_POLICY_BLOCKED');
    resolver.setServers([address]);
  }
  let timeout: NodeJS.Timeout | undefined;
  try {
    return await Promise.race([
      Promise.allSettled([resolver.resolve4(host), resolver.resolve6(host)]).then((results) =>
        results.some((result) => result.status === 'fulfilled' && result.value.length > 0),
      ),
      new Promise<never>((_resolve, reject) => {
        timeout = setTimeout(() => {
          resolver.cancel();
          reject(new Error('PROBE_TIMEOUT'));
        }, timeoutMs);
      }),
    ]);
  } finally {
    if (timeout) clearTimeout(timeout);
  }
}

export async function checkNetworkTarget(
  target: NetworkCheckTarget,
  dependencies: ProbeDependencies = {},
): Promise<NetworkProbeResult> {
  const start = (dependencies.now ?? (() => performance.now()))();
  const elapsed = () =>
    Math.max(0, Math.round((dependencies.now ?? (() => performance.now()))() - start));
  try {
    let statusCode: number | null = null;
    if (target.checkType === 'dns') {
      assertDestinationAllowed(target.host);
      if (isIP(normalizeHost(target.host))) throw new Error('DNS_NAME_REQUIRED');
      const resolved = await (dependencies.resolveDns ?? resolveWithServer)(
        normalizeHost(target.host),
        target.resolver,
        target.timeoutMs,
      );
      if (!resolved) throw new Error('DNS_NO_ANSWER');
    } else {
      assertDestinationAllowed(target.host, target.checkType === 'tcp' ? target.port! : undefined);
      const addresses = await withTimeout(
        (dependencies.lookup ?? resolveAddresses)(target.host),
        target.timeoutMs,
      );
      assertAddressesAllowed(addresses);
      if (target.checkType === 'tcp') {
        await firstReachable(addresses, target.timeoutMs, (address, remainingMs) =>
          (dependencies.connect ?? connectToAddress)(address, target.port!, remainingMs),
        );
      } else {
        const url = new URL(target.url!);
        assertDestinationAllowed(
          url.hostname,
          Number(url.port || (url.protocol === 'https:' ? 443 : 80)),
        );
        statusCode = await (dependencies.requestHttp ?? requestPinnedHttp)(
          url,
          addresses,
          target.timeoutMs,
        );
        return {
          status: statusCode === target.expectedStatus ? 'healthy' : 'degraded',
          latencyMs: elapsed(),
          statusCode,
          errorCode: statusCode === target.expectedStatus ? null : 'UNEXPECTED_HTTP_STATUS',
        };
      }
    }

    return { status: 'healthy', latencyMs: elapsed(), statusCode: null, errorCode: null };
  } catch (cause) {
    const message = cause instanceof Error ? cause.message : '';
    const code = cause instanceof Error ? (cause as NodeJS.ErrnoException).code : undefined;
    const errorCode = safeProbeErrorCodes.has(message)
      ? message
      : code === 'ENOTFOUND'
        ? 'DNS_NO_ANSWER'
        : code === 'EAI_AGAIN'
          ? 'DNS_TEMPORARY_FAILURE'
          : 'PROBE_FAILED';
    return {
      status: 'unreachable',
      latencyMs: elapsed(),
      statusCode: null,
      errorCode: /^[A-Z0-9_]{1,64}$/.test(errorCode) ? errorCode : 'PROBE_FAILED',
    };
  }
}

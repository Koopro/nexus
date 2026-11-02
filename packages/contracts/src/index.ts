import { isIP } from 'node:net';
import { z } from 'zod';

export const NEXUS_VERSION = '1.0.0-rc.1';

type UpdateShape<T extends z.ZodRawShape> = {
  [K in keyof T]: z.ZodOptional<T[K] extends z.ZodDefault<infer Inner> ? Inner : T[K]>;
};

/**
 * Makes every field optional for a partial update. Defaults are removed first, because Zod applies
 * a default inside an optional field, which would reset every field the caller left out.
 */
function updateFields<T extends z.ZodRawShape>(fields: T) {
  return Object.fromEntries(
    Object.entries(fields).map(([name, field]) => [
      name,
      ((field instanceof z.ZodDefault ? field.removeDefault() : field) as z.ZodType).optional(),
    ]),
  ) as unknown as UpdateShape<T>;
}

const blockedDestinationHostnames = new Set([
  'localhost',
  'api',
  'db',
  'web',
  'worker',
  'migrate',
  'host.docker.internal',
  'gateway.docker.internal',
]);
const blockedDestinationPorts = new Set([22, 2375, 2376, 3000, 3001, 5432, 6443]);

/** Probes never reach NEXUS internals, Docker aliases, or known administrative ports. */
export function isDestinationAllowed(host: string, port?: number) {
  const normalized = host
    .replace(/^\[|\]$/g, '')
    .toLowerCase()
    .replace(/\.$/, '');
  if (
    blockedDestinationHostnames.has(normalized) ||
    normalized.endsWith('.localhost') ||
    normalized.endsWith('.docker.internal') ||
    (port !== undefined && blockedDestinationPorts.has(port))
  )
    return false;
  return isIP(normalized) === 0 || isNetworkAddressAllowed(normalized);
}

const logicalServiceReferenceSchema = z.number().int().positive().max(2_147_483_647).nullable();

const serviceUrlSchema = z
  .string()
  .trim()
  .url()
  .refine((value) => /^https?:\/\//.test(value), 'URL must use HTTP or HTTPS')
  .refine((value) => {
    const url = new URL(value);
    return !url.username && !url.password;
  }, 'URL must not contain embedded credentials')
  .refine((value) => {
    const url = new URL(value);
    return isDestinationAllowed(
      url.hostname,
      Number(url.port || (url.protocol === 'https:' ? 443 : 80)),
    );
  }, 'URL targets an address or port that NEXUS does not probe');

export const serviceInputSchema = z.object({
  name: z.string().trim().min(1).max(120),
  description: z.string().trim().max(500).optional().default(''),
  url: serviceUrlSchema,
  intervalSeconds: z.number().int().min(15).max(86_400).default(60),
  failureThreshold: z.number().int().min(1).max(20).default(3),
  expectedStatus: z.number().int().min(100).max(599).default(200),
  enabled: z.boolean().default(true),
  logicalServiceId: logicalServiceReferenceSchema.default(null),
});

export type ServiceInput = z.infer<typeof serviceInputSchema>;

export const serviceUpdateSchema = z
  .object({
    name: z.string().trim().min(1).max(120).optional(),
    description: z.string().trim().max(500).optional(),
    url: serviceUrlSchema.optional(),
    intervalSeconds: z.number().int().min(15).max(86_400).optional(),
    failureThreshold: z.number().int().min(1).max(20).optional(),
    expectedStatus: z.number().int().min(100).max(599).optional(),
    enabled: z.boolean().optional(),
    logicalServiceId: logicalServiceReferenceSchema.optional(),
  })
  .strict()
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type ServiceUpdate = z.infer<typeof serviceUpdateSchema>;

export const serviceStatusSchema = z.enum(['healthy', 'unhealthy', 'stale', 'pending', 'disabled']);
export type ServiceStatus = z.infer<typeof serviceStatusSchema>;

export const acknowledgementSchema = z.object({
  actor: z.string().trim().min(1).max(100).default('local-operator'),
  note: z.string().trim().max(500).optional(),
});

export const incidentResolutionSchema = acknowledgementSchema;

export type ApiError = { error: { code: string; message: string; details?: unknown } };

export const dockerContainerSchema = z.object({
  containerId: z.string().min(1),
  resourceKey: z.string().min(1).max(512).optional(),
  name: z.string().min(1),
  image: z.string().min(1),
  state: z.string().min(1),
  health: z.string().nullable(),
  restartCount: z.number().int().nonnegative(),
  startedAt: z.string().datetime().nullable(),
  status: z.string().min(1),
});

export const hostMetricsSchema = z.object({
  cpuPercent: z.number().int().min(0).max(100).nullable(),
  memoryTotalBytes: z.number().int().nonnegative(),
  memoryAvailableBytes: z.number().int().nonnegative(),
  diskTotalBytes: z.number().int().nonnegative(),
  diskAvailableBytes: z.number().int().nonnegative(),
  uptimeSeconds: z.number().int().nonnegative(),
  networkRxBytes: z.number().int().nonnegative(),
  networkTxBytes: z.number().int().nonnegative(),
});

export const collectorSnapshotSchema = z.object({
  collectedAt: z.string().datetime(),
  hostname: z.string().trim().min(1).max(253).nullable().default(null),
  host: hostMetricsSchema,
  docker: z.object({
    available: z.boolean(),
    containers: z.array(dockerContainerSchema).max(2_000),
  }),
});

export type CollectorSnapshot = z.infer<typeof collectorSnapshotSchema>;

export const infrastructureOverviewSchema = z.object({
  host: hostMetricsSchema
    .extend({
      id: z.number().int().positive(),
      hostname: z.string().nullable(),
      dockerAvailable: z.boolean(),
      observedAt: z.string().datetime(),
    })
    .nullable(),
  containers: z.array(
    dockerContainerSchema.extend({
      resourceKey: z.string().min(1).max(512),
      firstSeenAt: z.string().datetime(),
      observedAt: z.string().datetime(),
    }),
  ),
  dockerAvailable: z.boolean(),
  available: z.boolean(),
  stale: z.boolean(),
});

export type InfrastructureOverview = z.infer<typeof infrastructureOverviewSchema>;

const networkHostnameSchema = z
  .string()
  .trim()
  .min(1)
  .max(253)
  .refine(
    (value) =>
      value === value.trim() &&
      !value.includes('://') &&
      !/[/?#@]/.test(value) &&
      isDestinationAllowed(value) &&
      (value.includes(':')
        ? /^\[[0-9a-fA-F:]+\]$/.test(value) &&
          isIP(value.replace(/^\[|\]$/g, '')) === 6 &&
          isNetworkAddressAllowed(value)
        : /^(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)(?:\.(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?))*\.?$/.test(
            value,
          ) &&
          (!/^[0-9.]+$/.test(value) || (isIP(value) === 4 && isNetworkAddressAllowed(value)))),
    'Enter a hostname or IP address without a scheme, credentials, path, or port',
  );

export function isNetworkAddressAllowed(address: string) {
  const unwrapped = address.replace(/^\[|\]$/g, '');
  const version = isIP(unwrapped);
  if (version === 4) {
    const [a, b, c, d] = unwrapped.split('.').map(Number);
    if ([a, b, c, d].some((octet) => octet! < 0 || octet! > 255)) return false;
    return !(
      a === 0 ||
      a === 127 ||
      (a === 169 && b === 254) ||
      a! >= 224 ||
      (a === 100 && b! >= 64 && b! <= 127) ||
      (a === 192 && b === 88 && c === 99) ||
      (a === 192 && b === 0 && (c === 0 || c === 2)) ||
      (a === 198 && (b === 18 || b === 19 || (b === 51 && c === 100))) ||
      (a === 203 && b === 0 && c === 113) ||
      (a === 255 && b === 255 && c === 255 && d === 255)
    );
  }
  if (version !== 6) return false;
  const groups = expandIpv6(unwrapped);
  if (!groups) return false;
  if (groups.slice(0, 6).every((group) => group === 0)) return false;
  if ((groups[0]! & 0xffc0) === 0xfe80 || (groups[0]! & 0xff00) === 0xff00) return false;
  if ((groups[0]! & 0xffc0) === 0xfec0 || groups[0] === 0x2002) return false;
  if (groups[0] === 0x2001 && groups[1]! <= 0x01ff) return false;
  if (groups[0] === 0x0064 && groups[1] === 0xff9b && (groups[2] === 0 || groups[2] === 1))
    return false;
  if (groups[0] === 0x2001 && groups[1] === 0x0db8) return false;
  if (groups.slice(0, 5).every((group) => group === 0) && groups[5] === 0xffff) {
    const high = groups[6]!;
    const low = groups[7]!;
    return isNetworkAddressAllowed(`${high >>> 8}.${high & 255}.${low >>> 8}.${low & 255}`);
  }
  return true;
}

function expandIpv6(address: string) {
  if (address.includes('.')) {
    const separator = address.lastIndexOf(':');
    const embedded = address.slice(separator + 1);
    if (isIP(embedded) !== 4) return null;
    const [a, b, c, d] = embedded.split('.').map(Number);
    address = `${address.slice(0, separator)}:${((a! << 8) | b!).toString(16)}:${((c! << 8) | d!).toString(16)}`;
  }
  const parts = address.split('::');
  if (parts.length > 2) return null;
  const left = parts[0] ? parts[0].split(':') : [];
  const right = parts[1] ? parts[1].split(':') : [];
  const missing = 8 - left.length - right.length;
  if ((parts.length === 1 && missing !== 0) || missing < 0) return null;
  const groups = [...left, ...Array(Math.max(0, missing)).fill('0'), ...right].map((item) =>
    Number.parseInt(item || '0', 16),
  );
  return groups.length === 8 && groups.every(Number.isFinite) ? groups : null;
}

const networkTargetFields = {
  name: z.string().trim().min(1).max(120),
  targetType: z.enum([
    'network_device',
    'host',
    'gateway',
    'dns_resolver',
    'tcp_service',
    'http_endpoint',
  ]),
  checkType: z.enum(['http', 'tcp', 'dns']),
  host: networkHostnameSchema,
  url: z.string().trim().max(512).nullable().default(null),
  port: z.number().int().min(1).max(65535).nullable().default(null),
  resolver: z.string().trim().max(45).nullable().default(null),
  expectedStatus: z.number().int().min(100).max(599).nullable().default(null),
  description: z.string().trim().max(500).default(''),
  tags: z.array(z.string().trim().min(1).max(40)).max(20).default([]),
  location: z.string().trim().max(120).nullable().default(null),
  logicalServiceId: z.number().int().positive().max(2_147_483_647).nullable().default(null),
  parentTargetId: z.number().int().positive().max(2_147_483_647).nullable().default(null),
  enabled: z.boolean().default(true),
  intervalSeconds: z.number().int().min(30).max(86400).default(60),
  timeoutMs: z.number().int().min(250).max(30000).default(3000),
  staleAfterSeconds: z.number().int().min(60).max(604800).default(180),
  failureThreshold: z.number().int().min(1).max(10).default(3),
  recoveryThreshold: z.number().int().min(1).max(10).default(1),
};

const networkTargetObjectSchema = z.object(networkTargetFields).strict();

export const networkTargetInputSchema = networkTargetObjectSchema.superRefine((target, context) => {
  const expected = {
    http: { url: true, port: false, expectedStatus: true },
    tcp: { url: false, port: true, expectedStatus: false },
    dns: { url: false, port: false, expectedStatus: false },
  }[target.checkType];
  if (Boolean(target.url) !== expected.url)
    context.addIssue({
      code: 'custom',
      path: ['url'],
      message: 'URL is required only for HTTP checks',
    });
  if ((target.port !== null) !== expected.port)
    context.addIssue({
      code: 'custom',
      path: ['port'],
      message: 'Port is required only for TCP checks',
    });
  if ((target.expectedStatus !== null) !== expected.expectedStatus)
    context.addIssue({
      code: 'custom',
      path: ['expectedStatus'],
      message: 'Expected status is required only for HTTP checks',
    });
  if (target.checkType === 'http' && target.url) {
    try {
      const url = new URL(target.url);
      const targetHost = target.host
        .replace(/^\[|\]$/g, '')
        .toLowerCase()
        .replace(/\.$/, '');
      if (
        !['http:', 'https:'].includes(url.protocol) ||
        url.username ||
        url.password ||
        url.hash ||
        url.search ||
        url.hostname
          .toLowerCase()
          .replace(/^\[|\]$/g, '')
          .replace(/\.$/, '') !== targetHost
      )
        throw new Error('invalid URL policy');
    } catch {
      context.addIssue({
        code: 'custom',
        path: ['url'],
        message:
          'Use an HTTP(S) URL for the configured host without credentials, query, or fragment',
      });
    }
  }
  if (target.checkType !== 'dns' && target.resolver !== null)
    context.addIssue({
      code: 'custom',
      path: ['resolver'],
      message: 'A resolver can be configured only for DNS checks',
    });
  if (
    target.checkType === 'dns' &&
    target.resolver &&
    (isIP(target.resolver.replace(/^\[|\]$/g, '')) === 0 ||
      !isNetworkAddressAllowed(target.resolver))
  )
    context.addIssue({
      code: 'custom',
      path: ['resolver'],
      message: 'Resolver must be an IP address',
    });
  if (target.checkType === 'dns' && isIP(target.host.replace(/^\[|\]$/g, '')) !== 0)
    context.addIssue({
      code: 'custom',
      path: ['host'],
      message: 'DNS checks require a hostname, not an IP literal',
    });
  if (target.targetType === 'http_endpoint' && target.checkType !== 'http')
    context.addIssue({
      code: 'custom',
      path: ['checkType'],
      message: 'HTTP endpoint targets require an HTTP check',
    });
  if (target.targetType === 'tcp_service' && target.checkType !== 'tcp')
    context.addIssue({
      code: 'custom',
      path: ['checkType'],
      message: 'TCP service targets require a TCP check',
    });
  if (target.targetType === 'dns_resolver' && target.checkType !== 'dns')
    context.addIssue({
      code: 'custom',
      path: ['checkType'],
      message: 'DNS resolver targets require a DNS check',
    });
});
export type NetworkTargetInput = z.infer<typeof networkTargetInputSchema>;
export const networkTargetUpdateSchema = z
  .object(updateFields(networkTargetFields))
  .strict()
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type NetworkTargetUpdate = z.infer<typeof networkTargetUpdateSchema>;

export const networkObservationSchema = z.object({
  id: z.number().int().positive(),
  targetId: z.number().int().positive(),
  status: z.enum(['healthy', 'degraded', 'unreachable']),
  latencyMs: z.number().int().nonnegative().nullable(),
  statusCode: z.number().int().nullable(),
  errorCode: z.string().nullable(),
  observedAt: z.string().datetime(),
});

export const networkTargetStatusSchema = z.enum([
  'healthy',
  'degraded',
  'unreachable',
  'unknown',
  'stale',
  'disabled',
]);

export const networkOverviewSchema = z.object({
  targets: z.array(
    networkTargetObjectSchema.extend({
      id: z.number().int().positive(),
      consecutiveFailures: z.number().int().nonnegative(),
      consecutiveSuccesses: z.number().int().nonnegative(),
      lastStatus: z.enum(['healthy', 'degraded', 'unreachable']).nullable(),
      lastCheckedAt: z.string().datetime().nullable(),
      lastLatencyMs: z.number().int().nonnegative().nullable(),
      createdAt: z.string().datetime(),
      updatedAt: z.string().datetime(),
      status: networkTargetStatusSchema,
      stale: z.boolean(),
      logicalService: z.object({ id: z.number(), slug: z.string(), name: z.string() }).nullable(),
      parent: z.object({ id: z.number(), name: z.string() }).nullable(),
    }),
  ),
  telemetry: z.object({
    vendorAdapters: z.literal('unsupported'),
    icmp: z.literal('unsupported'),
  }),
});

const slugSchema = z
  .string()
  .trim()
  .toLowerCase()
  .min(1)
  .max(100)
  .regex(/^[a-z0-9]+(?:-[a-z0-9]+)*$/, 'Slug must contain lowercase letters, numbers, and hyphens');

const optionalHttpUrl = z
  .string()
  .trim()
  .url()
  .refine((value) => /^https?:\/\//.test(value), 'Endpoint must use HTTP or HTTPS')
  .refine((value) => {
    const url = new URL(value);
    return !url.username && !url.password;
  }, 'Endpoint must not contain embedded credentials')
  .nullable()
  .optional();

const logicalServiceFields = {
  slug: slugSchema,
  name: z.string().trim().min(1).max(120),
  description: z.string().trim().max(1000).default(''),
  category: z.string().trim().max(80).nullable().default(null),
  tags: z.array(z.string().trim().min(1).max(40)).max(20).default([]),
  environment: z.string().trim().max(80).nullable().default(null),
  endpoint: optionalHttpUrl,
  enabled: z.boolean().default(true),
};

export const logicalServiceInputSchema = z.object(logicalServiceFields);
export const logicalServiceUpdateSchema = z
  .object(updateFields(logicalServiceFields))
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type LogicalServiceInput = z.infer<typeof logicalServiceInputSchema>;
export type LogicalServiceUpdate = z.infer<typeof logicalServiceUpdateSchema>;

export const serviceResourceInputSchema = z.object({
  resourceKey: z.string().trim().min(1).max(512),
  description: z.string().trim().max(300).default(''),
});
export const serviceResourceUpdateSchema = z
  .object({
    resourceKey: z.string().trim().min(1).max(512).optional(),
    description: z.string().trim().max(300).optional(),
  })
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type ServiceResourceInput = z.infer<typeof serviceResourceInputSchema>;
export type ServiceResourceUpdate = z.infer<typeof serviceResourceUpdateSchema>;

export const serviceDependencyInputSchema = z.object({
  dependsOnServiceId: z.number().int().positive().max(2_147_483_647),
  type: z.string().trim().min(1).max(60).default('depends_on'),
  description: z.string().trim().max(300).default(''),
});
export type ServiceDependencyInput = z.infer<typeof serviceDependencyInputSchema>;
export const serviceDependencyUpdateSchema = z
  .object({
    dependsOnServiceId: z.number().int().positive().max(2_147_483_647).optional(),
    type: z.string().trim().min(1).max(60).optional(),
    description: z.string().trim().max(300).optional(),
  })
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type ServiceDependencyUpdate = z.infer<typeof serviceDependencyUpdateSchema>;

export const logicalServiceStatusSchema = z.enum([
  'healthy',
  'degraded',
  'unhealthy',
  'unavailable',
  'unknown',
  'stale',
]);
export type TopologyServiceStatus = z.infer<typeof logicalServiceStatusSchema>;

export const topologyResourceSchema = dockerContainerSchema.extend({
  firstSeenAt: z.string().datetime(),
  observedAt: z.string().datetime(),
});

export const topologyResourceMappingSchema = z.object({
  id: z.number().int().positive(),
  resourceKey: z.string().min(1).max(512),
  description: z.string(),
  observationStatus: z.enum(['observed', 'missing', 'unavailable', 'stale', 'unknown']),
  containers: z.array(topologyResourceSchema),
});

export const topologyServiceSchema = z.object({
  id: z.number().int().positive(),
  slug: slugSchema,
  name: z.string(),
  description: z.string(),
  category: z.string().nullable(),
  tags: z.array(z.string()),
  environment: z.string().nullable(),
  endpoint: z.string().nullable(),
  enabled: z.boolean(),
  status: logicalServiceStatusSchema,
  resources: z.array(topologyResourceMappingSchema),
  dependencies: z.array(
    z.object({
      id: z.number().int().positive(),
      dependsOnServiceId: z.number().int().positive(),
      type: z.string(),
      description: z.string(),
    }),
  ),
});

export const topologySchema = z.object({
  inventory: z.object({
    status: z.enum(['available', 'stale', 'unavailable', 'missing']),
    observedAt: z.string().datetime().nullable(),
  }),
  services: z.array(topologyServiceSchema),
  dependencies: z.array(
    z.object({
      id: z.number().int().positive(),
      sourceServiceId: z.number().int().positive(),
      targetServiceId: z.number().int().positive(),
      type: z.string(),
      description: z.string(),
    }),
  ),
});
export type Topology = z.infer<typeof topologySchema>;

const backupSlugSchema = z
  .string()
  .trim()
  .toLowerCase()
  .min(1)
  .max(100)
  .regex(/^[a-z0-9]+(?:-[a-z0-9]+)*$/);
const utcTimestampSchema = z
  .string()
  .datetime()
  .refine((value) => value.endsWith('Z'), 'Timestamp must be UTC');

const backupJobFields = {
  name: z.string().trim().min(1).max(120),
  description: z.string().trim().max(500).default(''),
  logicalServiceId: z.number().int().positive().max(2_147_483_647).nullable().default(null),
  expectedIntervalSeconds: z.number().int().min(60).max(2_592_000).nullable().default(null),
  gracePeriodSeconds: z.number().int().min(0).max(2_592_000).default(3600),
  runningTimeoutSeconds: z.number().int().min(60).max(2_592_000).nullable().default(null),
  staleAfterSeconds: z.number().int().min(60).max(7_776_000).default(86_400),
  enabled: z.boolean().default(true),
};

export const backupJobInputSchema = z.object({ slug: backupSlugSchema, ...backupJobFields });
export type BackupJobInput = z.infer<typeof backupJobInputSchema>;

export const backupJobUpdateSchema = z
  .object(updateFields(backupJobFields))
  .refine((input) => Object.keys(input).length > 0, 'At least one field is required');
export type BackupJobUpdate = z.infer<typeof backupJobUpdateSchema>;

export const backupReportInputSchema = z
  .object({
    eventId: z
      .string()
      .trim()
      .min(8)
      .max(128)
      .regex(/^[A-Za-z0-9._:-]+$/),
    attemptKey: z
      .string()
      .trim()
      .min(1)
      .max(128)
      .regex(/^[A-Za-z0-9._:-]+$/),
    status: z.enum(['running', 'success', 'failure']),
    startedAt: utcTimestampSchema,
    completedAt: utcTimestampSchema.nullable().optional(),
    eventAt: utcTimestampSchema,
    durationSeconds: z.number().int().min(0).max(2_592_000).nullable().optional(),
    sizeBytes: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER).nullable().optional(),
    summary: z.string().max(500).nullable().optional(),
  })
  .strict()
  .superRefine((report, context) => {
    const started = Date.parse(report.startedAt);
    const eventAt = Date.parse(report.eventAt);
    const completed = report.completedAt ? Date.parse(report.completedAt) : null;
    if (eventAt < started)
      context.addIssue({ code: 'custom', path: ['eventAt'], message: 'Event precedes attempt' });
    if (report.status === 'running' && completed !== null)
      context.addIssue({
        code: 'custom',
        path: ['completedAt'],
        message: 'Running attempts cannot have a completion time',
      });
    if (report.status !== 'running' && completed === null)
      context.addIssue({
        code: 'custom',
        path: ['completedAt'],
        message: 'Completed attempts require a completion time',
      });
    if (completed !== null && (completed < started || completed > eventAt))
      context.addIssue({
        code: 'custom',
        path: ['completedAt'],
        message: 'Completion must be between start and report time',
      });
    if (
      completed !== null &&
      report.durationSeconds !== undefined &&
      report.durationSeconds !== null &&
      Math.abs(report.durationSeconds - (completed - started) / 1000) > 60
    )
      context.addIssue({
        code: 'custom',
        path: ['durationSeconds'],
        message: 'Duration differs from the reported timestamps by more than 60 seconds',
      });
  });
export type BackupReportInput = z.infer<typeof backupReportInputSchema>;

export const backupAttemptSchema = z.object({
  id: z.number().int().positive(),
  jobId: z.number().int().positive(),
  attemptKey: z.string(),
  status: z.enum(['running', 'success', 'failure']),
  startedAt: z.string().datetime(),
  completedAt: z.string().datetime().nullable(),
  durationSeconds: z.number().int().nullable(),
  sizeBytes: z.number().int().nullable(),
  summary: z.string().nullable(),
  observedAt: z.string().datetime(),
});

export const backupJobStatusSchema = z.enum([
  'success',
  'failure',
  'running',
  'unknown',
  'stale',
  'overdue',
]);

export const backupNotificationConfigSchema = z.object({
  configured: z.boolean(),
  serverUrl: z.string(),
  topicConfigured: z.boolean(),
  authenticationConfigured: z.boolean(),
});

export const backupInventorySchema = z.object({
  notifications: backupNotificationConfigSchema,
  notificationDelivery: z.object({
    pending: z.number().int().nonnegative(),
    retrying: z.number().int().nonnegative(),
    unconfigured: z.number().int().nonnegative(),
    failed: z.number().int().nonnegative(),
  }),
  jobs: z.array(
    backupJobInputSchema.extend({
      id: z.number().int().positive(),
      sourceType: z.string(),
      lastAttemptAt: z.string().datetime().nullable(),
      lastSuccessAt: z.string().datetime().nullable(),
      lastStatus: z.enum(['success', 'failure', 'running']).nullable(),
      observedAt: z.string().datetime().nullable(),
      createdAt: z.string().datetime(),
      updatedAt: z.string().datetime(),
      status: backupJobStatusSchema,
      logicalService: z
        .object({ id: z.number().int(), slug: z.string(), name: z.string() })
        .nullable(),
      activeConditions: z.array(
        z.object({
          kind: z.string(),
          openedAt: z.string().datetime().nullable(),
        }),
      ),
      latestAttempt: backupAttemptSchema.nullable(),
    }),
  ),
});
export type BackupInventory = z.infer<typeof backupInventorySchema>;

const namedServiceSchema = z.object({
  id: z.number().int().positive(),
  slug: z.string(),
  name: z.string(),
});

export const incidentSeveritySchema = z.enum(['critical', 'warning']);
export const incidentSubjectTypeSchema = z.enum([
  'service',
  'network_target',
  'backup_job',
  'logical_service',
  'component',
]);

export const notificationStateSchema = z.enum([
  'pending',
  'retrying',
  'unconfigured',
  'sent',
  'failed',
]);

export const incidentNotificationSchema = z.object({
  id: z.number().int().positive(),
  eventType: z.string(),
  state: notificationStateSchema,
  attempts: z.number().int().nonnegative(),
  sentAt: z.string().datetime().nullable(),
  createdAt: z.string().datetime(),
});

export const incidentSchema = z.object({
  id: z.number().int().positive(),
  state: z.enum(['open', 'resolved']),
  severity: incidentSeveritySchema,
  title: z.string(),
  conditionKind: z.string().nullable(),
  subject: z.object({
    type: incidentSubjectTypeSchema,
    id: z.number().int().positive().nullable(),
    name: z.string(),
  }),
  openedAt: z.string().datetime(),
  resolvedAt: z.string().datetime().nullable(),
  resolvedReason: z.string().nullable(),
  resolvedBy: z.string().nullable(),
  acknowledgedAt: z.string().datetime().nullable(),
  acknowledgedBy: z.string().nullable(),
  acknowledgementNote: z.string().nullable(),
  logicalService: namedServiceSchema.nullable(),
  affectedServices: z.array(namedServiceSchema),
  notifications: z.array(incidentNotificationSchema),
});
export type Incident = z.infer<typeof incidentSchema>;

export const incidentListQuerySchema = z.object({
  state: z.enum(['open', 'resolved', 'all']).default('all'),
  severity: incidentSeveritySchema.optional(),
  limit: z.coerce.number().int().min(1).max(200).default(50),
  before: z.coerce.number().int().positive().max(2_147_483_647).optional(),
});
export type IncidentListQuery = z.infer<typeof incidentListQuerySchema>;

export const incidentPageSchema = z.object({
  data: z.array(incidentSchema),
  nextBefore: z.number().int().positive().nullable(),
});

export const notificationDeliverySummarySchema = z.object({
  pending: z.number().int().nonnegative(),
  retrying: z.number().int().nonnegative(),
  unconfigured: z.number().int().nonnegative(),
  sent: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
});
export type NotificationDeliverySummary = z.infer<typeof notificationDeliverySummarySchema>;

export const notificationRecordSchema = z.object({
  id: z.number().int().positive(),
  incidentId: z.number().int().positive().nullable(),
  eventType: z.string(),
  title: z.string(),
  priority: z.number().int(),
  tags: z.array(z.string()),
  state: notificationStateSchema,
  attempts: z.number().int().nonnegative(),
  nextAttemptAt: z.string().datetime(),
  lastError: z.string().nullable(),
  sentAt: z.string().datetime().nullable(),
  createdAt: z.string().datetime(),
});
export type NotificationRecord = z.infer<typeof notificationRecordSchema>;

export const notificationListQuerySchema = z.object({
  state: notificationStateSchema.optional(),
  limit: z.coerce.number().int().min(1).max(200).default(50),
  before: z.coerce.number().int().positive().max(2_147_483_647).optional(),
});
export type NotificationListQuery = z.infer<typeof notificationListQuerySchema>;

export const notificationHistorySchema = z.object({
  configuration: backupNotificationConfigSchema,
  summary: notificationDeliverySummarySchema,
  records: z.array(notificationRecordSchema),
  nextBefore: z.number().int().positive().nullable(),
});
export type NotificationHistory = z.infer<typeof notificationHistorySchema>;

export const componentHealthStatusSchema = z.enum([
  'ok',
  'failing',
  'stale',
  'missing',
  'unconfigured',
]);
export const componentHealthSchema = z.object({
  component: z.string(),
  label: z.string(),
  status: componentHealthStatusSchema,
  consecutiveFailures: z.number().int().nonnegative(),
  lastSuccessAt: z.string().datetime().nullable(),
  lastFailureAt: z.string().datetime().nullable(),
  lastError: z.string().nullable(),
});
export type ComponentHealth = z.infer<typeof componentHealthSchema>;

export const overallHealthStateSchema = z.enum(['operational', 'degraded', 'critical', 'unknown']);
export type OverallHealthState = z.infer<typeof overallHealthStateSchema>;

export const attentionItemSchema = z.object({
  severity: z.enum(['critical', 'warning', 'info']),
  title: z.string(),
  detail: z.string(),
  href: z.string(),
});

export const overviewEventSchema = z.object({
  at: z.string().datetime(),
  kind: z.enum(['opened', 'acknowledged', 'resolved']),
  incidentId: z.number().int().positive(),
  title: z.string(),
  severity: incidentSeveritySchema,
});

export const operationsOverviewSchema = z.object({
  generatedAt: z.string().datetime(),
  health: z.object({
    state: overallHealthStateSchema,
    headline: z.string(),
    reasons: z.array(z.string()),
  }),
  components: z.array(componentHealthSchema),
  modules: z.object({
    services: z.object({
      total: z.number().int(),
      healthy: z.number().int(),
      unhealthy: z.number().int(),
      stale: z.number().int(),
      pending: z.number().int(),
      disabled: z.number().int(),
    }),
    network: z.object({
      total: z.number().int(),
      healthy: z.number().int(),
      degraded: z.number().int(),
      unreachable: z.number().int(),
      stale: z.number().int(),
      unknown: z.number().int(),
      disabled: z.number().int(),
    }),
    backups: z.object({
      total: z.number().int(),
      success: z.number().int(),
      failure: z.number().int(),
      running: z.number().int(),
      overdue: z.number().int(),
      stale: z.number().int(),
      unknown: z.number().int(),
      disabled: z.number().int(),
    }),
    logicalServices: z.object({
      total: z.number().int(),
      healthy: z.number().int(),
      degraded: z.number().int(),
      unhealthy: z.number().int(),
      other: z.number().int(),
    }),
    docker: z.object({
      inventory: z.enum(['available', 'stale', 'unavailable', 'missing']),
      total: z.number().int(),
      running: z.number().int(),
      unhealthy: z.number().int(),
      stopped: z.number().int(),
      withoutHealthcheck: z.number().int(),
    }),
    host: z
      .object({
        hostname: z.string().nullable(),
        observedAt: z.string().datetime(),
        stale: z.boolean(),
        cpuPercent: z.number().int().nullable(),
        memoryUsedPercent: z.number().int(),
        diskUsedPercent: z.number().int(),
        uptimeSeconds: z.number().int(),
      })
      .nullable(),
  }),
  incidents: z.object({
    open: z.number().int(),
    critical: z.number().int(),
    warning: z.number().int(),
    unacknowledged: z.number().int(),
    active: z.array(incidentSchema),
    recentlyResolved: z.array(incidentSchema),
  }),
  notifications: notificationDeliverySummarySchema,
  attention: z.array(attentionItemSchema),
  recentChanges: z.array(overviewEventSchema),
});
export type OperationsOverview = z.infer<typeof operationsOverviewSchema>;

export const systemStatusSchema = z.object({
  version: z.string(),
  migrations: z.object({
    applied: z.number().int(),
    latestAppliedAt: z.string().datetime().nullable(),
  }),
  components: z.array(componentHealthSchema),
  notifications: backupNotificationConfigSchema,
  backupReporting: z.object({ configured: z.boolean() }),
  session: z.object({ cookieSecure: z.boolean(), ttlSeconds: z.number().int() }),
  infrastructure: z.object({ maxAgeSeconds: z.number().int() }),
  storage: z.array(z.object({ table: z.string(), estimatedRows: z.number().int() })),
});
export type SystemStatus = z.infer<typeof systemStatusSchema>;

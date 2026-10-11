import { z } from 'zod';

export const serviceInputSchema = z.object({
  name: z.string().trim().min(1).max(120),
  description: z.string().trim().max(500).optional().default(''),
  url: z
    .string()
    .url()
    .refine((value) => /^https?:\/\//.test(value), 'URL must use HTTP or HTTPS'),
  intervalSeconds: z.number().int().min(15).max(86_400).default(60),
  failureThreshold: z.number().int().min(1).max(20).default(3),
  expectedStatus: z.number().int().min(100).max(599).default(200),
  enabled: z.boolean().default(true),
});

export type ServiceInput = z.infer<typeof serviceInputSchema>;

export const acknowledgementSchema = z.object({
  actor: z.string().trim().min(1).max(100).default('local-operator'),
  note: z.string().trim().max(500).optional(),
});

export type ApiError = { error: { code: string; message: string; details?: unknown } };

export const dockerContainerSchema = z.object({
  containerId: z.string().min(1),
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
  host: hostMetricsSchema,
  docker: z.object({
    available: z.boolean(),
    containers: z.array(dockerContainerSchema),
  }),
});

export type CollectorSnapshot = z.infer<typeof collectorSnapshotSchema>;

export const infrastructureOverviewSchema = z.object({
  host: hostMetricsSchema
    .extend({
      id: z.number().int().positive(),
      dockerAvailable: z.boolean(),
      observedAt: z.string().datetime(),
    })
    .nullable(),
  containers: z.array(
    dockerContainerSchema.extend({
      firstSeenAt: z.string().datetime(),
      observedAt: z.string().datetime(),
    }),
  ),
  dockerAvailable: z.boolean(),
  available: z.boolean(),
  stale: z.boolean(),
});

export type InfrastructureOverview = z.infer<typeof infrastructureOverviewSchema>;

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
  .object({
    slug: slugSchema.optional(),
    name: logicalServiceFields.name.optional(),
    description: logicalServiceFields.description.optional(),
    category: logicalServiceFields.category.optional(),
    tags: logicalServiceFields.tags.optional(),
    environment: logicalServiceFields.environment.optional(),
    endpoint: optionalHttpUrl,
    enabled: logicalServiceFields.enabled.optional(),
  })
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

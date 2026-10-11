import {
  bigint,
  boolean,
  index,
  integer,
  pgTable,
  serial,
  text,
  timestamp,
  uniqueIndex,
} from 'drizzle-orm/pg-core';

export const services = pgTable(
  'services',
  {
    id: serial('id').primaryKey(),
    name: text('name').notNull(),
    description: text('description').notNull().default(''),
    url: text('url').notNull(),
    intervalSeconds: integer('interval_seconds').notNull().default(60),
    failureThreshold: integer('failure_threshold').notNull().default(3),
    expectedStatus: integer('expected_status').notNull().default(200),
    enabled: boolean('enabled').notNull().default(true),
    consecutiveFailures: integer('consecutive_failures').notNull().default(0),
    lastStatus: text('last_status'),
    lastCheckedAt: timestamp('last_checked_at', { withTimezone: true }),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [uniqueIndex('services_name_unique').on(table.name)],
);

export const healthObservations = pgTable(
  'health_observations',
  {
    id: serial('id').primaryKey(),
    serviceId: integer('service_id')
      .notNull()
      .references(() => services.id, { onDelete: 'cascade' }),
    status: text('status').notNull(),
    statusCode: integer('status_code'),
    latencyMs: integer('latency_ms'),
    errorMessage: text('error_message'),
    observedAt: timestamp('observed_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index('observations_service_observed_idx').on(table.serviceId, table.observedAt)],
);

export const incidents = pgTable(
  'incidents',
  {
    id: serial('id').primaryKey(),
    serviceId: integer('service_id')
      .notNull()
      .references(() => services.id, { onDelete: 'cascade' }),
    state: text('state').notNull().default('open'),
    openedAt: timestamp('opened_at', { withTimezone: true }).notNull().defaultNow(),
    resolvedAt: timestamp('resolved_at', { withTimezone: true }),
    acknowledgedAt: timestamp('acknowledged_at', { withTimezone: true }),
    acknowledgedBy: text('acknowledged_by'),
    acknowledgementNote: text('acknowledgement_note'),
  },
  (table) => [index('incidents_service_state_idx').on(table.serviceId, table.state)],
);

export const auditRecords = pgTable('audit_records', {
  id: serial('id').primaryKey(),
  action: text('action').notNull(),
  actor: text('actor').notNull(),
  resourceType: text('resource_type').notNull(),
  resourceId: text('resource_id').notNull(),
  details: text('details').notNull().default('{}'),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
});

export const dockerContainers = pgTable('docker_containers', {
  containerId: text('container_id').primaryKey(),
  name: text('name').notNull(),
  image: text('image').notNull(),
  state: text('state').notNull(),
  health: text('health'),
  restartCount: integer('restart_count').notNull().default(0),
  startedAt: timestamp('started_at', { withTimezone: true }),
  status: text('status').notNull(),
  firstSeenAt: timestamp('first_seen_at', { withTimezone: true }).notNull().defaultNow(),
  observedAt: timestamp('observed_at', { withTimezone: true }).notNull().defaultNow(),
});

export const hostMetrics = pgTable(
  'host_metrics',
  {
    id: serial('id').primaryKey(),
    cpuPercent: integer('cpu_percent'),
    dockerAvailable: boolean('docker_available').notNull().default(false),
    memoryTotalBytes: bigint('memory_total_bytes', { mode: 'number' }).notNull(),
    memoryAvailableBytes: bigint('memory_available_bytes', { mode: 'number' }).notNull(),
    diskTotalBytes: bigint('disk_total_bytes', { mode: 'number' }).notNull(),
    diskAvailableBytes: bigint('disk_available_bytes', { mode: 'number' }).notNull(),
    uptimeSeconds: bigint('uptime_seconds', { mode: 'number' }).notNull(),
    networkRxBytes: bigint('network_rx_bytes', { mode: 'number' }).notNull(),
    networkTxBytes: bigint('network_tx_bytes', { mode: 'number' }).notNull(),
    observedAt: timestamp('observed_at', { withTimezone: true }).notNull(),
  },
  (table) => [index('host_metrics_observed_idx').on(table.observedAt)],
);

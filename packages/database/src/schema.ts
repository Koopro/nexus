import {
  type AnyPgColumn,
  bigint,
  boolean,
  check,
  index,
  integer,
  pgTable,
  serial,
  text,
  timestamp,
  uniqueIndex,
} from 'drizzle-orm/pg-core';
import { sql } from 'drizzle-orm';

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
    logicalServiceId: integer('logical_service_id').references(
      (): AnyPgColumn => logicalServices.id,
      { onDelete: 'set null' },
    ),
    consecutiveFailures: integer('consecutive_failures').notNull().default(0),
    lastStatus: text('last_status'),
    lastCheckedAt: timestamp('last_checked_at', { withTimezone: true }),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('services_name_unique').on(table.name),
    index('services_logical_service_idx').on(table.logicalServiceId),
  ],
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
  (table) => [
    index('observations_service_observed_idx').on(table.serviceId, table.observedAt),
    index('observations_observed_idx').on(table.observedAt),
  ],
);

export const incidents = pgTable(
  'incidents',
  {
    id: serial('id').primaryKey(),
    serviceId: integer('service_id').references(() => services.id, { onDelete: 'cascade' }),
    networkTargetId: integer('network_target_id').references(() => networkTargets.id, {
      onDelete: 'cascade',
    }),
    backupJobId: integer('backup_job_id').references((): AnyPgColumn => backupJobs.id, {
      onDelete: 'cascade',
    }),
    logicalServiceId: integer('logical_service_id').references(
      (): AnyPgColumn => logicalServices.id,
      { onDelete: 'cascade' },
    ),
    component: text('component'),
    conditionKind: text('condition_kind'),
    severity: text('severity').notNull().default('critical'),
    title: text('title').notNull().default(''),
    resolvedReason: text('resolved_reason'),
    resolvedBy: text('resolved_by'),
    state: text('state').notNull().default('open'),
    openedAt: timestamp('opened_at', { withTimezone: true }).notNull().defaultNow(),
    resolvedAt: timestamp('resolved_at', { withTimezone: true }),
    acknowledgedAt: timestamp('acknowledged_at', { withTimezone: true }),
    acknowledgedBy: text('acknowledged_by'),
    acknowledgementNote: text('acknowledgement_note'),
  },
  (table) => [
    index('incidents_service_state_idx').on(table.serviceId, table.state),
    uniqueIndex('incidents_one_open_per_service')
      .on(table.serviceId)
      .where(sql`${table.state} = 'open' AND ${table.serviceId} IS NOT NULL`),
    uniqueIndex('incidents_one_open_per_network_target')
      .on(table.networkTargetId)
      .where(sql`${table.state} = 'open' AND ${table.networkTargetId} IS NOT NULL`),
    uniqueIndex('incidents_one_open_per_backup_condition')
      .on(table.backupJobId, table.conditionKind)
      .where(sql`${table.state} = 'open' AND ${table.backupJobId} IS NOT NULL`),
    uniqueIndex('incidents_one_open_per_logical_service')
      .on(table.logicalServiceId)
      .where(sql`${table.state} = 'open' AND ${table.logicalServiceId} IS NOT NULL`),
    uniqueIndex('incidents_one_open_per_component')
      .on(table.component)
      .where(sql`${table.state} = 'open' AND ${table.component} IS NOT NULL`),
    index('incidents_state_opened_idx').on(table.state, table.openedAt),
    index('incidents_resolved_idx')
      .on(table.resolvedAt)
      .where(sql`${table.resolvedAt} IS NOT NULL`),
    check(
      'incidents_one_subject_check',
      sql`num_nonnulls(${table.serviceId}, ${table.networkTargetId}, ${table.backupJobId}, ${table.logicalServiceId}, ${table.component}) = 1`,
    ),
    check('incidents_severity_check', sql`${table.severity} IN ('critical', 'warning')`),
    check('incidents_state_check', sql`${table.state} IN ('open', 'resolved')`),
  ],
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
  resourceKey: text('resource_key').notNull(),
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
    hostname: text('hostname'),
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

export const logicalServices = pgTable(
  'logical_services',
  {
    id: serial('id').primaryKey(),
    slug: text('slug').notNull(),
    name: text('name').notNull(),
    description: text('description').notNull().default(''),
    category: text('category'),
    tags: text('tags')
      .array()
      .notNull()
      .default(sql`ARRAY[]::text[]`),
    environment: text('environment'),
    endpoint: text('endpoint'),
    enabled: boolean('enabled').notNull().default(true),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('logical_services_slug_unique').on(table.slug),
    index('logical_services_name_idx').on(table.name),
  ],
);

export const serviceResourceMappings = pgTable(
  'service_resource_mappings',
  {
    id: serial('id').primaryKey(),
    logicalServiceId: integer('logical_service_id')
      .notNull()
      .references(() => logicalServices.id, { onDelete: 'cascade' }),
    resourceType: text('resource_type').notNull().default('docker_container'),
    resourceKey: text('resource_key').notNull(),
    description: text('description').notNull().default(''),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('service_resource_mapping_unique').on(
      table.logicalServiceId,
      table.resourceType,
      table.resourceKey,
    ),
    index('service_resource_mappings_service_idx').on(table.logicalServiceId),
    index('service_resource_mappings_key_idx').on(table.resourceKey),
  ],
);

export const serviceDependencies = pgTable(
  'service_dependencies',
  {
    id: serial('id').primaryKey(),
    sourceServiceId: integer('source_service_id')
      .notNull()
      .references(() => logicalServices.id, { onDelete: 'cascade' }),
    targetServiceId: integer('target_service_id')
      .notNull()
      .references(() => logicalServices.id, { onDelete: 'cascade' }),
    type: text('type').notNull().default('depends_on'),
    description: text('description').notNull().default(''),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('service_dependencies_pair_unique').on(
      table.sourceServiceId,
      table.targetServiceId,
    ),
    index('service_dependencies_source_idx').on(table.sourceServiceId),
    index('service_dependencies_target_idx').on(table.targetServiceId),
    check(
      'service_dependencies_no_self_check',
      sql`${table.sourceServiceId} <> ${table.targetServiceId}`,
    ),
  ],
);

export const backupJobs = pgTable(
  'backup_jobs',
  {
    id: serial('id').primaryKey(),
    slug: text('slug').notNull(),
    name: text('name').notNull(),
    description: text('description').notNull().default(''),
    sourceType: text('source_type').notNull().default('http_report'),
    logicalServiceId: integer('logical_service_id').references(() => logicalServices.id, {
      onDelete: 'set null',
    }),
    expectedIntervalSeconds: integer('expected_interval_seconds'),
    gracePeriodSeconds: integer('grace_period_seconds').notNull().default(3600),
    runningTimeoutSeconds: integer('running_timeout_seconds'),
    staleAfterSeconds: integer('stale_after_seconds').notNull().default(86400),
    enabled: boolean('enabled').notNull().default(true),
    lastAttemptAt: timestamp('last_attempt_at', { withTimezone: true }),
    lastSuccessAt: timestamp('last_success_at', { withTimezone: true }),
    lastStatus: text('last_status'),
    observedAt: timestamp('observed_at', { withTimezone: true }),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('backup_jobs_slug_unique').on(table.slug),
    index('backup_jobs_enabled_idx').on(table.enabled),
    index('backup_jobs_service_idx').on(table.logicalServiceId),
    check(
      'backup_jobs_interval_check',
      sql`${table.expectedIntervalSeconds} IS NULL OR ${table.expectedIntervalSeconds} BETWEEN 60 AND 2592000`,
    ),
    check('backup_jobs_grace_check', sql`${table.gracePeriodSeconds} BETWEEN 0 AND 2592000`),
    check(
      'backup_jobs_running_timeout_check',
      sql`${table.runningTimeoutSeconds} IS NULL OR ${table.runningTimeoutSeconds} BETWEEN 60 AND 2592000`,
    ),
    check('backup_jobs_stale_after_check', sql`${table.staleAfterSeconds} BETWEEN 60 AND 7776000`),
    check(
      'backup_jobs_status_check',
      sql`${table.lastStatus} IS NULL OR ${table.lastStatus} IN ('running', 'success', 'failure')`,
    ),
  ],
);

export const backupAttempts = pgTable(
  'backup_attempts',
  {
    id: serial('id').primaryKey(),
    jobId: integer('job_id')
      .notNull()
      .references(() => backupJobs.id, { onDelete: 'cascade' }),
    attemptKey: text('attempt_key').notNull(),
    status: text('status').notNull(),
    startedAt: timestamp('started_at', { withTimezone: true }).notNull(),
    completedAt: timestamp('completed_at', { withTimezone: true }),
    durationSeconds: integer('duration_seconds'),
    sizeBytes: bigint('size_bytes', { mode: 'number' }),
    summary: text('summary'),
    latestEventId: text('latest_event_id').notNull(),
    observedAt: timestamp('observed_at', { withTimezone: true }).notNull(),
  },
  (table) => [
    uniqueIndex('backup_attempts_job_key_unique').on(table.jobId, table.attemptKey),
    index('backup_attempts_job_started_idx').on(table.jobId, table.startedAt),
    check(
      'backup_attempts_status_check',
      sql`${table.status} IN ('running', 'success', 'failure')`,
    ),
    check('backup_attempts_size_check', sql`${table.sizeBytes} IS NULL OR ${table.sizeBytes} >= 0`),
    check(
      'backup_attempts_duration_check',
      sql`${table.durationSeconds} IS NULL OR ${table.durationSeconds} BETWEEN 0 AND 2592000`,
    ),
    check(
      'backup_attempts_completion_check',
      sql`(${table.status} = 'running' AND ${table.completedAt} IS NULL) OR (${table.status} <> 'running' AND ${table.completedAt} IS NOT NULL)`,
    ),
  ],
);

export const backupReportEvents = pgTable(
  'backup_report_events',
  {
    eventId: text('event_id').primaryKey(),
    jobId: integer('job_id')
      .notNull()
      .references(() => backupJobs.id, { onDelete: 'cascade' }),
    attemptKey: text('attempt_key').notNull(),
    fingerprint: text('fingerprint').notNull(),
    receivedAt: timestamp('received_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index('backup_report_events_job_received_idx').on(table.jobId, table.receivedAt),
    index('backup_report_events_received_idx').on(table.receivedAt),
  ],
);

export const backupConditions = pgTable(
  'backup_conditions',
  {
    jobId: integer('job_id')
      .notNull()
      .references(() => backupJobs.id, { onDelete: 'cascade' }),
    kind: text('kind').notNull(),
    active: boolean('active').notNull().default(false),
    transitionCount: integer('transition_count').notNull().default(0),
    attemptKey: text('attempt_key'),
    openedAt: timestamp('opened_at', { withTimezone: true }),
    resolvedAt: timestamp('resolved_at', { withTimezone: true }),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('backup_conditions_job_kind_unique').on(table.jobId, table.kind),
    index('backup_conditions_active_idx').on(table.active),
    check(
      'backup_conditions_kind_check',
      sql`${table.kind} IN ('failure', 'overdue', 'stale', 'running_timeout')`,
    ),
    check('backup_conditions_transition_check', sql`${table.transitionCount} >= 0`),
  ],
);

export const backupConditionEvents = pgTable(
  'backup_condition_events',
  {
    id: serial('id').primaryKey(),
    jobId: integer('job_id')
      .notNull()
      .references(() => backupJobs.id, { onDelete: 'cascade' }),
    kind: text('kind').notNull(),
    transition: text('transition').notNull(),
    transitionCount: integer('transition_count').notNull(),
    attemptKey: text('attempt_key'),
    occurredAt: timestamp('occurred_at', { withTimezone: true }).notNull(),
  },
  (table) => [
    uniqueIndex('backup_condition_events_transition_unique').on(
      table.jobId,
      table.kind,
      table.transitionCount,
    ),
    index('backup_condition_events_job_time_idx').on(table.jobId, table.occurredAt),
    index('backup_condition_events_occurred_idx').on(table.occurredAt),
    check(
      'backup_condition_events_kind_check',
      sql`${table.kind} IN ('failure', 'overdue', 'stale', 'running_timeout')`,
    ),
    check(
      'backup_condition_events_transition_check',
      sql`${table.transition} IN ('opened', 'resolved', 'disabled')`,
    ),
    check('backup_condition_events_count_check', sql`${table.transitionCount} > 0`),
  ],
);

export const backupNotificationOutbox = pgTable(
  'backup_notification_outbox',
  {
    id: serial('id').primaryKey(),
    jobId: integer('job_id').references(() => backupJobs.id, { onDelete: 'cascade' }),
    serviceId: integer('service_id').references(() => services.id, { onDelete: 'cascade' }),
    networkTargetId: integer('network_target_id').references(() => networkTargets.id, {
      onDelete: 'cascade',
    }),
    incidentId: integer('incident_id').references(() => incidents.id, { onDelete: 'set null' }),
    conditionKind: text('condition_kind').notNull(),
    transitionCount: integer('transition_count').notNull(),
    eventType: text('event_type').notNull(),
    title: text('title').notNull(),
    message: text('message').notNull(),
    priority: integer('priority').notNull().default(3),
    tags: text('tags')
      .array()
      .notNull()
      .default(sql`ARRAY[]::text[]`),
    state: text('state').notNull().default('pending'),
    attempts: integer('attempts').notNull().default(0),
    nextAttemptAt: timestamp('next_attempt_at', { withTimezone: true }).notNull().defaultNow(),
    lastError: text('last_error'),
    sentAt: timestamp('sent_at', { withTimezone: true }),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    uniqueIndex('backup_notification_transition_unique')
      .on(table.jobId, table.conditionKind, table.transitionCount)
      .where(sql`${table.jobId} IS NOT NULL`),
    uniqueIndex('network_notification_transition_unique')
      .on(table.networkTargetId, table.conditionKind, table.transitionCount)
      .where(sql`${table.networkTargetId} IS NOT NULL`),
    uniqueIndex('service_notification_transition_unique')
      .on(table.serviceId, table.conditionKind, table.transitionCount)
      .where(sql`${table.serviceId} IS NOT NULL`),
    uniqueIndex('incident_notification_transition_unique')
      .on(table.incidentId, table.eventType)
      .where(sql`${table.eventType} IN ('incident_failure', 'incident_recovered')`),
    index('backup_notification_due_idx').on(table.state, table.nextAttemptAt),
    index('notification_outbox_incident_idx').on(table.incidentId),
    index('notification_outbox_created_idx').on(table.createdAt),
    check(
      'backup_notification_state_check',
      sql`${table.state} IN ('pending', 'retrying', 'unconfigured', 'sent', 'failed')`,
    ),
    check(
      'backup_notification_event_check',
      sql`${table.eventType} IN ('failure', 'overdue', 'recovered', 'network_failure', 'network_recovered', 'service_failure', 'service_recovered', 'incident_failure', 'incident_recovered')`,
    ),
    check(
      'backup_notification_subject_check',
      sql`num_nonnulls(${table.jobId}, ${table.serviceId}, ${table.networkTargetId}) = 1 OR (num_nonnulls(${table.jobId}, ${table.serviceId}, ${table.networkTargetId}) = 0 AND ${table.eventType} IN ('incident_failure', 'incident_recovered'))`,
    ),
    check('backup_notification_priority_check', sql`${table.priority} BETWEEN 1 AND 5`),
    check('backup_notification_attempts_check', sql`${table.attempts} BETWEEN 0 AND 5`),
  ],
);

export const networkTargets = pgTable(
  'network_targets',
  {
    id: serial('id').primaryKey(),
    name: text('name').notNull(),
    targetType: text('target_type').notNull(),
    checkType: text('check_type').notNull(),
    host: text('host').notNull(),
    url: text('url'),
    port: integer('port'),
    resolver: text('resolver'),
    expectedStatus: integer('expected_status'),
    description: text('description').notNull().default(''),
    tags: text('tags')
      .array()
      .notNull()
      .default(sql`ARRAY[]::text[]`),
    location: text('location'),
    logicalServiceId: integer('logical_service_id').references(() => logicalServices.id, {
      onDelete: 'set null',
    }),
    parentTargetId: integer('parent_target_id').references((): AnyPgColumn => networkTargets.id, {
      onDelete: 'set null',
    }),
    enabled: boolean('enabled').notNull().default(true),
    intervalSeconds: integer('interval_seconds').notNull().default(60),
    timeoutMs: integer('timeout_ms').notNull().default(3000),
    staleAfterSeconds: integer('stale_after_seconds').notNull().default(180),
    failureThreshold: integer('failure_threshold').notNull().default(3),
    recoveryThreshold: integer('recovery_threshold').notNull().default(1),
    consecutiveFailures: integer('consecutive_failures').notNull().default(0),
    consecutiveSuccesses: integer('consecutive_successes').notNull().default(0),
    lastStatus: text('last_status'),
    lastCheckedAt: timestamp('last_checked_at', { withTimezone: true }),
    checkStartedAt: timestamp('check_started_at', { withTimezone: true }),
    lastLatencyMs: integer('last_latency_ms'),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    index('network_targets_due_idx').on(table.enabled, table.lastCheckedAt, table.checkStartedAt),
    index('network_targets_service_idx').on(table.logicalServiceId),
    check(
      'network_targets_target_type_check',
      sql`${table.targetType} IN ('network_device', 'host', 'gateway', 'dns_resolver', 'tcp_service', 'http_endpoint')`,
    ),
    check('network_targets_check_type_check', sql`${table.checkType} IN ('http', 'tcp', 'dns')`),
    check(
      'network_targets_check_fields_check',
      sql`(${table.checkType} = 'http' AND ${table.url} IS NOT NULL AND ${table.port} IS NULL AND ${table.expectedStatus} IS NOT NULL) OR (${table.checkType} = 'tcp' AND ${table.port} IS NOT NULL AND ${table.url} IS NULL AND ${table.expectedStatus} IS NULL) OR (${table.checkType} = 'dns' AND ${table.url} IS NULL AND ${table.port} IS NULL AND ${table.expectedStatus} IS NULL)`,
    ),
    check(
      'network_targets_type_check_match',
      sql`(${table.targetType} <> 'http_endpoint' OR ${table.checkType} = 'http') AND (${table.targetType} <> 'tcp_service' OR ${table.checkType} = 'tcp') AND (${table.targetType} <> 'dns_resolver' OR ${table.checkType} = 'dns')`,
    ),
    check(
      'network_targets_port_check',
      sql`${table.port} IS NULL OR ${table.port} BETWEEN 1 AND 65535`,
    ),
    check(
      'network_targets_expected_status_check',
      sql`${table.expectedStatus} IS NULL OR ${table.expectedStatus} BETWEEN 100 AND 599`,
    ),
    check('network_targets_interval_check', sql`${table.intervalSeconds} BETWEEN 30 AND 86400`),
    check('network_targets_timeout_check', sql`${table.timeoutMs} BETWEEN 250 AND 30000`),
    check('network_targets_stale_check', sql`${table.staleAfterSeconds} BETWEEN 60 AND 604800`),
    check(
      'network_targets_threshold_check',
      sql`${table.failureThreshold} BETWEEN 1 AND 10 AND ${table.recoveryThreshold} BETWEEN 1 AND 10`,
    ),
    check(
      'network_targets_counter_check',
      sql`${table.consecutiveFailures} >= 0 AND ${table.consecutiveSuccesses} >= 0`,
    ),
    check(
      'network_targets_last_status_check',
      sql`${table.lastStatus} IS NULL OR ${table.lastStatus} IN ('healthy', 'degraded', 'unreachable')`,
    ),
    check(
      'network_targets_parent_check',
      sql`${table.parentTargetId} IS NULL OR ${table.parentTargetId} <> ${table.id}`,
    ),
  ],
);

export const networkObservations = pgTable(
  'network_observations',
  {
    id: serial('id').primaryKey(),
    targetId: integer('target_id')
      .notNull()
      .references(() => networkTargets.id, { onDelete: 'cascade' }),
    status: text('status').notNull(),
    latencyMs: integer('latency_ms'),
    statusCode: integer('status_code'),
    errorCode: text('error_code'),
    observedAt: timestamp('observed_at', { withTimezone: true }).notNull(),
  },
  (table) => [
    index('network_observations_target_time_idx').on(table.targetId, table.observedAt),
    index('network_observations_observed_idx').on(table.observedAt),
    check(
      'network_observations_status_check',
      sql`${table.status} IN ('healthy', 'degraded', 'unreachable')`,
    ),
    check(
      'network_observations_latency_check',
      sql`${table.latencyMs} IS NULL OR ${table.latencyMs} >= 0`,
    ),
  ],
);

export const componentStatus = pgTable(
  'component_status',
  {
    component: text('component').primaryKey(),
    status: text('status').notNull(),
    consecutiveFailures: integer('consecutive_failures').notNull().default(0),
    lastSuccessAt: timestamp('last_success_at', { withTimezone: true }),
    lastFailureAt: timestamp('last_failure_at', { withTimezone: true }),
    lastError: text('last_error'),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    check(
      'component_status_status_check',
      sql`${table.status} IN ('ok', 'failing', 'unconfigured')`,
    ),
    check('component_status_failures_check', sql`${table.consecutiveFailures} >= 0`),
  ],
);

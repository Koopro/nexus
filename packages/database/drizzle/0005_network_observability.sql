CREATE TABLE "network_targets" (
  "id" serial PRIMARY KEY NOT NULL,
  "name" text NOT NULL,
  "target_type" text NOT NULL,
  "check_type" text NOT NULL,
  "host" text NOT NULL,
  "url" text,
  "port" integer,
  "resolver" text,
  "expected_status" integer,
  "description" text DEFAULT '' NOT NULL,
  "tags" text[] DEFAULT ARRAY[]::text[] NOT NULL,
  "location" text,
  "logical_service_id" integer REFERENCES "logical_services"("id") ON DELETE SET NULL,
  "parent_target_id" integer REFERENCES "network_targets"("id") ON DELETE SET NULL,
  "enabled" boolean DEFAULT true NOT NULL,
  "interval_seconds" integer DEFAULT 60 NOT NULL,
  "timeout_ms" integer DEFAULT 3000 NOT NULL,
  "stale_after_seconds" integer DEFAULT 180 NOT NULL,
  "failure_threshold" integer DEFAULT 3 NOT NULL,
  "recovery_threshold" integer DEFAULT 1 NOT NULL,
  "consecutive_failures" integer DEFAULT 0 NOT NULL,
  "consecutive_successes" integer DEFAULT 0 NOT NULL,
  "last_status" text,
  "last_checked_at" timestamp with time zone,
  "check_started_at" timestamp with time zone,
  "last_latency_ms" integer,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "network_targets_target_type_check"
    CHECK ("target_type" IN ('network_device', 'host', 'gateway', 'dns_resolver', 'tcp_service', 'http_endpoint')),
  CONSTRAINT "network_targets_check_type_check" CHECK ("check_type" IN ('http', 'tcp', 'dns')),
  CONSTRAINT "network_targets_check_fields_check"
    CHECK (("check_type" = 'http' AND "url" IS NOT NULL AND "port" IS NULL AND "expected_status" IS NOT NULL)
      OR ("check_type" = 'tcp' AND "port" IS NOT NULL AND "url" IS NULL AND "expected_status" IS NULL)
      OR ("check_type" = 'dns' AND "url" IS NULL AND "port" IS NULL AND "expected_status" IS NULL)),
  CONSTRAINT "network_targets_type_check_match"
    CHECK (("target_type" <> 'http_endpoint' OR "check_type" = 'http')
      AND ("target_type" <> 'tcp_service' OR "check_type" = 'tcp')
      AND ("target_type" <> 'dns_resolver' OR "check_type" = 'dns')),
  CONSTRAINT "network_targets_port_check" CHECK ("port" IS NULL OR "port" BETWEEN 1 AND 65535),
  CONSTRAINT "network_targets_expected_status_check"
    CHECK ("expected_status" IS NULL OR "expected_status" BETWEEN 100 AND 599),
  CONSTRAINT "network_targets_interval_check" CHECK ("interval_seconds" BETWEEN 30 AND 86400),
  CONSTRAINT "network_targets_timeout_check" CHECK ("timeout_ms" BETWEEN 250 AND 30000),
  CONSTRAINT "network_targets_stale_check" CHECK ("stale_after_seconds" BETWEEN 60 AND 604800),
  CONSTRAINT "network_targets_threshold_check"
    CHECK ("failure_threshold" BETWEEN 1 AND 10 AND "recovery_threshold" BETWEEN 1 AND 10),
  CONSTRAINT "network_targets_counter_check"
    CHECK ("consecutive_failures" >= 0 AND "consecutive_successes" >= 0),
  CONSTRAINT "network_targets_last_status_check"
    CHECK ("last_status" IS NULL OR "last_status" IN ('healthy', 'degraded', 'unreachable')),
  CONSTRAINT "network_targets_parent_check"
    CHECK ("parent_target_id" IS NULL OR "parent_target_id" <> "id")
);
CREATE INDEX "network_targets_due_idx" ON "network_targets" ("enabled", "last_checked_at", "check_started_at");
CREATE INDEX "network_targets_service_idx" ON "network_targets" ("logical_service_id");

CREATE TABLE "network_observations" (
  "id" serial PRIMARY KEY NOT NULL,
  "target_id" integer NOT NULL REFERENCES "network_targets"("id") ON DELETE CASCADE,
  "status" text NOT NULL,
  "latency_ms" integer,
  "status_code" integer,
  "error_code" text,
  "observed_at" timestamp with time zone NOT NULL,
  CONSTRAINT "network_observations_status_check"
    CHECK ("status" IN ('healthy', 'degraded', 'unreachable')),
  CONSTRAINT "network_observations_latency_check" CHECK ("latency_ms" IS NULL OR "latency_ms" >= 0)
);
CREATE INDEX "network_observations_target_time_idx" ON "network_observations" ("target_id", "observed_at");

ALTER TABLE "incidents" ALTER COLUMN "service_id" DROP NOT NULL;
ALTER TABLE "incidents" ADD COLUMN "network_target_id" integer REFERENCES "network_targets"("id") ON DELETE CASCADE;
ALTER TABLE "incidents" ADD COLUMN "resolved_reason" text;
ALTER TABLE "incidents" ADD CONSTRAINT "incidents_one_subject_check"
  CHECK (("service_id" IS NOT NULL AND "network_target_id" IS NULL)
      OR ("service_id" IS NULL AND "network_target_id" IS NOT NULL));
DROP INDEX "incidents_one_open_per_service";
CREATE UNIQUE INDEX "incidents_one_open_per_service"
  ON "incidents" ("service_id") WHERE "state" = 'open' AND "service_id" IS NOT NULL;
CREATE UNIQUE INDEX "incidents_one_open_per_network_target"
  ON "incidents" ("network_target_id")
  WHERE "state" = 'open' AND "network_target_id" IS NOT NULL;

ALTER TABLE "backup_notification_outbox" ALTER COLUMN "job_id" DROP NOT NULL;
ALTER TABLE "backup_notification_outbox" ADD COLUMN "network_target_id" integer REFERENCES "network_targets"("id") ON DELETE CASCADE;
ALTER TABLE "backup_notification_outbox" DROP CONSTRAINT "backup_notification_event_check";
ALTER TABLE "backup_notification_outbox" ADD CONSTRAINT "backup_notification_event_check"
  CHECK ("event_type" IN ('failure', 'overdue', 'recovered', 'network_failure', 'network_recovered'));
ALTER TABLE "backup_notification_outbox" ADD CONSTRAINT "backup_notification_subject_check"
  CHECK (("job_id" IS NOT NULL AND "network_target_id" IS NULL)
      OR ("job_id" IS NULL AND "network_target_id" IS NOT NULL));
DROP INDEX "backup_notification_transition_unique";
CREATE UNIQUE INDEX "backup_notification_transition_unique"
  ON "backup_notification_outbox" ("job_id", "condition_kind", "transition_count")
  WHERE "job_id" IS NOT NULL;
CREATE UNIQUE INDEX "network_notification_transition_unique"
  ON "backup_notification_outbox" ("network_target_id", "condition_kind", "transition_count")
  WHERE "network_target_id" IS NOT NULL;

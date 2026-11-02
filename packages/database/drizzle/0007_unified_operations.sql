-- Link HTTP checks to the logical service registry.
ALTER TABLE "services"
  ADD COLUMN "logical_service_id" integer REFERENCES "logical_services"("id") ON DELETE SET NULL;
CREATE INDEX "services_logical_service_idx" ON "services" ("logical_service_id");

-- Identify the host that produced a collector sample.
ALTER TABLE "host_metrics" ADD COLUMN "hostname" text;

-- One incident ledger for every monitoring module.
ALTER TABLE "incidents"
  ADD COLUMN "backup_job_id" integer REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  ADD COLUMN "logical_service_id" integer REFERENCES "logical_services"("id") ON DELETE CASCADE,
  ADD COLUMN "component" text,
  ADD COLUMN "condition_kind" text,
  ADD COLUMN "severity" text NOT NULL DEFAULT 'critical',
  ADD COLUMN "title" text NOT NULL DEFAULT '',
  ADD COLUMN "resolved_by" text;

ALTER TABLE "incidents" DROP CONSTRAINT "incidents_one_subject_check";
ALTER TABLE "incidents"
  ADD CONSTRAINT "incidents_one_subject_check"
  CHECK (num_nonnulls("service_id", "network_target_id", "backup_job_id", "logical_service_id", "component") = 1);
ALTER TABLE "incidents"
  ADD CONSTRAINT "incidents_severity_check" CHECK ("severity" IN ('critical', 'warning'));
ALTER TABLE "incidents"
  ADD CONSTRAINT "incidents_state_check" CHECK ("state" IN ('open', 'resolved'));

CREATE UNIQUE INDEX "incidents_one_open_per_backup_condition"
  ON "incidents" ("backup_job_id", "condition_kind")
  WHERE "state" = 'open' AND "backup_job_id" IS NOT NULL;
CREATE UNIQUE INDEX "incidents_one_open_per_logical_service"
  ON "incidents" ("logical_service_id")
  WHERE "state" = 'open' AND "logical_service_id" IS NOT NULL;
CREATE UNIQUE INDEX "incidents_one_open_per_component"
  ON "incidents" ("component")
  WHERE "state" = 'open' AND "component" IS NOT NULL;
CREATE INDEX "incidents_state_opened_idx" ON "incidents" ("state", "opened_at");
CREATE INDEX "incidents_resolved_idx" ON "incidents" ("resolved_at") WHERE "resolved_at" IS NOT NULL;

UPDATE "incidents" i SET "title" = s."name" || ' unavailable'
  FROM "services" s WHERE i."service_id" = s."id";
UPDATE "incidents" i SET "title" = n."name" || ' unreachable'
  FROM "network_targets" n WHERE i."network_target_id" = n."id";
UPDATE "incidents" SET "resolved_reason" = 'recovered'
  WHERE "state" = 'resolved' AND "resolved_reason" IS NULL;

-- Conditions that are already active join the ledger.
INSERT INTO "incidents" ("backup_job_id", "condition_kind", "severity", "title", "opened_at")
SELECT
  c."job_id",
  c."kind",
  CASE c."kind" WHEN 'failure' THEN 'critical' ELSE 'warning' END,
  j."name" || CASE c."kind"
    WHEN 'failure' THEN ' backup failed'
    WHEN 'overdue' THEN ' backup overdue'
    WHEN 'stale' THEN ' backup reports stale'
    ELSE ' backup running too long'
  END,
  COALESCE(c."opened_at", now())
FROM "backup_conditions" c
JOIN "backup_jobs" j ON j."id" = c."job_id"
WHERE c."active";

-- Tie each delivery to its incident.
ALTER TABLE "backup_notification_outbox"
  ADD COLUMN "incident_id" integer REFERENCES "incidents"("id") ON DELETE SET NULL;
CREATE INDEX "notification_outbox_incident_idx" ON "backup_notification_outbox" ("incident_id");
CREATE INDEX "notification_outbox_created_idx" ON "backup_notification_outbox" ("created_at");

UPDATE "backup_notification_outbox" o SET "incident_id" = i."id"
  FROM "incidents" i
  WHERE o."service_id" IS NOT NULL AND i."id" = o."transition_count" AND i."service_id" = o."service_id";
UPDATE "backup_notification_outbox" o SET "incident_id" = i."id"
  FROM "incidents" i
  WHERE o."network_target_id" IS NOT NULL
    AND o."condition_kind" ~ '^incident-[0-9]+$'
    AND i."id" = substring(o."condition_kind" FROM 10)::integer
    AND i."network_target_id" = o."network_target_id";

ALTER TABLE "backup_notification_outbox" DROP CONSTRAINT "backup_notification_event_check";
ALTER TABLE "backup_notification_outbox"
  ADD CONSTRAINT "backup_notification_event_check"
  CHECK ("event_type" IN (
    'failure',
    'overdue',
    'recovered',
    'network_failure',
    'network_recovered',
    'service_failure',
    'service_recovered',
    'incident_failure',
    'incident_recovered'
  ));

ALTER TABLE "backup_notification_outbox" DROP CONSTRAINT "backup_notification_subject_check";
ALTER TABLE "backup_notification_outbox"
  ADD CONSTRAINT "backup_notification_subject_check"
  CHECK (
    num_nonnulls("job_id", "service_id", "network_target_id") = 1
    OR (
      num_nonnulls("job_id", "service_id", "network_target_id") = 0
      AND "event_type" IN ('incident_failure', 'incident_recovered')
    )
  );
CREATE UNIQUE INDEX "incident_notification_transition_unique"
  ON "backup_notification_outbox" ("incident_id", "event_type")
  WHERE "event_type" IN ('incident_failure', 'incident_recovered');

-- Monitoring monitors itself.
CREATE TABLE "component_status" (
  "component" text PRIMARY KEY,
  "status" text NOT NULL,
  "consecutive_failures" integer NOT NULL DEFAULT 0,
  "last_success_at" timestamp with time zone,
  "last_failure_at" timestamp with time zone,
  "last_error" text,
  "updated_at" timestamp with time zone NOT NULL DEFAULT now(),
  CONSTRAINT "component_status_status_check" CHECK ("status" IN ('ok', 'failing', 'unconfigured')),
  CONSTRAINT "component_status_failures_check" CHECK ("consecutive_failures" >= 0)
);

-- Retention deletes by age and needs these lookups.
CREATE INDEX "observations_observed_idx" ON "health_observations" ("observed_at");
CREATE INDEX "network_observations_observed_idx" ON "network_observations" ("observed_at");
CREATE INDEX "backup_report_events_received_idx" ON "backup_report_events" ("received_at");
CREATE INDEX "backup_condition_events_occurred_idx" ON "backup_condition_events" ("occurred_at");

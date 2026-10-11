ALTER TABLE "backup_notification_outbox"
  ADD COLUMN "service_id" integer REFERENCES "services"("id") ON DELETE CASCADE;

ALTER TABLE "backup_notification_outbox"
  DROP CONSTRAINT "backup_notification_event_check";
ALTER TABLE "backup_notification_outbox"
  ADD CONSTRAINT "backup_notification_event_check"
  CHECK ("event_type" IN (
    'failure',
    'overdue',
    'recovered',
    'network_failure',
    'network_recovered',
    'service_failure',
    'service_recovered'
  ));

ALTER TABLE "backup_notification_outbox"
  DROP CONSTRAINT "backup_notification_subject_check";
ALTER TABLE "backup_notification_outbox"
  ADD CONSTRAINT "backup_notification_subject_check"
  CHECK (
    ("job_id" IS NOT NULL AND "service_id" IS NULL AND "network_target_id" IS NULL)
    OR ("job_id" IS NULL AND "service_id" IS NOT NULL AND "network_target_id" IS NULL)
    OR ("job_id" IS NULL AND "service_id" IS NULL AND "network_target_id" IS NOT NULL)
  );

CREATE UNIQUE INDEX "service_notification_transition_unique"
  ON "backup_notification_outbox" ("service_id", "condition_kind", "transition_count")
  WHERE "service_id" IS NOT NULL;

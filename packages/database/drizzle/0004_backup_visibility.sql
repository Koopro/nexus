CREATE TABLE "backup_jobs" (
  "id" serial PRIMARY KEY NOT NULL,
  "slug" text NOT NULL,
  "name" text NOT NULL,
  "description" text DEFAULT '' NOT NULL,
  "source_type" text DEFAULT 'http_report' NOT NULL,
  "logical_service_id" integer REFERENCES "logical_services"("id") ON DELETE SET NULL,
  "expected_interval_seconds" integer,
  "grace_period_seconds" integer DEFAULT 3600 NOT NULL,
  "running_timeout_seconds" integer,
  "stale_after_seconds" integer DEFAULT 86400 NOT NULL,
  "enabled" boolean DEFAULT true NOT NULL,
  "last_attempt_at" timestamp with time zone,
  "last_success_at" timestamp with time zone,
  "last_status" text,
  "observed_at" timestamp with time zone,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "backup_jobs_interval_check"
    CHECK ("expected_interval_seconds" IS NULL OR "expected_interval_seconds" BETWEEN 60 AND 2592000),
  CONSTRAINT "backup_jobs_grace_check"
    CHECK ("grace_period_seconds" BETWEEN 0 AND 2592000),
  CONSTRAINT "backup_jobs_running_timeout_check"
    CHECK ("running_timeout_seconds" IS NULL OR "running_timeout_seconds" BETWEEN 60 AND 2592000),
  CONSTRAINT "backup_jobs_stale_after_check"
    CHECK ("stale_after_seconds" BETWEEN 60 AND 7776000),
  CONSTRAINT "backup_jobs_status_check"
    CHECK ("last_status" IS NULL OR "last_status" IN ('running', 'success', 'failure'))
);
CREATE UNIQUE INDEX "backup_jobs_slug_unique" ON "backup_jobs" ("slug");
CREATE INDEX "backup_jobs_enabled_idx" ON "backup_jobs" ("enabled");
CREATE INDEX "backup_jobs_service_idx" ON "backup_jobs" ("logical_service_id");

CREATE TABLE "backup_attempts" (
  "id" serial PRIMARY KEY NOT NULL,
  "job_id" integer NOT NULL REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  "attempt_key" text NOT NULL,
  "status" text NOT NULL,
  "started_at" timestamp with time zone NOT NULL,
  "completed_at" timestamp with time zone,
  "duration_seconds" integer,
  "size_bytes" bigint,
  "summary" text,
  "latest_event_id" text NOT NULL,
  "observed_at" timestamp with time zone NOT NULL,
  CONSTRAINT "backup_attempts_status_check" CHECK ("status" IN ('running', 'success', 'failure')),
  CONSTRAINT "backup_attempts_size_check" CHECK ("size_bytes" IS NULL OR "size_bytes" >= 0),
  CONSTRAINT "backup_attempts_duration_check" CHECK ("duration_seconds" IS NULL OR "duration_seconds" BETWEEN 0 AND 2592000),
  CONSTRAINT "backup_attempts_completion_check"
    CHECK (("status" = 'running' AND "completed_at" IS NULL) OR ("status" <> 'running' AND "completed_at" IS NOT NULL))
);
CREATE UNIQUE INDEX "backup_attempts_job_key_unique" ON "backup_attempts" ("job_id", "attempt_key");
CREATE INDEX "backup_attempts_job_started_idx" ON "backup_attempts" ("job_id", "started_at");

CREATE TABLE "backup_report_events" (
  "event_id" text PRIMARY KEY NOT NULL,
  "job_id" integer NOT NULL REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  "attempt_key" text NOT NULL,
  "fingerprint" text NOT NULL,
  "received_at" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE INDEX "backup_report_events_job_received_idx" ON "backup_report_events" ("job_id", "received_at");

CREATE TABLE "backup_conditions" (
  "job_id" integer NOT NULL REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  "kind" text NOT NULL,
  "active" boolean DEFAULT false NOT NULL,
  "transition_count" integer DEFAULT 0 NOT NULL,
  "attempt_key" text,
  "opened_at" timestamp with time zone,
  "resolved_at" timestamp with time zone,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "backup_conditions_kind_check"
    CHECK ("kind" IN ('failure', 'overdue', 'stale', 'running_timeout')),
  CONSTRAINT "backup_conditions_transition_check" CHECK ("transition_count" >= 0)
);
CREATE UNIQUE INDEX "backup_conditions_job_kind_unique" ON "backup_conditions" ("job_id", "kind");
CREATE INDEX "backup_conditions_active_idx" ON "backup_conditions" ("active");

CREATE TABLE "backup_condition_events" (
  "id" serial PRIMARY KEY NOT NULL,
  "job_id" integer NOT NULL REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  "kind" text NOT NULL,
  "transition" text NOT NULL,
  "transition_count" integer NOT NULL,
  "attempt_key" text,
  "occurred_at" timestamp with time zone NOT NULL,
  CONSTRAINT "backup_condition_events_kind_check"
    CHECK ("kind" IN ('failure', 'overdue', 'stale', 'running_timeout')),
  CONSTRAINT "backup_condition_events_transition_check"
    CHECK ("transition" IN ('opened', 'resolved', 'disabled')),
  CONSTRAINT "backup_condition_events_count_check" CHECK ("transition_count" > 0)
);
CREATE UNIQUE INDEX "backup_condition_events_transition_unique"
  ON "backup_condition_events" ("job_id", "kind", "transition_count");
CREATE INDEX "backup_condition_events_job_time_idx"
  ON "backup_condition_events" ("job_id", "occurred_at");

CREATE TABLE "backup_notification_outbox" (
  "id" serial PRIMARY KEY NOT NULL,
  "job_id" integer NOT NULL REFERENCES "backup_jobs"("id") ON DELETE CASCADE,
  "condition_kind" text NOT NULL,
  "transition_count" integer NOT NULL,
  "event_type" text NOT NULL,
  "title" text NOT NULL,
  "message" text NOT NULL,
  "priority" integer DEFAULT 3 NOT NULL,
  "tags" text[] DEFAULT ARRAY[]::text[] NOT NULL,
  "state" text DEFAULT 'pending' NOT NULL,
  "attempts" integer DEFAULT 0 NOT NULL,
  "next_attempt_at" timestamp with time zone DEFAULT now() NOT NULL,
  "last_error" text,
  "sent_at" timestamp with time zone,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "backup_notification_state_check"
    CHECK ("state" IN ('pending', 'retrying', 'unconfigured', 'sent', 'failed')),
  CONSTRAINT "backup_notification_event_check"
    CHECK ("event_type" IN ('failure', 'overdue', 'recovered')),
  CONSTRAINT "backup_notification_priority_check" CHECK ("priority" BETWEEN 1 AND 5),
  CONSTRAINT "backup_notification_attempts_check" CHECK ("attempts" BETWEEN 0 AND 5)
);
CREATE UNIQUE INDEX "backup_notification_transition_unique"
  ON "backup_notification_outbox" ("job_id", "condition_kind", "transition_count");
CREATE INDEX "backup_notification_due_idx"
  ON "backup_notification_outbox" ("state", "next_attempt_at");

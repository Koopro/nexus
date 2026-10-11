CREATE TABLE IF NOT EXISTS "services" (
  "id" serial PRIMARY KEY NOT NULL, "name" text NOT NULL, "description" text DEFAULT '' NOT NULL,
  "url" text NOT NULL, "interval_seconds" integer DEFAULT 60 NOT NULL, "failure_threshold" integer DEFAULT 3 NOT NULL,
  "expected_status" integer DEFAULT 200 NOT NULL, "enabled" boolean DEFAULT true NOT NULL,
  "consecutive_failures" integer DEFAULT 0 NOT NULL, "last_status" text, "last_checked_at" timestamp with time zone,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL, "updated_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "services_name_unique" UNIQUE("name")
);
CREATE TABLE IF NOT EXISTS "health_observations" (
  "id" serial PRIMARY KEY NOT NULL, "service_id" integer NOT NULL REFERENCES "services"("id") ON DELETE cascade,
  "status" text NOT NULL, "status_code" integer, "latency_ms" integer, "error_message" text,
  "observed_at" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE INDEX IF NOT EXISTS "observations_service_observed_idx" ON "health_observations" ("service_id", "observed_at");
CREATE TABLE IF NOT EXISTS "incidents" (
  "id" serial PRIMARY KEY NOT NULL, "service_id" integer NOT NULL REFERENCES "services"("id") ON DELETE cascade,
  "state" text DEFAULT 'open' NOT NULL, "opened_at" timestamp with time zone DEFAULT now() NOT NULL,
  "resolved_at" timestamp with time zone, "acknowledged_at" timestamp with time zone,
  "acknowledged_by" text, "acknowledgement_note" text
);
CREATE INDEX IF NOT EXISTS "incidents_service_state_idx" ON "incidents" ("service_id", "state");
CREATE TABLE IF NOT EXISTS "audit_records" (
  "id" serial PRIMARY KEY NOT NULL, "action" text NOT NULL, "actor" text NOT NULL,
  "resource_type" text NOT NULL, "resource_id" text NOT NULL, "details" text DEFAULT '{}' NOT NULL,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL
);


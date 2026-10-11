CREATE TABLE IF NOT EXISTS "docker_containers" (
  "container_id" text PRIMARY KEY NOT NULL,
  "name" text NOT NULL,
  "image" text NOT NULL,
  "state" text NOT NULL,
  "health" text,
  "restart_count" integer DEFAULT 0 NOT NULL,
  "started_at" timestamp with time zone,
  "status" text NOT NULL,
  "first_seen_at" timestamp with time zone DEFAULT now() NOT NULL,
  "observed_at" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE TABLE IF NOT EXISTS "host_metrics" (
  "id" serial PRIMARY KEY NOT NULL,
  "cpu_percent" integer,
  "docker_available" boolean DEFAULT false NOT NULL,
  "memory_total_bytes" bigint NOT NULL,
  "memory_available_bytes" bigint NOT NULL,
  "disk_total_bytes" bigint NOT NULL,
  "disk_available_bytes" bigint NOT NULL,
  "uptime_seconds" bigint NOT NULL,
  "network_rx_bytes" bigint NOT NULL,
  "network_tx_bytes" bigint NOT NULL,
  "observed_at" timestamp with time zone NOT NULL
);
CREATE INDEX IF NOT EXISTS "host_metrics_observed_idx" ON "host_metrics" ("observed_at");

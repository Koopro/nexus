ALTER TABLE "docker_containers" ADD COLUMN "resource_key" text;
UPDATE "docker_containers"
SET "resource_key" = 'docker-container:' || "container_id"
WHERE "resource_key" IS NULL;
ALTER TABLE "docker_containers" ALTER COLUMN "resource_key" SET NOT NULL;
CREATE INDEX "docker_containers_resource_key_idx" ON "docker_containers" ("resource_key");

CREATE TABLE "logical_services" (
  "id" serial PRIMARY KEY NOT NULL,
  "slug" text NOT NULL,
  "name" text NOT NULL,
  "description" text DEFAULT '' NOT NULL,
  "category" text,
  "tags" text[] DEFAULT ARRAY[]::text[] NOT NULL,
  "environment" text,
  "endpoint" text,
  "enabled" boolean DEFAULT true NOT NULL,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE UNIQUE INDEX "logical_services_slug_unique" ON "logical_services" ("slug");
CREATE INDEX "logical_services_name_idx" ON "logical_services" ("name");

CREATE TABLE "service_resource_mappings" (
  "id" serial PRIMARY KEY NOT NULL,
  "logical_service_id" integer NOT NULL REFERENCES "logical_services"("id") ON DELETE cascade,
  "resource_type" text DEFAULT 'docker_container' NOT NULL,
  "resource_key" text NOT NULL,
  "description" text DEFAULT '' NOT NULL,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  "updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
CREATE UNIQUE INDEX "service_resource_mapping_unique"
  ON "service_resource_mappings" ("logical_service_id", "resource_type", "resource_key");
CREATE INDEX "service_resource_mappings_service_idx" ON "service_resource_mappings" ("logical_service_id");
CREATE INDEX "service_resource_mappings_key_idx" ON "service_resource_mappings" ("resource_key");

CREATE TABLE "service_dependencies" (
  "id" serial PRIMARY KEY NOT NULL,
  "source_service_id" integer NOT NULL REFERENCES "logical_services"("id") ON DELETE cascade,
  "target_service_id" integer NOT NULL REFERENCES "logical_services"("id") ON DELETE cascade,
  "type" text DEFAULT 'depends_on' NOT NULL,
  "description" text DEFAULT '' NOT NULL,
  "created_at" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "service_dependencies_no_self_check" CHECK ("source_service_id" <> "target_service_id")
);
CREATE UNIQUE INDEX "service_dependencies_pair_unique"
  ON "service_dependencies" ("source_service_id", "target_service_id");
CREATE INDEX "service_dependencies_source_idx" ON "service_dependencies" ("source_service_id");
CREATE INDEX "service_dependencies_target_idx" ON "service_dependencies" ("target_service_id");

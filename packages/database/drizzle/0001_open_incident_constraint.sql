CREATE UNIQUE INDEX IF NOT EXISTS "incidents_one_open_per_service"
  ON "incidents" ("service_id")
  WHERE "state" = 'open';

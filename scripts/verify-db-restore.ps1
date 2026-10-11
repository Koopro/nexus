param()

$ErrorActionPreference = 'Stop'

function Get-DisposableDatabaseUrl([string] $VariableName, [string] $DatabasePrefix) {
  $value = [Environment]::GetEnvironmentVariable($VariableName)
  if ([string]::IsNullOrWhiteSpace($value)) {
    throw "$VariableName must point to an explicitly created disposable database."
  }

  $uri = [Uri]::new($value)
  $databaseName = [Uri]::UnescapeDataString($uri.AbsolutePath.TrimStart('/'))
  if (
    $uri.Scheme -ne 'postgresql' -or
    $uri.Host -notin @('localhost', '127.0.0.1', '::1') -or
    -not $databaseName.StartsWith($DatabasePrefix, [StringComparison]::Ordinal)
  ) {
    throw "$VariableName must use localhost and a database name beginning with $DatabasePrefix."
  }
  return $value
}

foreach ($tool in @('pg_dump', 'pg_restore', 'psql')) {
  if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
    throw "$tool is required; install PostgreSQL client tools before running this verification."
  }
}

$sourceUrl = Get-DisposableDatabaseUrl 'NEXUS_RESTORE_SOURCE_URL' 'nexus_m3a_test'
$targetUrl = Get-DisposableDatabaseUrl 'NEXUS_RESTORE_TARGET_URL' 'nexus_m3a_restore'

$targetObjects = & psql --no-psqlrc --tuples-only --no-align --quiet `
  --set ON_ERROR_STOP=1 --dbname $targetUrl `
  --command "SELECT (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p', 'v', 'm', 'S', 'f', 'i', 'I')) + (SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_namespace WHERE nspname NOT IN ('pg_catalog', 'information_schema', 'public') AND nspname !~ '^pg_') + (SELECT count(*) FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_collation c JOIN pg_namespace n ON n.oid = c.collnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_operator o JOIN pg_namespace n ON n.oid = o.oprnamespace WHERE n.nspname = 'public');"
if ($LASTEXITCODE -ne 0) {
  throw 'Could not verify that the disposable restore database is empty.'
}
if ([int]($targetObjects | Select-Object -First 1) -ne 0) {
  throw 'Restore target contains user objects; refusing to restore over it.'
}

$tempDirectory = Join-Path ([IO.Path]::GetTempPath()) "nexus-m3a-restore-$([Guid]::NewGuid().ToString('N'))"
$dumpPath = Join-Path $tempDirectory 'nexus.dump'
New-Item -ItemType Directory -Path $tempDirectory | Out-Null
try {
  & pg_dump --format=custom --no-owner --no-privileges --dbname $sourceUrl --file $dumpPath
  if ($LASTEXITCODE -ne 0) {
    throw 'pg_dump failed for the disposable source database.'
  }

  & pg_restore --exit-on-error --no-owner --no-privileges --dbname $targetUrl $dumpPath
  if ($LASTEXITCODE -ne 0) {
    throw 'pg_restore failed for the empty disposable target database.'
  }

  $countsQuery = @"
SELECT 'services=' || count(*) FROM public.services
UNION ALL SELECT 'health_observations=' || count(*) FROM public.health_observations
UNION ALL SELECT 'incidents=' || count(*) FROM public.incidents
UNION ALL SELECT 'docker_containers=' || count(*) FROM public.docker_containers
UNION ALL SELECT 'host_metrics=' || count(*) FROM public.host_metrics
UNION ALL SELECT 'logical_services=' || count(*) FROM public.logical_services
UNION ALL SELECT 'service_resource_mappings=' || count(*) FROM public.service_resource_mappings
UNION ALL SELECT 'service_dependencies=' || count(*) FROM public.service_dependencies
UNION ALL SELECT 'backup_jobs=' || count(*) FROM public.backup_jobs
UNION ALL SELECT 'backup_attempts=' || count(*) FROM public.backup_attempts
UNION ALL SELECT 'backup_report_events=' || count(*) FROM public.backup_report_events
UNION ALL SELECT 'backup_conditions=' || count(*) FROM public.backup_conditions
UNION ALL SELECT 'backup_condition_events=' || count(*) FROM public.backup_condition_events
UNION ALL SELECT 'backup_notification_outbox=' || count(*) FROM public.backup_notification_outbox
UNION ALL SELECT 'network_targets=' || count(*) FROM public.network_targets
UNION ALL SELECT 'network_observations=' || count(*) FROM public.network_observations
ORDER BY 1;
"@
  $sourceCounts = @(& psql --no-psqlrc --tuples-only --no-align --quiet `
      --set ON_ERROR_STOP=1 --dbname $sourceUrl --command $countsQuery)
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read expected table counts from the disposable source database.'
  }
  $restoredCounts = @(& psql --no-psqlrc --tuples-only --no-align --quiet `
      --set ON_ERROR_STOP=1 --dbname $targetUrl --command $countsQuery)
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read restored table counts from the disposable target database.'
  }
  if (Compare-Object $sourceCounts $restoredCounts) {
    throw 'Restored core table counts differ from the disposable source database.'
  }

  $sourceMigrations = & psql --no-psqlrc --tuples-only --no-align --quiet `
    --set ON_ERROR_STOP=1 --dbname $sourceUrl `
    --command "SELECT count(*) || ':' || max(created_at) FROM drizzle.__drizzle_migrations;"
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read source migration history.'
  }
  $restoredMigrations = & psql --no-psqlrc --tuples-only --no-align --quiet `
    --set ON_ERROR_STOP=1 --dbname $targetUrl `
    --command "SELECT count(*) || ':' || max(created_at) FROM drizzle.__drizzle_migrations;"
  if ($LASTEXITCODE -ne 0 -or $sourceMigrations -ne $restoredMigrations) {
    throw 'Restored migration history differs from the source.'
  }
  if (-not ([string]$sourceMigrations).StartsWith('7:', [StringComparison]::Ordinal)) {
    throw 'The disposable source does not show all seven expected migrations.'
  }

  Write-Output 'Disposable backup/restore verification passed.'
  Write-Output "Verified migration history and row counts for $($sourceCounts.Count) core tables."
  Write-Output 'The temporary dump will be removed; the disposable restore database is left intact for inspection.'
}
finally {
  if (Test-Path -LiteralPath $tempDirectory) {
    Remove-Item -LiteralPath $tempDirectory -Recurse -Force
  }
}

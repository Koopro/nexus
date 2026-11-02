param()

$ErrorActionPreference = 'Stop'

function Get-DisposableDatabaseUrl([string] $VariableName, [string[]] $DatabasePrefixes) {
  $value = [Environment]::GetEnvironmentVariable($VariableName)
  if ([string]::IsNullOrWhiteSpace($value)) {
    throw "$VariableName must point to an explicitly created disposable database."
  }

  $uri = [Uri]::new($value)
  $databaseName = [Uri]::UnescapeDataString($uri.AbsolutePath.TrimStart('/'))
  if (
    $uri.Scheme -ne 'postgresql' -or
    $uri.Host -notin @('localhost', '127.0.0.1', '::1') -or
    -not @(
      $DatabasePrefixes | Where-Object {
        $databaseName.StartsWith($_, [StringComparison]::Ordinal)
      }
    ).Count
  ) {
    throw "$VariableName must use localhost and a documented disposable database-name prefix."
  }
  return $value
}

function Invoke-DatabaseTool([string] $Tool, [string[]] $Arguments) {
  if ($dockerContainer) {
    & docker exec $dockerContainer $Tool @Arguments
  } else {
    & $Tool @Arguments
  }
}

$dockerContainer = $env:NEXUS_RESTORE_DOCKER_CONTAINER
foreach ($tool in @('pg_dump', 'pg_restore', 'psql')) {
  if (-not $dockerContainer -and -not (Get-Command $tool -ErrorAction SilentlyContinue)) {
    throw "$tool is required; install PostgreSQL client tools before running this verification."
  }
}

$sourceUrl = Get-DisposableDatabaseUrl 'NEXUS_RESTORE_SOURCE_URL' @('nexus_m3a_test', 'nexus_m3a1_test')
$targetUrl = Get-DisposableDatabaseUrl 'NEXUS_RESTORE_TARGET_URL' @('nexus_m3a_restore', 'nexus_m3a1_restore')
$remoteTempCreated = $false
if ($dockerContainer) {
  if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    throw 'docker is required when NEXUS_RESTORE_DOCKER_CONTAINER is set.'
  }
  if ($dockerContainer -notmatch '^nexus-m3a1-verify-([a-f0-9]{8})-db$') {
    throw 'NEXUS_RESTORE_DOCKER_CONTAINER must name the dedicated M3A.1 verification database container.'
  }
  $expectedProject = "nexus-m3a1-verify-$($Matches[1])"
  $containerDetails = & docker inspect --format '{{.Name}}|{{index .Config.Labels "com.docker.compose.project"}}|{{.Config.Image}}|{{len .Mounts}}|{{len .HostConfig.PortBindings}}' $dockerContainer
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not inspect the explicitly named disposable database container.'
  }
  $containerParts = ([string]$containerDetails).TrimStart('/').Split('|')
  if (
    $containerParts.Count -ne 5 -or
    $containerParts[0] -ne $dockerContainer -or
    $containerParts[1] -ne $expectedProject -or
    $containerParts[2] -ne 'postgres:17-alpine' -or
    $containerParts[3] -ne '1' -or
    $containerParts[4] -ne '0'
  ) {
    throw 'The selected container is not the expected isolated and unpublished disposable database.'
  }
  $mountDetails = & docker inspect --format '{{range .Mounts}}{{.Type}}|{{.Name}}|{{.Destination}}{{end}}' $dockerContainer
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not verify the disposable database storage mount.'
  }
  $mountParts = ([string]$mountDetails).Split('|')
  if (
    $mountParts.Count -ne 3 -or
    $mountParts[0] -ne 'volume' -or
    $mountParts[1] -notmatch '^[a-f0-9]{64}$' -or
    $mountParts[2] -ne '/var/lib/postgresql/data'
  ) {
    throw 'The disposable database must use only the image-created anonymous PostgreSQL data volume.'
  }
}

$targetObjects = Invoke-DatabaseTool psql @(
  '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
  '--dbname', $targetUrl, '--command',
  "SELECT (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p', 'v', 'm', 'S', 'f', 'i', 'I')) + (SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_namespace WHERE nspname NOT IN ('pg_catalog', 'information_schema', 'public') AND nspname !~ '^pg_') + (SELECT count(*) FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_collation c JOIN pg_namespace n ON n.oid = c.collnamespace WHERE n.nspname = 'public') + (SELECT count(*) FROM pg_operator o JOIN pg_namespace n ON n.oid = o.oprnamespace WHERE n.nspname = 'public');"
)
if ($LASTEXITCODE -ne 0) {
  throw 'Could not verify that the disposable restore database is empty.'
}
if ([int]($targetObjects | Select-Object -First 1) -ne 0) {
  throw 'Restore target contains user objects; refusing to restore over it.'
}

$tempDirectory = Join-Path ([IO.Path]::GetTempPath()) "nexus-m3a-restore-$([Guid]::NewGuid().ToString('N'))"
$dumpPath = Join-Path $tempDirectory 'nexus.dump'
$sqlDumpPath = Join-Path $tempDirectory 'nexus-data.sql'
$containerTempDirectory = if ($dockerContainer) {
  "/tmp/nexus-m3a1-restore-$([Guid]::NewGuid().ToString('N'))"
}
$containerDumpPath = if ($dockerContainer) { "$containerTempDirectory/nexus.dump" }
$containerSqlDumpPath = if ($dockerContainer) { "$containerTempDirectory/nexus-data.sql" }
New-Item -ItemType Directory -Path $tempDirectory | Out-Null
try {
  $stopwatch = [Diagnostics.Stopwatch]::StartNew()
  if ($dockerContainer) {
    & docker exec $dockerContainer mkdir -m 700 -p -- $containerTempDirectory
    if ($LASTEXITCODE -ne 0) {
      throw 'Could not create a unique temporary directory in the disposable database container.'
    }
    $remoteTempCreated = $true
  }

  $activeDumpPath = if ($dockerContainer) { $containerDumpPath } else { $dumpPath }
  Invoke-DatabaseTool pg_dump @(
    '--format=custom', '--no-owner', '--no-privileges', '--dbname', $sourceUrl,
    '--file', $activeDumpPath
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'pg_dump failed for the disposable source database.'
  }

  if ($dockerContainer) {
    & docker cp "${dockerContainer}:$containerDumpPath" $dumpPath
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $dumpPath)) {
      throw 'Could not copy the custom-format backup artifact from the disposable database container.'
    }
    if ((Get-Item -LiteralPath $dumpPath).Length -le 0) {
      throw 'The disposable custom-format backup artifact is empty.'
    }
    & docker cp $dumpPath "${dockerContainer}:$containerDumpPath"
    if ($LASTEXITCODE -ne 0) {
      throw 'Could not stage the verified backup artifact for restoration.'
    }
  } elseif (-not (Test-Path -LiteralPath $dumpPath) -or (Get-Item -LiteralPath $dumpPath).Length -le 0) {
    throw 'The disposable custom-format backup artifact is missing or empty.'
  }

  if ($dockerContainer) {
    Invoke-DatabaseTool pg_restore @(
      '--data-only', '--file', $containerSqlDumpPath, $activeDumpPath
    )
    if ($LASTEXITCODE -ne 0) {
      throw 'Could not render the disposable backup contents for the secret check.'
    }
    & docker cp "${dockerContainer}:$containerSqlDumpPath" $sqlDumpPath
    if ($LASTEXITCODE -ne 0) {
      throw 'Could not read the rendered disposable backup for the secret check.'
    }
  } else {
    & pg_restore --data-only --file $sqlDumpPath $activeDumpPath
    if ($LASTEXITCODE -ne 0) {
      throw 'Could not render the disposable backup contents for the secret check.'
    }
  }
  if (
    Select-String -LiteralPath $sqlDumpPath `
      -Pattern 'NEXUS_ADMIN_PASSWORD|NEXUS_BACKUP_REPORT_TOKEN|NTFY_TOKEN|POSTGRES_PASSWORD' `
      -Quiet
  ) {
    throw 'The database backup unexpectedly contains application secret configuration.'
  }

  Invoke-DatabaseTool pg_restore @(
    '--exit-on-error', '--no-owner', '--no-privileges', '--dbname', $targetUrl, $activeDumpPath
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'pg_restore failed for the empty disposable target database.'
  }

  $countsQuery = @"
SELECT 'services=' || count(*) FROM public.services
UNION ALL SELECT 'audit_records=' || count(*) FROM public.audit_records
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
UNION ALL SELECT 'component_status=' || count(*) FROM public.component_status
ORDER BY 1;
"@
  $sourceCounts = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $sourceUrl, '--command', $countsQuery
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read expected table counts from the disposable source database.'
  }
  $restoredCounts = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $targetUrl, '--command', $countsQuery
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read restored table counts from the disposable target database.'
  }
  if (Compare-Object $sourceCounts $restoredCounts) {
    throw 'Restored core table counts differ from the disposable source database.'
  }

  $relationshipsQuery = @"
SELECT 'health_service=' || count(*) FROM public.health_observations h JOIN public.services s ON s.id = h.service_id
UNION ALL SELECT 'service_incident=' || count(*) FROM public.incidents i JOIN public.services s ON s.id = i.service_id
UNION ALL SELECT 'network_incident=' || count(*) FROM public.incidents i JOIN public.network_targets n ON n.id = i.network_target_id
UNION ALL SELECT 'docker_mapping=' || count(*) FROM public.docker_containers d JOIN public.service_resource_mappings m ON m.resource_key = d.resource_key
UNION ALL SELECT 'logical_dependency=' || count(*) FROM public.service_dependencies d JOIN public.logical_services s ON s.id = d.source_service_id
UNION ALL SELECT 'backup_attempt=' || count(*) FROM public.backup_attempts a JOIN public.backup_jobs j ON j.id = a.job_id
UNION ALL SELECT 'backup_event=' || count(*) FROM public.backup_report_events e JOIN public.backup_jobs j ON j.id = e.job_id
UNION ALL SELECT 'backup_outbox=' || count(*) FROM public.backup_notification_outbox o JOIN public.backup_jobs j ON j.id = o.job_id
UNION ALL SELECT 'network_observation=' || count(*) FROM public.network_observations o JOIN public.network_targets n ON n.id = o.target_id
UNION ALL SELECT 'network_outbox=' || count(*) FROM public.backup_notification_outbox o JOIN public.network_targets n ON n.id = o.network_target_id
ORDER BY 1;
"@
  $sourceRelationships = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $sourceUrl, '--command', $relationshipsQuery
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read expected relationships from the disposable source database.'
  }
  $restoredRelationships = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $targetUrl, '--command', $relationshipsQuery
  )
  if ($LASTEXITCODE -ne 0 -or (Compare-Object $sourceRelationships $restoredRelationships)) {
    throw 'Restored application record relationships differ from the disposable source database.'
  }

  $structureQuery = @"
SELECT
  (SELECT count(*) FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace WHERE n.nspname = 'public') || ':' ||
  (SELECT count(*) FROM pg_indexes WHERE schemaname = 'public');
"@
  $sourceStructure = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $sourceUrl, '--command', $structureQuery
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not verify source constraints and indexes.'
  }
  $restoredStructure = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $targetUrl, '--command', $structureQuery
  )
  if ($LASTEXITCODE -ne 0 -or $sourceStructure -ne $restoredStructure) {
    throw 'Restored constraints or indexes differ from the disposable source database.'
  }

  $sourceMigrations = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $sourceUrl, '--command',
    "SELECT count(*) || ':' || max(created_at) FROM drizzle.__drizzle_migrations;"
  )
  if ($LASTEXITCODE -ne 0) {
    throw 'Could not read source migration history.'
  }
  $restoredMigrations = Invoke-DatabaseTool psql @(
    '--no-psqlrc', '--tuples-only', '--no-align', '--quiet', '--set', 'ON_ERROR_STOP=1',
    '--dbname', $targetUrl, '--command',
    "SELECT count(*) || ':' || max(created_at) FROM drizzle.__drizzle_migrations;"
  )
  if ($LASTEXITCODE -ne 0 -or $sourceMigrations -ne $restoredMigrations) {
    throw 'Restored migration history differs from the source.'
  }
  $expectedMigrations = (Get-Content -Raw (Join-Path $PSScriptRoot '../packages/database/drizzle/meta/_journal.json') | ConvertFrom-Json).entries.Count
  if (-not ([string]$sourceMigrations).StartsWith("$($expectedMigrations):", [StringComparison]::Ordinal)) {
    throw "The disposable source does not show all $expectedMigrations expected migrations."
  }

  $stopwatch.Stop()
  Write-Output 'Disposable backup/restore verification passed.'
  Write-Output "Verified migration history, row counts for $($sourceCounts.Count) core tables, relationships, constraints, and indexes."
  Write-Output "Elapsed: $([Math]::Round($stopwatch.Elapsed.TotalSeconds, 2)) seconds."
  Write-Output 'The temporary dump will be removed; the disposable restore database is left intact for inspection.'
}
finally {
  if (Test-Path -LiteralPath $tempDirectory) {
    Remove-Item -LiteralPath $tempDirectory -Recurse -Force
  }
  if ($dockerContainer -and $remoteTempCreated) {
    & docker exec $dockerContainer rm -rf -- $containerTempDirectory
    if ($LASTEXITCODE -ne 0) {
      Write-Warning 'Could not remove the unique temporary dump directory from the disposable database container.'
    }
  }
}

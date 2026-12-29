param(
  [Parameter(Mandatory)][string]$WorkDirectory,
  [Parameter(Mandatory)][string]$EvidencePath,
  [Parameter(Mandatory)][int]$SourcePort,
  [Parameter(Mandatory)][int]$RestorePort,
  [Parameter(Mandatory)][int]$RestoreRedisPort,
  [Parameter(Mandatory)][int]$RestoreNatsPort,
  [Parameter(Mandatory)][string]$SequenceInitExecutable,
  [Parameter(Mandatory)][string]$CargoExecutable,
  [Parameter(Mandatory)][string[]]$TestArguments
)

$ErrorActionPreference = 'Stop'
$work = (Resolve-Path -LiteralPath $WorkDirectory).Path
if ((Split-Path -Leaf $work) -notmatch '^rtc-group-fixture-[0-9a-f]{10}$' -or $SourcePort -eq $RestorePort) {
  throw 'RTC restore requires separate ports in a generated local fixture'
}
$sourceData = Join-Path $work 'pgdata'
$restoredData = Join-Path $work 'restored-pgdata'
$sourcePid = Get-Content -LiteralPath (Join-Path $sourceData 'postmaster.pid')
if ([int]$sourcePid[3] -ne $SourcePort) { throw 'Source PostgreSQL is not the requested fixture' }
$passwordFile = Join-Path $work 'pg.pass'
$witness = Join-Path $work 'backup-history.json'
if (!(Test-Path -LiteralPath $witness -PathType Leaf)) { throw 'Missing RTC history source witness' }
$archives = [Collections.Generic.List[string]]::new()
$dbs = [ordered]@{
  syncwave_identity = @('users', 'user_credentials', 'devices', 'sessions')
  syncwave_collaboration = @('rooms', 'room_members', 'rtc_calls', 'rtc_call_members', 'rtc_call_commands',
    'rtc_user_slots', 'rtc_media_event_receipts', 'rtc_call_summaries', 'outbox_events', 'messages')
}

function Invoke-FixtureCommand([string]$tool, [string[]]$arguments, [string]$logName) {
  & $tool @arguments *> (Join-Path $EvidencePath $logName)
  if ($LASTEXITCODE -ne 0) { throw "$tool failed with $LASTEXITCODE. See $logName" }
}

function Measure-FixtureTables([int]$port, [string]$database, [string[]]$tables, [string]$logName) {
  $checks = foreach ($table in $tables) {
    "SELECT '$table|' || count(*)::text || '|' || md5(coalesce(string_agg(row_to_json(row_data)::text, chr(10) ORDER BY row_to_json(row_data)::text COLLATE `"C`"), '')) FROM public.$table row_data;"
  }
  if ($database -eq 'syncwave_collaboration') {
    $checks += "SELECT 'rtc_grants|' || has_table_privilege('syncwave_collaboration_runtime','public.rtc_calls','SELECT')::text || '|' || has_table_privilege('syncwave_collaboration_runtime','public.rtc_call_commands','DELETE')::text || '|' || has_schema_privilege('syncwave_collaboration_runtime','public','CREATE')::text || '|' || has_database_privilege('syncwave_identity_runtime',current_database(),'CONNECT')::text;"
    $checks += "SELECT 'rtc_summary_grants|' || has_table_privilege('syncwave_collaboration_runtime','public.rtc_call_summaries','SELECT')::text || '|' || has_column_privilege('syncwave_collaboration_runtime','public.rtc_call_summaries','attempts','UPDATE')::text || '|' || has_column_privilege('syncwave_collaboration_runtime','public.rtc_call_summaries','call_id','UPDATE')::text || '|' || has_table_privilege('syncwave_collaboration_runtime','public.rtc_call_summaries','DELETE')::text;"
    $checks += "SELECT 'rtc_summary_state|' || count(*) FILTER (WHERE s.outcome IS NULL)::text || '|' || count(*) FILTER (WHERE c.id IS NULL)::text FROM public.rtc_call_summaries s LEFT JOIN public.rtc_calls c ON c.id = s.call_id;"
  } else {
    $checks += "SELECT 'identity_grants|' || has_table_privilege('syncwave_identity_runtime','public.sessions','SELECT')::text || '|' || has_schema_privilege('syncwave_identity_runtime','public','CREATE')::text || '|' || has_database_privilege('syncwave_collaboration_runtime',current_database(),'CONNECT')::text;"
  }
  Invoke-FixtureCommand 'psql.exe' @('-X','-w','-h','127.0.0.1','-p',$port,'-U','fixture_admin',
    '-d',$database,'-A','-t','-v','ON_ERROR_STOP=1','-c',($checks -join "`n")) $logName
}

$sourceCollaboration = $env:SYNCWAVE_POSTGRES_URL
$sourceIdentity = $env:SYNCWAVE_P0_IDENTITY_POSTGRES_URL
$sourceDependencies = @{
  SYNCWAVE_REDIS_URL = $env:SYNCWAVE_REDIS_URL
  SYNCWAVE_BUSINESS_REDIS_URL = $env:SYNCWAVE_BUSINESS_REDIS_URL
  SYNCWAVE_MESSAGE_REDIS_URL = $env:SYNCWAVE_MESSAGE_REDIS_URL
  SYNCWAVE_NATS_URL = $env:SYNCWAVE_NATS_URL
}
foreach ($key in $sourceDependencies.Keys) {
  $sourceEndpoint = [UriBuilder]::new($sourceDependencies[$key])
  $targetPort = if ($key -eq 'SYNCWAVE_NATS_URL') { $RestoreNatsPort } else { $RestoreRedisPort }
  if ($sourceEndpoint.Host -ne '127.0.0.1' -or $sourceEndpoint.Port -eq $targetPort) {
    throw "Restore requires separate loopback transports for $key"
  }
}
$clock = [Diagnostics.Stopwatch]::StartNew()
$restoreExit = 1
$server = $null
try {
  $env:PGPASSWORD = (Get-Content -Raw -LiteralPath $passwordFile).Trim()
  foreach ($db in $dbs.Keys) {
    $archive = Join-Path $work "$db.fixture-backup.dump"
    $archives.Add($archive)
    Measure-FixtureTables $SourcePort $db $dbs[$db] "$db-source.txt"
    Invoke-FixtureCommand 'pg_dump.exe' @('-w','-h','127.0.0.1','-p',$SourcePort,'-U','fixture_admin',
      '-d',$db,'-Fc','-f',$archive) "$db-dump.log"
    "$db archive_sha256=$((Get-FileHash -LiteralPath $archive).Hash) bytes=$((Get-Item -LiteralPath $archive).Length)" |
      Add-Content -LiteralPath (Join-Path $EvidencePath 'restore-environment.txt')
  }

  Invoke-FixtureCommand 'initdb.exe' @('-D',$restoredData,'-U','fixture_admin','--auth-local=trust','--auth-host=scram-sha-256',
    ('--pwfile=' + $passwordFile)) 'restore-initdb.log'
  $processArguments = @{
    FilePath = 'postgres.exe'
    ArgumentList = @('-D',('"'+$restoredData+'"'),'-h','127.0.0.1','-p',$RestorePort,'-c','shared_preload_libraries=pg_stat_statements')
    PassThru = $true
    WindowStyle = 'Hidden'
    RedirectStandardOutput = Join-Path $EvidencePath 'restore-postgres.log'
    RedirectStandardError = Join-Path $EvidencePath 'restore-postgres-errors.log'
  }
  $server = Start-Process @processArguments
  for ($attempt = 0; $attempt -lt 80; $attempt++) {
    if ($server.HasExited) { throw 'Restored fixture PostgreSQL exited during startup' }
    & pg_isready.exe -h 127.0.0.1 -p $RestorePort -q
    if ($LASTEXITCODE -eq 0) { break }
    Start-Sleep -Milliseconds 100
  }
  Invoke-FixtureCommand 'psql.exe' @('-X','-w','-h','127.0.0.1','-p',$RestorePort,'-U','fixture_admin','-d','postgres',
    '-v','ON_ERROR_STOP=1','-f',(Join-Path $work 'provision.sql')) 'restore-provision.log'
  foreach ($db in $dbs.Keys) {
    Invoke-FixtureCommand 'pg_restore.exe' @('-w','-h','127.0.0.1','-p',$RestorePort,'-U','fixture_admin','-d',$db,
      '--exit-on-error',(Join-Path $work "$db.fixture-backup.dump")) "$db-restore.log"
    Measure-FixtureTables $RestorePort $db $dbs[$db] "$db-restored.txt"
    $source = Get-Content -Raw -LiteralPath (Join-Path $EvidencePath "$db-source.txt")
    $restored = Get-Content -Raw -LiteralPath (Join-Path $EvidencePath "$db-restored.txt")
    if ($source -cne $restored) { throw "$db rows or grants differ after restore" }
    $expectedGrants = if ($db -eq 'syncwave_collaboration') { 'rtc_grants|true|false|false|false' } else { 'identity_grants|true|false|false' }
    if (($restored -split "\r?\n") -notcontains $expectedGrants) { throw "Unexpected runtime grants in $db" }
    if ($db -eq 'syncwave_collaboration') {
      $restoredRows = $restored -split "\r?\n"
      if ($restoredRows -notcontains 'rtc_summary_grants|true|true|false|false') {
        throw 'Unexpected restored call-summary runtime grants'
      }
      if (!($restoredRows -match '^rtc_summary_state\|[1-9]\d*\|0$')) {
        throw 'Restore must preserve pending summaries linked to an actual call'
      }
    }
    "$db row_digest_and_grants=matched" | Add-Content -LiteralPath (Join-Path $EvidencePath 'restore-environment.txt')
  }

  $collaboration = [UriBuilder]::new($sourceCollaboration)
  $collaboration.Port = $RestorePort
  $env:SYNCWAVE_POSTGRES_URL = $collaboration.Uri.AbsoluteUri
  $identity = [UriBuilder]::new($sourceIdentity)
  $identity.Port = $RestorePort
  $env:SYNCWAVE_P0_IDENTITY_POSTGRES_URL = $identity.Uri.AbsoluteUri
  foreach ($key in $sourceDependencies.Keys) {
    $target = [UriBuilder]::new($sourceDependencies[$key])
    $target.Port = if ($key -eq 'SYNCWAVE_NATS_URL') { $RestoreNatsPort } else { $RestoreRedisPort }
    Set-Item -LiteralPath "Env:$key" -Value $target.Uri.AbsoluteUri
  }
  $rooms = @($restoredRows -match '^rooms\|\d+\|')[0].Split('|')[1] -as [int]
  if ($rooms -le 0) { throw 'Missing restored room denominator' }
  # The restored PostgreSQL room/message high-water marks seed the fresh Redis before services start.
  Invoke-FixtureCommand $SequenceInitExecutable @() 'restore-sequence-init.json'
  Invoke-FixtureCommand $SequenceInitExecutable @() 'restore-sequence-recheck.json'
  $init = Get-Content -Raw -LiteralPath (Join-Path $EvidencePath 'restore-sequence-init.json') | ConvertFrom-Json
  $recheck = Get-Content -Raw -LiteralPath (Join-Path $EvidencePath 'restore-sequence-recheck.json') | ConvertFrom-Json
  if ($init.failed -or $init.rooms -ne $rooms -or $init.missing_before -ne $rooms -or
      $init.seeded -ne $rooms -or $init.verified -ne $rooms -or
      $recheck.failed -or $recheck.rooms -ne $rooms -or $recheck.missing_before -ne 0 -or
      $recheck.seeded -ne 0 -or $recheck.already_at_least -ne $rooms -or $recheck.verified -ne $rooms) {
    throw 'Restored Redis sequence initialization or idempotence did not match the restored rooms'
  }
  $env:SYNCWAVE_RTC_RESTORED_HISTORY_WITNESS = $witness
  Invoke-FixtureCommand $CargoExecutable $TestArguments 'restore-http-test.log'
  $restoreExit = 0
} finally {
  $env:SYNCWAVE_POSTGRES_URL = $sourceCollaboration
  $env:SYNCWAVE_P0_IDENTITY_POSTGRES_URL = $sourceIdentity
  foreach ($key in $sourceDependencies.Keys) { Set-Item -LiteralPath "Env:$key" -Value $sourceDependencies[$key] }
  Remove-Item Env:\SYNCWAVE_RTC_RESTORED_HISTORY_WITNESS,Env:\PGPASSWORD -ErrorAction SilentlyContinue
  if ($server -and !$server.HasExited) {
    & pg_ctl.exe stop -D $restoredData -m fast -w *> (Join-Path $EvidencePath 'restore-postgres-stop.log')
    if (!$server.HasExited) { Stop-Process -Id $server.Id }
  }
  foreach ($archive in $archives) {
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive }
  }
  @("source_port=$SourcePort restore_port=$RestorePort restore_redis_port=$RestoreRedisPort restore_nats_port=$RestoreNatsPort", "exit_code=$restoreExit",
    "elapsed_ms=$($clock.ElapsedMilliseconds)") | Add-Content -LiteralPath (Join-Path $EvidencePath 'restore-environment.txt')
}

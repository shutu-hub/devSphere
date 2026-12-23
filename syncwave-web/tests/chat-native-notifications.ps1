param(
    [Parameter(Mandatory)][string]$FixtureRoot,
    [Parameter(Mandatory)][ValidateSet('provision', 'migrate', 'migrate-collaboration', 'worker', 'worker-stop', 'worker-start', 'worker-ready', 'fanout-status', 'outbox-start', 'provider-outage', 'fanout-page-restart', 'fanout-source-replay', 'stats')][string]$Action,
    [long]$MessageId
)

$ErrorActionPreference = 'Stop'
$fixture = (Resolve-Path -LiteralPath $FixtureRoot).Path
if ((Split-Path -Leaf $fixture) -ne 'fixture') { throw 'Expected the isolated Windows chat fixture.' }
$native = Split-Path -Parent $fixture
$secrets = Join-Path $fixture 'fixture-private.json'
$natsConfig = Join-Path $fixture 'nats.conf'
$redisAcl = Join-Path $fixture 'redis/users.acl'
$release = Join-Path $native 'check-target/release'
$pgRoot = Join-Path $native 'pg17/pgsql/bin'
foreach ($file in @($secrets, $natsConfig, $redisAcl, (Join-Path $fixture 'native-service.ps1'))) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw 'Incomplete Windows chat fixture.' }
}
$values = Get-Content -LiteralPath $secrets -Raw | ConvertFrom-Json -AsHashtable

if ($Action -eq 'outbox-start') {
    $controller = Join-Path $PSScriptRoot 'chat-native-fault-control.ps1'
    & $controller -FixtureRoot $fixture -Action status -Role outbox
    if ($LASTEXITCODE -eq 0) { exit 0 }
    if ($LASTEXITCODE -ne 3) { throw 'Could not verify the isolated Outbox role.' }
    $shell = (Get-Process -Id $PID).Path
    $env:Path = 'C:/msys64/ucrt64/bin;' + $env:Path
    $child = Start-Process -WindowStyle Hidden -FilePath $shell -ArgumentList "-NoLogo -NoProfile -File `"$controller`" -FixtureRoot `"$fixture`" -Action up -Role outbox" -RedirectStandardOutput (Join-Path $fixture 'restart-outbox-stdout.log') -RedirectStandardError (Join-Path $fixture 'restart-outbox-stderr.log') -PassThru
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    do {
        & $controller -FixtureRoot $fixture -Action status -Role outbox
        if ($LASTEXITCODE -eq 0) { exit 0 }
        if ($LASTEXITCODE -ne 3 -or $child.HasExited) { break }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    throw 'The expected isolated Outbox process did not start. See service-outbox.log.'
}

function Read-NotificationOwners {
    $redisCli = (Get-ChildItem -LiteralPath (Join-Path $native 'native-assets/redis') -File -Recurse -Filter redis-cli.exe | Select-Object -First 1).FullName
    $env:REDISCLI_AUTH = $values.REDIS_NOTIFICATIONS_PASSWORD
    foreach ($shard in 0..15) {
        $owner = & $redisCli -h 127.0.0.1 -p 38379 --user notifications --raw GET "syncwave:notification:owner:$shard"
        if ($LASTEXITCODE -ne 0 -or ($owner -and $owner -notmatch '^notifications-worker:[1-9][0-9]*:[0-9a-f]+$')) {
            throw 'Unable to read isolated Notifications lease owners.'
        }
        if ($owner) { $owner }
    }
}

function Wait-NotificationOwner {
    $deadline = [DateTime]::UtcNow.AddSeconds(38)
    do {
        if (@(Read-NotificationOwners).Count -eq 0) { return }
        Start-Sleep -Milliseconds 350
    } while ([DateTime]::UtcNow -lt $deadline)
    throw 'The isolated Notifications lease did not expire.'
}

if ($Action -in 'provider-outage', 'fanout-page-restart', 'fanout-source-replay') {
    $test = Get-ChildItem -LiteralPath (Join-Path $release 'deps') -File -Filter 'provider_outage_decoupling_e2e-*.exe' |
        Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    if (!$test) { throw 'Build the native provider outage integration test before running it.' }
    $controller = Join-Path $PSScriptRoot 'chat-native-fault-control.ps1'
    $env:Path = 'C:/msys64/ucrt64/bin;' + $env:Path
    $env:SYNCWAVE_TEST_NATS_URL = 'nats://127.0.0.1:38222'
    $env:SYNCWAVE_TEST_IDENTITY_URL = 'http://127.0.0.1:38101'
    $env:SYNCWAVE_TEST_COLLABORATION_URL = 'http://127.0.0.1:38102'
    $env:SYNCWAVE_TEST_REALTIME_URL = 'http://127.0.0.1:38103'
    $env:SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL = "postgresql://syncwave_collaboration_runtime:$($values.COLLABORATION_DB_PASSWORD)@127.0.0.1:38132/syncwave_collaboration"
    $env:SYNCWAVE_TEST_COLLABORATION_REDIS_URL = "redis://collaboration:$($values.REDIS_COLLABORATION_PASSWORD)@127.0.0.1:38379"
    $env:SYNCWAVE_TEST_COLLABORATION_SHARDS = '16'
    $env:SYNCWAVE_TEST_COLLABORATION_REALTIME_TOKEN = $values.COLLAB_REALTIME_TOKEN
    $env:SYNCWAVE_TEST_MESSAGE_SEQ_NATS_PASSWORD = $values.NATS_MESSAGE_SEQ_PASSWORD
    $env:SYNCWAVE_TEST_MESSAGE_PERSIST_NATS_PASSWORD = $values.NATS_MESSAGE_PERSIST_PASSWORD
    $env:SYNCWAVE_TEST_NATS_REALTIME_PUSH_PASSWORD = $values.NATS_MESSAGE_PUSH_PASSWORD
    $env:REDIS_REALTIME_PUSH_PASSWORD = $values.REDIS_REALTIME_PUSH_PASSWORD
    $env:NATS_OUTBOX_PASSWORD = $values.NATS_OUTBOX_PASSWORD
    $env:SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL = "postgresql://syncwave_notifications_runtime:$($values.NOTIFICATIONS_DB_PASSWORD)@127.0.0.1:38132/syncwave_notifications"
    $env:SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL = "redis://notifications:$($values.REDIS_NOTIFICATIONS_PASSWORD)@127.0.0.1:38379"
    $env:SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL = $env:SYNCWAVE_TEST_NATS_URL
    $env:SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER = 'notifications'
    $env:SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD = $values.NATS_NOTIFICATIONS_PASSWORD
    $env:SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL = $env:SYNCWAVE_TEST_IDENTITY_URL
    $env:SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN = $values.IDENTITY_NOTIFICATIONS_TOKEN
    $env:SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_URL = $env:SYNCWAVE_TEST_COLLABORATION_URL
    $env:SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_TOKEN = $values.COLLAB_NOTIFICATIONS_TOKEN
    $env:SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_URL = $env:SYNCWAVE_TEST_REALTIME_URL
    $env:SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN = $values.REALTIME_NOTIFICATIONS_TOKEN
    $shell = (Get-Process -Id $PID).Path
    $roles = if ($Action -eq 'provider-outage') { @('seq', 'persist', 'push') } else { @() }
    $case = if ($Action -eq 'provider-outage') {
        'provider_outage_does_not_block_message_acceptance_persistence_or_online_push'
    } elseif ($Action -eq 'fanout-page-restart') {
        'fanout_restarts_after_a_committed_page_and_rechecks_modified_membership'
    } else {
        'replay_of_a_timed_out_fanout_rechecks_the_live_authority_once'
    }
    $result = 1
    try {
        $workerExe = (Resolve-Path -LiteralPath (Join-Path $release 'notifications-worker.exe')).Path
        if (Get-Process -Name notifications-worker -ErrorAction SilentlyContinue | Where-Object Path -eq $workerExe) {
            & $PSCommandPath -FixtureRoot $fixture -Action worker-stop
            if ($LASTEXITCODE -ne 0) { throw 'Could not stop the isolated Notifications worker.' }
        }
        foreach ($role in $roles) {
            & $controller -FixtureRoot $fixture -Action down -Role $role
            if ($LASTEXITCODE -ne 0) { throw "Could not stop isolated $role." }
        }
        foreach ($role in $roles) {
            & $controller -FixtureRoot $fixture -Action wait-owner -Role $role
            if ($LASTEXITCODE -ne 0) { throw "Old isolated $role owner is still present." }
        }
        Wait-NotificationOwner
        & $test.FullName --exact $case --nocapture
        $result = $LASTEXITCODE
    } finally {
        foreach ($role in $roles) {
            & $controller -FixtureRoot $fixture -Action status -Role $role
            if ($LASTEXITCODE -eq 3) {
                & $controller -FixtureRoot $fixture -Action wait-owner -Role $role
                if ($LASTEXITCODE -ne 0) { $result = 1; continue }
                Start-Process -WindowStyle Hidden -FilePath $shell -ArgumentList "-NoLogo -NoProfile -File `"$controller`" -FixtureRoot `"$fixture`" -Action up -Role $role"
            }
        }
        & $PSCommandPath -FixtureRoot $fixture -Action worker-start
        if ($LASTEXITCODE -ne 0) { $result = 1 }
    }
    exit $result
}

if ($Action -eq 'fanout-status') {
    if ($MessageId -le 0) { throw 'An actual fixture message ID is required.' }
    $env:PGPASSWORD = $values.NOTIFICATIONS_DB_PASSWORD
    $env:PGOPTIONS = '-c default_transaction_read_only=on -c statement_timeout=3000'
    & (Join-Path $pgRoot 'psql.exe') -X -q -A -t -w -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 38132 `
        -U syncwave_notifications_runtime -d syncwave_notifications `
        -c "SELECT state FROM notification_fanouts WHERE message_id = $MessageId"
    exit $LASTEXITCODE
}

if ($Action -in 'worker-stop', 'worker-start', 'worker-ready') {
    $expected = (Resolve-Path -LiteralPath (Join-Path $release 'notifications-worker.exe')).Path
    $workers = @(Get-Process -Name notifications-worker -ErrorAction SilentlyContinue | Where-Object Path -eq $expected)
    if ($workers.Count -gt 1) { throw 'Ambiguous isolated Notifications worker.' }
    if ($Action -eq 'worker-ready') {
        if ($workers.Count -ne 1) { exit 3 }
        $owners = @(Read-NotificationOwners)
        $pidPrefix = "notifications-worker:$($workers[0].Id):"
        if ($owners.Count -ne 16 -or @($owners | Select-Object -Unique).Count -ne 1 -or
            !$owners[0].StartsWith($pidPrefix)) { exit 3 }
        [ordered]@{ pid = $workers[0].Id; owned = 16 } | ConvertTo-Json -Compress
    } elseif ($Action -eq 'worker-stop') {
        if ($workers.Count -ne 1) { throw 'The isolated Notifications worker must be running.' }
        Stop-Process -Id $workers[0].Id
        if (!$workers[0].WaitForExit(10000)) { throw 'The isolated Notifications worker did not stop.' }
    } elseif ($workers.Count -eq 0) {
        Wait-NotificationOwner
        $shell = (Get-Process -Id $PID).Path
        $env:Path = 'C:/msys64/ucrt64/bin;' + $env:Path
        Start-Process -WindowStyle Hidden -FilePath $shell -ArgumentList "-NoLogo -NoProfile -File `"$PSCommandPath`" -FixtureRoot `"$fixture`" -Action worker" -RedirectStandardOutput (Join-Path $fixture 'restart-notifications-stdout.log') -RedirectStandardError (Join-Path $fixture 'restart-notifications-stderr.log')
    }
    exit 0
}

if ($Action -eq 'provision') {
    $postgres = (Resolve-Path -LiteralPath (Join-Path $pgRoot 'postgres.exe')).Path
    $listeners = @(Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort 38132)
    if ($listeners.Count -ne 1 -or (Get-Process -Id $listeners[0].OwningProcess).Path -ne $postgres) {
        throw 'Refusing to provision outside the isolated PostgreSQL fixture.'
    }
    foreach ($name in @('NOTIFICATIONS_DB_PASSWORD', 'NOTIFICATIONS_MIGRATOR_PASSWORD',
            'NATS_NOTIFICATIONS_PASSWORD', 'REDIS_NOTIFICATIONS_PASSWORD', 'IDENTITY_NOTIFICATIONS_TOKEN')) {
        if (!$values.ContainsKey($name)) {
            $values[$name] = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
        }
    }
    [IO.File]::WriteAllText($secrets, ($values | ConvertTo-Json -Depth 8))

    $natsText = [IO.File]::ReadAllText($natsConfig)
    $topology = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../syncwave-rust/deploy/compose/nats.conf') -Raw
    foreach ($role in @('outbox', 'notifications', 'realtime-push')) {
        $stanza = '(?m)^[ ]*\{ user: "' + $role + '",[^\r\n]+\r?\n[^\r\n]+'
        $account = [regex]::Match($topology, $stanza)
        if (!$account.Success) { throw "Missing $role in the project NATS policy." }
        if ([regex]::IsMatch($natsText, $stanza)) {
            $natsText = [regex]::Replace($natsText, $stanza, { $account.Value }, 1)
        } elseif ($role -eq 'notifications') {
            $anchor = '      { user: "message-api",'
            if (!$natsText.Contains($anchor)) { throw 'The isolated NATS account stanza is missing.' }
            $natsText = $natsText.Replace($anchor, $account.Value + [Environment]::NewLine + $anchor)
        } else {
            throw "Missing $role in the isolated NATS policy."
        }
    }
    [IO.File]::WriteAllText($natsConfig, $natsText)
    if (!([IO.File]::ReadAllLines($redisAcl) | Where-Object { $_.StartsWith('user notifications on ') })) {
        $line = 'user notifications on >' + $values.REDIS_NOTIFICATIONS_PASSWORD +
            ' ~syncwave:notification:* -@all +ping +set +get +del +exists +expire +pexpire +ttl +pttl +eval +evalsha'
        [IO.File]::AppendAllText($redisAcl, [Environment]::NewLine + $line + [Environment]::NewLine)
    }

    $env:PGPASSWORD = $values.PG_ADMIN_PASSWORD
    $env:NOTIFICATIONS_DB_PASSWORD = $values.NOTIFICATIONS_DB_PASSWORD
    $env:NOTIFICATIONS_MIGRATOR_PASSWORD = $values.NOTIFICATIONS_MIGRATOR_PASSWORD
    @'
\getenv runtime_password NOTIFICATIONS_DB_PASSWORD
\getenv migrator_password NOTIFICATIONS_MIGRATOR_PASSWORD
SELECT NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_notifications_runtime') AS add_runtime \gset
\if :add_runtime
CREATE ROLE syncwave_notifications_runtime LOGIN PASSWORD :'runtime_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\endif
SELECT NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'syncwave_notifications_migrator') AS add_migrator \gset
\if :add_migrator
CREATE ROLE syncwave_notifications_migrator LOGIN PASSWORD :'migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
\endif
SELECT NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'syncwave_notifications') AS add_database \gset
\if :add_database
CREATE DATABASE syncwave_notifications;
\endif
REVOKE CONNECT, TEMP ON DATABASE syncwave_notifications FROM PUBLIC;
GRANT CONNECT ON DATABASE syncwave_notifications TO syncwave_notifications_runtime, syncwave_notifications_migrator;
\connect syncwave_notifications
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_notifications_runtime;
GRANT USAGE, CREATE ON SCHEMA public TO syncwave_notifications_migrator;
'@ | & (Join-Path $pgRoot 'psql.exe') -X -q -w -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 38132 -U syncwave_fixture_admin -d postgres -f -
    exit $LASTEXITCODE
}

if ($Action -eq 'migrate') {
    $env:SYNCWAVE_NOTIFICATIONS_MIGRATE_POSTGRES_URL = "postgres://syncwave_notifications_migrator:$($values.NOTIFICATIONS_MIGRATOR_PASSWORD)@127.0.0.1:38132/syncwave_notifications"
    & (Join-Path $release 'notifications-migrate.exe')
    exit $LASTEXITCODE
}

if ($Action -eq 'migrate-collaboration') {
    $env:SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL = "postgres://syncwave_collaboration_migrator:$($values.COLLABORATION_MIGRATOR_PASSWORD)@127.0.0.1:38132/syncwave_collaboration"
    & (Join-Path $release 'collaboration-migrate.exe')
    exit $LASTEXITCODE
}

$env:SYNCWAVE_POSTGRES_URL = "postgres://syncwave_notifications_runtime:$($values.NOTIFICATIONS_DB_PASSWORD)@127.0.0.1:38132/syncwave_notifications"
if ($Action -eq 'stats') {
    & (Join-Path $release 'notifications-ops.exe') stats
    exit $LASTEXITCODE
}

$env:SYNCWAVE_NATS_URL = 'nats://127.0.0.1:38222'
$env:SYNCWAVE_NOTIFICATIONS_NATS_USER = 'notifications'
$env:SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD = $values.NATS_NOTIFICATIONS_PASSWORD
$env:SYNCWAVE_NOTIFICATIONS_REDIS_URL = "redis://notifications:$($values.REDIS_NOTIFICATIONS_PASSWORD)@127.0.0.1:38379/"
$env:SYNCWAVE_MESSAGE_SHARDS = '16'
$env:SYNCWAVE_SNOWFLAKE_INSTANCE_ID = '7310'
$env:SYNCWAVE_IDENTITY_INTERNAL_URL = 'http://127.0.0.1:38101'
$env:SYNCWAVE_IDENTITY_SERVICE_TOKEN = $values.IDENTITY_NOTIFICATIONS_TOKEN
$env:SYNCWAVE_COLLABORATION_INTERNAL_URL = 'http://127.0.0.1:38102'
$env:SYNCWAVE_COLLABORATION_SERVICE_TOKEN = $values.COLLAB_NOTIFICATIONS_TOKEN
$env:SYNCWAVE_REALTIME_INTERNAL_URL = 'http://127.0.0.1:38103'
$env:SYNCWAVE_REALTIME_SERVICE_TOKEN = $values.REALTIME_NOTIFICATIONS_TOKEN
$env:SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS = ''
& (Join-Path $release 'notifications-worker.exe') *>> (Join-Path $fixture 'service-notifications.log')
exit $LASTEXITCODE

param(
    [Parameter(Mandatory)][string]$FixtureRoot,
    [Parameter(Mandatory)][ValidateSet('up', 'start-detached', 'down', 'status', 'wait-owner', 'worker-ready')][string]$Action,
    [Parameter(Mandatory)][ValidateSet('gateway-a', 'gateway-b', 'collaboration', 'files', 'outbox', 'seq', 'persist', 'push', 'nats', 'redis', 'postgres')][string]$Role
)

$ErrorActionPreference = 'Stop'
$fixture = (Resolve-Path -LiteralPath $FixtureRoot).Path
if ((Split-Path -Leaf $fixture) -ne 'fixture') { throw 'Expected an explicitly created native test fixture.' }
$native = Split-Path -Parent $fixture
$service = Join-Path $fixture 'native-service.ps1'
$secrets = Join-Path $fixture 'fixture-private.json'
if (!(Test-Path -LiteralPath $service -PathType Leaf) -or !(Test-Path -LiteralPath $secrets -PathType Leaf)) {
    throw 'Incomplete isolated fixture.'
}

if ($Action -eq 'start-detached') {
    $arguments = '-NoProfile -File "{0}" -FixtureRoot "{1}" -Role {2} -Action up' -f $PSCommandPath, $fixture, $Role
    Start-Process -WindowStyle Hidden -FilePath (Get-Command pwsh).Source -ArgumentList $arguments `
        -RedirectStandardOutput (Join-Path $fixture "detached-$Role.stdout.log") `
        -RedirectStandardError (Join-Path $fixture "detached-$Role.stderr.log")
    exit 0
}

function GetFixtureProcess([string]$Exe, [int]$Port) {
    $resolved = (Resolve-Path -LiteralPath $Exe).Path
    if ($Port) {
        $listeners = @(Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort $Port -ErrorAction SilentlyContinue)
        if ($listeners.Count -eq 0) { return }
        if ($listeners.Count -ne 1) { throw "Unexpected listener count for port $Port." }
        $candidates = @(Get-Process -Id $listeners[0].OwningProcess)
    } else {
        $name = [IO.Path]::GetFileNameWithoutExtension($resolved)
        $candidates = @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object Path -eq $resolved)
        if ($candidates.Count -eq 0) { return }
    }
    if ($candidates.Count -ne 1 -or $candidates[0].Path -ne $resolved) {
        throw 'The process is outside the isolated test fixture, or ambiguous.'
    }
    return $candidates[0]
}

$release = Join-Path $native 'check-target/release'
$redis = Join-Path $native 'native-assets/redis/Redis-7.4.7-Windows-x64-msys2/redis-server.exe'
$roles = @{
    'gateway-a' = @((Join-Path $release 'realtime-gateway.exe'), 38103)
    'gateway-b' = @((Join-Path $release 'realtime-gateway.exe'), 38104)
    'collaboration' = @((Join-Path $release 'collaboration-server.exe'), 38102)
    'files' = @((Join-Path $release 'files-server.exe'), 38105)
    'outbox' = @((Join-Path $release 'collaboration-outbox.exe'), 0)
    'seq' = @((Join-Path $release 'collaboration-msgtransfer.exe'), 0)
    'persist' = @((Join-Path $release 'collaboration-msgpersist.exe'), 0)
    'push' = @((Join-Path $release 'realtime-push.exe'), 0)
    'redis' = @($redis, 38379)
    'nats' = @((Join-Path $native 'nats-server.exe'), 38222)
}

if ($Role -eq 'postgres') {
    $data = (Resolve-Path -LiteralPath (Join-Path $fixture 'pgdata')).Path
    $ctl = Join-Path $native 'pg17/pgsql/bin/pg_ctl.exe'
    if ($Action -eq 'status') {
        $server = GetFixtureProcess (Join-Path $native 'pg17/pgsql/bin/postgres.exe') 38132
        if (!$server) { exit 3 }
        exit 0
    } elseif ($Action -eq 'down') {
        $pidFile = Join-Path $data 'postmaster.pid'
        if (!(Test-Path -LiteralPath $pidFile)) { exit 0 }
        $entry = @(Get-Content -LiteralPath $pidFile)
        if ($entry.Count -lt 4 -or $entry[3] -ne '38132') { throw 'Fixture PostgreSQL PID file has the wrong port.' }
        $server = Get-Process -Id ([int]$entry[0])
        if ($server.Path -ne (Resolve-Path -LiteralPath (Join-Path $native 'pg17/pgsql/bin/postgres.exe')).Path) {
            throw 'Refusing to stop PostgreSQL outside of the fixture.'
        }
        & $ctl -D $data -m fast -w -t 15 stop
    } elseif ($Action -eq 'up') {
        & $ctl -D $data -l (Join-Path $fixture 'postgres.log') -o '-h 127.0.0.1 -p 38132' -w -t 15 start
    } else {
        throw 'PostgreSQL does not use a worker owner key.'
    }
    exit $LASTEXITCODE
}

if ($Action -in 'wait-owner', 'worker-ready') {
    if ($Role -notin 'seq', 'persist', 'push') { throw 'Expected a message worker.' }
    if ($Action -eq 'worker-ready' -and !(GetFixtureProcess $roles[$Role][0] 0)) { exit 3 }
    $values = Get-Content -LiteralPath $secrets -Raw | ConvertFrom-Json -AsHashtable
    $user = if ($Role -eq 'push') { 'realtime-push' } else { 'collaboration' }
    $env:REDISCLI_AUTH = if ($Role -eq 'push') { $values.REDIS_REALTIME_PUSH_PASSWORD } else { $values.REDIS_COLLABORATION_PASSWORD }
    $cli = Join-Path (Split-Path -Parent $redis) 'redis-cli.exe'
    $keys = @(0..15 | ForEach-Object { "syncwave:message:owner:${Role}:$_" })
    $deadline = [DateTime]::UtcNow.AddSeconds(38)
    while ([DateTime]::UtcNow -lt $deadline) {
        $results = @(& $cli -h 127.0.0.1 -p 38379 --user $user --raw MGET @keys)
        if ($LASTEXITCODE -ne 0) { throw 'Unable to read fixture lease owners.' }
        $owners = @($results | Where-Object { $_.Trim() -ne '' })
        if ($Action -eq 'worker-ready') {
            if ($owners.Count -eq $keys.Count -and @($owners | Select-Object -Unique).Count -eq 1) { exit 0 }
            exit 3
        }
        if ($owners.Count -eq 0) { exit 0 }
        Start-Sleep -Milliseconds 400
    }
    throw 'Fixture worker lease did not release in its actual TTL window.'
}

if ($Action -eq 'status') {
    $process = GetFixtureProcess $roles[$Role][0] $roles[$Role][1]
    if (!$process) { exit 3 }
    exit 0
}

if ($Action -eq 'down') {
    $process = GetFixtureProcess $roles[$Role][0] $roles[$Role][1]
    if ($process) {
        Stop-Process -Id $process.Id
        if (!$process.WaitForExit(10000)) { throw 'Isolated process did not exit.' }
    }
    exit 0
}

switch ($Role) {
    'redis' {
        Push-Location -LiteralPath (Join-Path $fixture 'redis')
        try { & $redis redis.conf *>> (Join-Path $fixture 'service-redis.log'); exit $LASTEXITCODE }
        finally { Pop-Location }
    }
    'nats' {
        $values = Get-Content -LiteralPath $secrets -Raw | ConvertFrom-Json -AsHashtable
        foreach ($entry in $values.GetEnumerator()) {
            if ($entry.Key.StartsWith('NATS_')) {
                [Environment]::SetEnvironmentVariable($entry.Key, ('"' + $entry.Value + '"'), 'Process')
            }
        }
        & (Join-Path $native 'nats-server.exe') -c (Join-Path $fixture 'nats.conf') *>> (Join-Path $fixture 'service-nats.log')
        exit $LASTEXITCODE
    }
    default {
        & $service -Mode $Role -BuildProfile release *>> (Join-Path $fixture "service-$Role.log")
        exit $LASTEXITCODE
    }
}

param(
    [Parameter(Mandatory)][string]$NativeRoot,
    [switch]$OwnerHandoff,
    [string]$TestFilter = 'message_persist::prefix_tests',
    [string]$TargetDir
)

$ErrorActionPreference = 'Stop'
$native = (Resolve-Path -LiteralPath $NativeRoot).Path
$rust = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../syncwave-rust')).Path
$fixture = Join-Path $native 'fixture'
$values = Get-Content -LiteralPath (Join-Path $fixture 'fixture-private.json') -Raw | ConvertFrom-Json -AsHashtable
if (Get-NetTCPConnection -State Listen -LocalPort 39229 -ErrorAction SilentlyContinue) {
    throw 'Isolated broker port 39229 is already in use.'
}
$state = Join-Path $native ('persist-worker-proof-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $state | Out-Null
$oldStore = $fixture.Replace('\', '/') + '/jetstream'
$newStore = $state.Replace('\', '/') + '/jetstream'
$config = Get-Content -LiteralPath (Join-Path $fixture 'nats.conf') -Raw
if (!$config.Contains('listen: 127.0.0.1:38222') -or !$config.Contains($oldStore)) {
    throw 'Unexpected native fixture binding or store.'
}
$config = $config.Replace('listen: 127.0.0.1:38222', 'listen: 127.0.0.1:39229').Replace($oldStore, $newStore)
$old = @(($config -split '\r?\n') | Where-Object { $_.Contains('publish: ["events.message.dlq.persist.>"') })
$acl = @(Get-Content -LiteralPath (Join-Path $rust 'deploy/compose/nats.conf') |
    Where-Object { $_.Contains('publish: ["events.message.dlq.persist.>"') })
if ($old.Count -ne 1 -or $acl.Count -ne 1 -or !$acl[0].Contains('$JS.API.STREAM.MSG.GET.SYNCWAVE_MESSAGE_TO_PERSIST')) {
    throw 'Persist ACL is missing or ambiguous.'
}
$configFile = Join-Path $state 'nats.conf'
Set-Content -LiteralPath $configFile -Value $config.Replace($old[0], $acl[0])
foreach ($entry in $values.GetEnumerator()) {
    if ($entry.Key.StartsWith('NATS_')) {
        [Environment]::SetEnvironmentVariable($entry.Key, ('"' + $entry.Value + '"'), 'Process')
    }
}
$executable = (Resolve-Path -LiteralPath (Join-Path $native 'nats-server.exe')).Path
$server = Start-Process -WindowStyle Hidden -FilePath $executable -ArgumentList "-c `"$configFile`"" -PassThru `
    -RedirectStandardOutput (Join-Path $state 'stdout.log') `
    -RedirectStandardError (Join-Path $state 'stderr.log')

try {
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    do {
        $listeners = @(Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 39229 -ErrorAction SilentlyContinue)
        $ready = $listeners.Count -eq 1 -and $listeners[0].OwningProcess -eq $server.Id
        if ($ready) { break }
        if ($server.HasExited) {
            Get-Content -LiteralPath (Join-Path $state 'stderr.log') -Tail 8
            throw 'Isolated broker exited.'
        }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$ready) { throw "Isolated broker did not become ready. Logs in $state" }

    $env:CARGO_HOME = Join-Path $native 'cargo'
    $env:RUSTUP_HOME = Join-Path $native 'rustup'
    $env:CARGO_TARGET_DIR = if ($TargetDir) { $TargetDir } else { Join-Path $native 'check-target' }
    $env:TEMP = Join-Path $native 'tmp'
    $env:TMP = $env:TEMP
    $env:PATH = "$native/cargo/bin;C:/msys64/ucrt64/bin;$env:PATH"
    $env:NATS_SETUP_PASSWORD = $values.NATS_SETUP_PASSWORD
    $env:NATS_FIXTURE_PASSWORD = $values.NATS_FIXTURE_PASSWORD
    $env:SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD = $values.NATS_MESSAGE_SEQ_PASSWORD
    $env:SYNCWAVE_MESSAGE_PERSIST_NATS_USER = 'message-persist'
    $env:SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD = $values.NATS_MESSAGE_PERSIST_PASSWORD
    $env:SYNCWAVE_NATS_URL = 'nats://127.0.0.1:39229'
    $env:SYNCWAVE_MESSAGE_SHARDS = '18'
    $env:SYNCWAVE_MESSAGE_SHARD_START = '16'
    $env:SYNCWAVE_MESSAGE_SHARD_END = '17'
    $env:SYNCWAVE_MESSAGE_WORKER_ID = 'ordered-persist-proof-' + [guid]::NewGuid().ToString('N')
    $env:SYNCWAVE_SNOWFLAKE_INSTANCE_ID = '6413'
    $env:SYNCWAVE_MESSAGE_REDIS_URL = 'redis://collaboration:' + [Uri]::EscapeDataString($values.REDIS_COLLABORATION_PASSWORD) + '@127.0.0.1:38379/'
    $env:SYNCWAVE_TEST_ORDERED_PERSIST_PG_URL = 'postgres://syncwave_collaboration_runtime:' + [Uri]::EscapeDataString($values.COLLABORATION_DB_PASSWORD) + '@127.0.0.1:38132/syncwave_collaboration'
    $env:SYNCWAVE_POSTGRES_URL = $env:SYNCWAVE_TEST_ORDERED_PERSIST_PG_URL

    Push-Location -LiteralPath $rust
    try {
        "revision=$(git rev-parse HEAD) nats=39229 pg=38132 redis=38379 shard=16 begin=$(Get-Date -Format o)"
        Get-FileHash -LiteralPath 'services/collaboration/src/message_persist.rs' | Select-Object -ExpandProperty Hash
        if ($OwnerHandoff) {
            $env:SYNCWAVE_ORDERED_WORKER_BINARY = Join-Path $native 'check-target/release/collaboration-msgpersist.exe'
            $env:SYNCWAVE_ORDERED_PSQL = Join-Path $native 'pg17/pgsql/bin/psql.exe'
            $env:SYNCWAVE_ORDERED_REDIS_CLI = Join-Path $native 'native-assets/redis/Redis-7.4.7-Windows-x64-msys2/redis-cli.exe'
            $env:PGHOST = '127.0.0.1'
            $env:PGPORT = '38132'
            $env:PGUSER = 'syncwave_collaboration_runtime'
            $env:PGDATABASE = 'syncwave_collaboration'
            $env:PGPASSWORD = $values.COLLABORATION_DB_PASSWORD
            $env:REDISCLI_AUTH = $values.REDIS_COLLABORATION_PASSWORD
            Get-FileHash -LiteralPath $env:SYNCWAVE_ORDERED_WORKER_BINARY | Select-Object -ExpandProperty Hash
            & node (Join-Path $PSScriptRoot 'owner-handoff.mjs')
        } else {
            $testArgs = @('--ignored', '--test-threads=1', '--nocapture')
            if ($TestFilter -eq 'message_persist::prefix_tests') {
                # This case owns the same broker stream and requires a fresh invocation.
                $testArgs += @('--skip', 'worker_persists_delivered_prefix_when_next_message_exceeds_pull_bytes')
            }
            & "$native/cargo/bin/cargo.exe" +1.93.0-x86_64-pc-windows-gnu test --locked --offline --release -p syncwave-collaboration --features integration --lib $TestFilter -- @testArgs
        }
        $code = $LASTEXITCODE
        "exit=$code end=$(Get-Date -Format o)"
    } finally {
        Pop-Location
    }
    exit $code
} finally {
    if (!$server.HasExited) {
        $actual = Get-Process -Id $server.Id
        if ($actual.Path -ne $executable -or $actual.StartTime -ne $server.StartTime) {
            throw 'Isolated broker identity changed.'
        }
        Stop-Process -Id $server.Id
        if (!$server.WaitForExit(5000)) { throw 'Isolated broker did not stop.' }
    }
}

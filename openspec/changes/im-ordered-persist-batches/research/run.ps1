param([Parameter(Mandatory)][string]$NativeRoot)

$ErrorActionPreference = 'Stop'
$native = (Resolve-Path -LiteralPath $NativeRoot).Path
$server = (Resolve-Path -LiteralPath (Join-Path $native 'nats-server.exe')).Path
$probe = (Resolve-Path -LiteralPath (Join-Path $native 'ordered-persist-probe.exe')).Path
$pgBin = (Resolve-Path -LiteralPath (Join-Path $native 'pg17/pgsql/bin')).Path
$pgInit = Join-Path $pgBin 'initdb.exe'
$pgCtl = Join-Path $pgBin 'pg_ctl.exe'
$redisBin = (Resolve-Path -LiteralPath (Join-Path $native 'native-assets/redis/Redis-7.4.7-Windows-x64-msys2')).Path
$redisServer = Join-Path $redisBin 'redis-server.exe'
$env:ORDERED_PERSIST_REDIS_CLI = Join-Path $redisBin 'redis-cli.exe'
foreach ($port in 39226, 39227, 39228) {
    if (Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue) {
        throw "Isolated probe port $port is already in use."
    }
}
$state = Join-Path $native ('ordered-persist-probe-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $state | Out-Null
$pgData = Join-Path $state 'postgres'
$natsConfig = Join-Path $state 'nats.conf'
@'
authorization {
  users = [
    { user: "probe-admin", password: "local-probe-admin" },
    { user: "persist-legacy", password: "local-probe-legacy", permissions: {
      publish: ["$JS.API.INFO", "$JS.API.STREAM.INFO.OP_FENCE", "$JS.API.CONSUMER.INFO.OP_FENCE.>", "$JS.API.CONSUMER.MSG.NEXT.OP_FENCE.>", "$JS.ACK.OP_FENCE.>"],
      subscribe: ["_INBOX.>"]
    } },
    { user: "persist-candidate", password: "local-probe-candidate", permissions: {
      publish: ["$JS.API.INFO", "$JS.API.STREAM.INFO.OP_FENCE", "$JS.API.CONSUMER.INFO.OP_FENCE.>", "$JS.API.CONSUMER.MSG.NEXT.OP_FENCE.>", "$JS.ACK.OP_FENCE.>", "$JS.API.STREAM.MSG.GET.OP_FENCE"],
      subscribe: ["_INBOX.>"]
    } }
  ]
}
'@ | Set-Content -LiteralPath $natsConfig
$redisConfig = Join-Path $state 'redis.conf'
@"
bind 127.0.0.1
port 39228
protected-mode yes
save ""
appendonly no
dir .
"@ | Set-Content -LiteralPath $redisConfig

function Start-ProbeBroker([string]$Phase) {
    $args = "-c `"$natsConfig`" -n syncwave-ordered-batch-probe -a 127.0.0.1 -p 39226 -js -sd `"$state`""
    $child = Start-Process -WindowStyle Hidden -FilePath $server -ArgumentList $args -PassThru `
        -RedirectStandardOutput (Join-Path $state "$Phase.stdout.log") `
        -RedirectStandardError (Join-Path $state "$Phase.stderr.log")
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $listener = @(Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 39226 -ErrorAction SilentlyContinue)
        if ($listener.Count -eq 1 -and $listener[0].OwningProcess -eq $child.Id) {
            return $child
        }
        if ($child.HasExited) { break }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$child.HasExited -and $child.Path -eq $server) { Stop-Process -Id $child.Id }
    throw "Could not start the isolated probe broker; logs: $state"
}

function Stop-ProbeProcess($Child, [string]$ExpectedPath) {
    if ($null -eq $Child -or $Child.HasExited) { return }
    $actual = Get-Process -Id $Child.Id
    if ($actual.Path -ne $ExpectedPath -or $actual.StartTime -ne $Child.StartTime) {
        throw 'The probe process identity changed.'
    }
    Stop-Process -Id $Child.Id
    if (!$Child.WaitForExit(5000)) { throw 'Probe process did not stop.' }
}

$child = $null
$redisChild = $null
$pgStarted = $false
try {
    $child = Start-ProbeBroker 'before-restart'
    & $probe before-restart
    if ($LASTEXITCODE -ne 0) { throw "Before-restart probe failed with exit $LASTEXITCODE" }
    Stop-ProbeProcess $child $server
    $child = Start-ProbeBroker 'after-restart'
    & $probe after-restart
    if ($LASTEXITCODE -ne 0) { throw "After-restart probe failed with exit $LASTEXITCODE" }

    & $pgInit -D $pgData -U probe -A trust -E UTF8 --no-locale *> (Join-Path $state 'initdb.log')
    if ($LASTEXITCODE -ne 0) { throw "Isolated initdb failed; logs: $state" }
    $pgLog = Join-Path $state 'postgres.log'
    $pgArguments = 'start -D "{0}" -w -t 25 -o "-h 127.0.0.1 -p 39227" -l "{1}"' -f $pgData, $pgLog
    $pgStarter = Start-Process -WindowStyle Hidden -FilePath $pgCtl -ArgumentList $pgArguments -PassThru `
        -RedirectStandardOutput (Join-Path $state 'pg-start.stdout.log') `
        -RedirectStandardError (Join-Path $state 'pg-start.stderr.log')
    if (!$pgStarter.WaitForExit(30000) -or $pgStarter.ExitCode -ne 0) {
        throw "Isolated PostgreSQL failed to start; logs: $state"
    }
    $pgStarted = $true
    & $probe transactions
    if ($LASTEXITCODE -ne 0) { throw "Transaction probe failed with exit $LASTEXITCODE" }
    & $probe saturation
    if ($LASTEXITCODE -ne 0) { throw "Saturated takeover probe failed with exit $LASTEXITCODE" }
    $redisChild = Start-Process -WindowStyle Hidden -FilePath $redisServer -WorkingDirectory $state -ArgumentList 'redis.conf' -PassThru `
        -RedirectStandardOutput (Join-Path $state 'redis.stdout.log') `
        -RedirectStandardError (Join-Path $state 'redis.stderr.log')
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $listener = @(Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 39228 -ErrorAction SilentlyContinue)
        if ($listener.Count -eq 1 -and $listener[0].OwningProcess -eq $redisChild.Id) { break }
        if ($redisChild.HasExited -or [DateTime]::UtcNow -ge $deadline) { throw "Isolated Redis not ready; logs: $state" }
        Start-Sleep -Milliseconds 150
    } while ($true)
    & $probe ownership
    if ($LASTEXITCODE -ne 0) { throw "Ownership probe failed with exit $LASTEXITCODE" }
} finally {
    try {
        try {
            Stop-ProbeProcess $redisChild $redisServer
        } finally {
            if ($pgStarted) {
                & $pgCtl stop -D $pgData -m fast -w -t 15
                if ($LASTEXITCODE -ne 0) { throw "Isolated PostgreSQL failed to stop; logs: $state" }
            }
        }
    } finally {
        Stop-ProbeProcess $child $server
    }
}

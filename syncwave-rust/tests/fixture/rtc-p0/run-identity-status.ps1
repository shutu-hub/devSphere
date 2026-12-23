param(
    [Parameter(Mandatory)][string]$EvidencePath,
    [string[]]$TestName = @('rtc_status_batch_checks_real_sessions_for_collaboration_only'),
    [switch]$LeaseChecks,
    [switch]$CallCommands,
    [switch]$CallGroupControls,
    [switch]$CallReads,
    [switch]$CallEvents,
    [switch]$CallDelivery,
    [switch]$CallRealtime,
    [string]$DesktopRtcExecutable,
    [switch]$DesktopRtcAudio,
    [switch]$DesktopRtcVideo,
    [switch]$DesktopRtcShare,
    [switch]$MediaCallbacks,
    [switch]$MediaReconcile,
    [switch]$MediaProbe,
    [switch]$MediaPartition,
    [switch]$PublishQuota,
    [switch]$AdmissionProbe,
    [ValidateSet('stock', 'protected')][string]$CandidateFlavor
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$docker = @('-d', 'Ubuntu-22.04', '--exec', 'docker')
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$source = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $project.Replace('\', '/')
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve Rust workspace in WSL' }
$output = (New-Item -ItemType Directory -Path $EvidencePath -Force).FullName
$environment = Join-Path $output 'environment.txt'
$sandbox = "syncwave-rtc-identity-$([guid]::NewGuid().ToString('N').Substring(0, 10))"
$pg = "$sandbox-pg"
$redis = "$sandbox-redis"
$nats = "$sandbox-nats"
$ownedContainers = @()
$ownsNetwork = $false
$envFile = (New-TemporaryFile).FullName
$redisAcl = (New-TemporaryFile).FullName
$natsConfig = $null
$desktopJob = $null
$desktopExchange = $null
$desktopPorts = @{}
$pgImage = 'postgres@sha256:e5d2edd28b1f8d40a0a6c0c9cdc545b19b56a0d5d88f94bc11a97d970d4700d0'
$redisImage = 'redis@sha256:ff02b58f971e7d7d156a1267e283fcbbeee91773b6aa36c49dac28ecfe28eadf'
$rustImage = 'rust@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57'
$natsImage = 'nats@sha256:e4bf19f15fd3218814a4e3c9e0064e1334bd8aa20d5984b9f1a0afd084f8cc00'
$exitCode = 1
$revision = git -C $project rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Cannot identify workspace Git base' }

function New-FixtureSecret {
    [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(24))
}

if ($LeaseChecks) { $TestName = @('rtc_leases_follow_authoritative_room_seat_node_and_identity') }
if ($CallCommands -and !$LeaseChecks) { throw 'Call command coverage requires the real Collaboration and Identity fixture' }
if ($CallGroupControls -and !$CallCommands) { throw 'Group call control tests require the command fixture' }
if ($CallReads -and !$CallCommands) { throw 'Call read coverage requires calls from the real command fixture' }
if ($CallEvents -and !$CallCommands) { throw 'Call event coverage requires calls from the real command fixture' }
if ($CallDelivery -and !$CallCommands) { throw 'RTC delivery coverage requires real call commands' }
if ($CallRealtime -and !($CallDelivery -and $CallEvents)) { throw 'RTC websocket coverage requires delivery authorization and the real Outbox stream' }
if ($DesktopRtcExecutable -and !($CallRealtime -and $CallReads)) { throw 'Packaged RTC verification requires WebSocket and call reads' }
if ($DesktopRtcAudio -and (!$DesktopRtcExecutable -or $CandidateFlavor)) { throw 'Packaged RTC media uses its own protected candidate' }
if ($DesktopRtcVideo -and !$DesktopRtcAudio) { throw 'Packaged video verification requires the native media fixture' }
if ($DesktopRtcShare -and !$DesktopRtcVideo) { throw 'Packaged sharing verification requires the active video fixture' }
if ($PublishQuota -and (!$LeaseChecks -or $CandidateFlavor -ne 'protected' -or $CallCommands)) { throw 'Publish quota fixture requires protected media authority without command mode' }
if ($MediaCallbacks -and (!$CallCommands -or $CandidateFlavor -ne 'protected')) { throw 'Media callback coverage requires call commands and the protected candidate' }
if ($MediaReconcile -and !$MediaCallbacks) { throw 'Media reconciliation coverage requires the protected node and callback capture' }
if ($CallCommands -and ($MediaProbe -or $AdmissionProbe -or $MediaPartition -or $CandidateFlavor -eq 'stock')) {
    throw 'Call commands accept only the protected candidate for the healthy media lifecycle'
}
if (($MediaProbe -or $AdmissionProbe -or $CandidateFlavor) -and !$LeaseChecks) { throw 'LiveKit probe requires the real lease authority test' }
if ($MediaProbe -and $AdmissionProbe) { throw 'Each probe needs its own fresh Identity session' }
if ($CandidateFlavor -and ($MediaProbe -or $AdmissionProbe)) { throw 'The multi-node test uses its own sessions' }
if ($MediaPartition -and !($MediaProbe -or $AdmissionProbe -or $CandidateFlavor)) { throw 'Partition requires a LiveKit probe' }
$networkMode = if ($DesktopRtcExecutable) { 'isolated bridge, app ports on loopback' } else { 'internal' }
@("started=$([DateTimeOffset]::UtcNow.ToString('o'))", "network=$sandbox ($networkMode)",
    "postgres=$pgImage", "redis=$redisImage", "rust=$rustImage",
    "workspace_base=$revision", "tests=$($TestName -join ',')") |
    Set-Content -LiteralPath $environment -Encoding utf8
foreach ($path in 'Cargo.lock', 'services/identity/src/http.rs', 'services/identity/src/store.rs',
        'services/identity/tests/auth_integration.rs') {
    "$path sha256=$((Get-FileHash -LiteralPath (Join-Path $project $path)).Hash)" |
        Add-Content -LiteralPath $environment
}
if ($LeaseChecks) {
    "nats=$natsImage" | Add-Content -LiteralPath $environment
    $leaseFiles = @('services/collaboration/src/http.rs', 'services/collaboration/src/config.rs',
        'services/collaboration/src/identity.rs', 'services/collaboration/src/rtc.rs',
        'services/collaboration/src/lib.rs', 'services/collaboration/src/error.rs',
        'services/collaboration/src/rtc_commands.rs', 'services/collaboration/src/rtc_media_events.rs',
        'services/collaboration/src/rtc_media_reconcile.rs',
        'services/collaboration/src/rtc_reads.rs', 'services/collaboration/src/sync.rs',
        'services/collaboration/tests/rtc_lease_integration.rs',
        'services/collaboration/migrations/0015_rtc_media_authority.sql', 'services/collaboration/migrations/0016_rtc_call_commands.sql',
        'services/collaboration/migrations/0017_rtc_media_events.sql', 'services/collaboration/migrations/0018_rtc_media_probe_schedule.sql',
        'services/collaboration/migrations/0020_rtc_call_reads.sql',
        'services/collaboration/migrations/0022_rtc_call_outbox.sql', 'services/collaboration/src/rtc_outbox.rs',
        'services/collaboration/src/outbox.rs', 'services/collaboration/tests/rtc_fixture/outbox.rs')
    if ($CallDelivery) { $leaseFiles += 'crates/platform/src/rtc_delivery.rs' }
    if ($CallRealtime) { $leaseFiles += @('services/realtime/src/rtc_router.rs', 'services/realtime/src/gateway.rs',
        'services/realtime/src/internal.rs', 'services/realtime/src/config.rs', 'services/collaboration/tests/rtc_fixture/realtime.rs') }
    if ($PublishQuota) { $leaseFiles += @('services/collaboration/tests/rtc_fixture/publish_quota.rs',
        'tests/fixture/rtc-p0/publish_quota_test.go','tests/fixture/rtc-p0/unpublish_client_probe.go') }
    foreach ($path in $leaseFiles) {
        if (Test-Path -LiteralPath (Join-Path $project $path)) {
            "$path sha256=$((Get-FileHash -LiteralPath (Join-Path $project $path)).Hash)" |
                Add-Content -LiteralPath $environment
        }
    }
}
if ($MediaProbe -or $AdmissionProbe -or $CandidateFlavor) {
    @("media_partition=$MediaPartition", "admission_probe=$AdmissionProbe") | Add-Content -LiteralPath $environment
}
if ($CandidateFlavor) { "candidate_flavor=$CandidateFlavor" | Add-Content -LiteralPath $environment }
if ($CallCommands) { "call_commands=true" | Add-Content -LiteralPath $environment }
if ($CallReads) { "call_reads=true" | Add-Content -LiteralPath $environment }
if ($CallGroupControls) { "call_group_controls=true" | Add-Content -LiteralPath $environment }
if ($CallEvents) { "call_events=true" | Add-Content -LiteralPath $environment }
if ($CallDelivery) { "call_delivery=true" | Add-Content -LiteralPath $environment }
if ($CallRealtime) { "call_realtime=true" | Add-Content -LiteralPath $environment }
if ($MediaCallbacks) { "media_callbacks=true" | Add-Content -LiteralPath $environment }
if ($MediaReconcile) { "media_reconcile=true" | Add-Content -LiteralPath $environment }
if ($PublishQuota) { "publish_quota=true" | Add-Content -LiteralPath $environment }

function Start-RtcDesktopTest([string]$script) {
    $web = (Resolve-Path -LiteralPath (Join-Path $project '../syncwave-web')).Path
    $log = Join-Path $output 'desktop-e2e.log'
    Start-Job -ArgumentList $web,$DesktopRtcExecutable,$desktopExchange,$log,$script -ScriptBlock {
        param($web,$executable,$exchange,$log,$script)
        Set-Location -LiteralPath $web
        $env:SYNCWAVE_TEST_EXECUTABLE = $executable
        $env:SYNCWAVE_RTC_DESKTOP_EXCHANGE = $exchange
        node --test $script *> $log
        Set-Content -LiteralPath (Join-Path $exchange 'node-exit.txt') $LASTEXITCODE
    }
}

try {
    if ($DesktopRtcExecutable) {
        $DesktopRtcExecutable = (Resolve-Path -LiteralPath $DesktopRtcExecutable).Path
        $desktopExchange = [IO.Directory]::CreateTempSubdirectory('syncwave-rtc-exchange-').FullName
        $desktopPorts = @{ IDENTITY = 17401; COLLABORATION = 17402; GATEWAY = 17403 }
        "desktop_executable_sha256=$((Get-FileHash -LiteralPath $DesktopRtcExecutable).Hash)" | Add-Content -LiteralPath $environment
        $asar = Join-Path (Split-Path -Parent $DesktopRtcExecutable) 'resources/app.asar'
        "desktop_asar_sha256=$((Get-FileHash -LiteralPath $asar).Hash)" | Add-Content -LiteralPath $environment
        if ($DesktopRtcAudio) {
            $cert = Join-Path $desktopExchange 'rtc-cert.pem'
            $key = Join-Path $desktopExchange 'rtc-key.pem'
            openssl.exe req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=127.0.0.1' -addext 'subjectAltName=IP:127.0.0.1' -keyout $key -out $cert *> (Join-Path $output 'certificate-build.log')
            if ($LASTEXITCODE -ne 0) { throw 'Could not create the isolated RTC test certificate' }
            pwsh -NoProfile -File (Join-Path $project 'deploy/rtc-livekit/build.ps1') -WindowsBinaryDirectory $desktopExchange -EvidencePath (Join-Path $output 'protected-candidate')
            if ($LASTEXITCODE -ne 0) { throw 'Could not build the protected Windows media candidate' }
            $desktopJob = Start-RtcDesktopTest 'tests/rtc-audio-real.e2e.mjs'
            $originFile = Join-Path $desktopExchange 'desktop-signal-origin.txt'
            for ($i = 0; $i -lt 150 -and !(Test-Path -LiteralPath $originFile); $i++) { Start-Sleep -Milliseconds 100 }
            $desktopSignal = (Get-Content -LiteralPath $originFile -Raw).Trim()
            if ($desktopSignal -notmatch '^wss://127\.0\.0\.1:\d+$') { throw 'Invalid isolated WSS relay address' }
        }
    }
    if ($MediaProbe -or $AdmissionProbe -or $CandidateFlavor) {
        pwsh -NoProfile -File (Join-Path $PSScriptRoot 'run-livekit-linux.ps1') -ProbeLease -ExportAuthorityProbe -EvidencePath (Join-Path $output 'media-build')
        if ($LASTEXITCODE -ne 0) { throw 'Could not build the isolated Go media probe' }
    }
    $networkLog = Join-Path $output 'network.log'
    if ($DesktopRtcExecutable) {
        wsl.exe @docker network create $sandbox *> $networkLog
    } else {
        wsl.exe @docker network create --internal $sandbox *> $networkLog
    }
    if ($LASTEXITCODE -ne 0) {
        Get-Content -LiteralPath $networkLog -Tail 8
        throw 'Could not create isolated network'
    }
    $ownsNetwork = $true
    $adminPassword = New-FixtureSecret
    $pgStartup = Join-Path $output 'postgres-start.log'
    wsl.exe @docker run -d --name $pg --network $sandbox --network-alias p0pg -e POSTGRES_DB=syncwave_identity -e "POSTGRES_PASSWORD=$adminPassword" $pgImage *> $pgStartup
    if ($LASTEXITCODE -ne 0) { Get-Content -LiteralPath $pgStartup -Tail 5; throw 'Could not start isolated PostgreSQL' }
    $ownedContainers += $pg
    $healthPassword = New-FixtureSecret
    $identityRedisPassword = New-FixtureSecret
    $redisRules = @('user default reset off',
        "user health on >$healthPassword -@all +ping",
        "user identity on >$identityRedisPassword ~syncwave:identity:* -@all +ping +set +getdel +ttl")
    if ($LeaseChecks) {
        $collaborationRedisPassword = New-FixtureSecret
        $redisRules += "user collaboration on >$collaborationRedisPassword ~syncwave:message:* -@all +ping +get +set +del +exists +expire +pexpire +ttl +pttl +incr +eval +evalsha +mget +setnx +hget +hset +hdel +hgetall +hmget"
    }
    if ($CallRealtime) {
        $realtimeRedisPassword = New-FixtureSecret
        $redisRules += "user realtime on >$realtimeRedisPassword ~syncwave:realtime:* -@all +ping +get +mget +set +del +expire +ttl +sadd +srem +smembers +eval"
    }
    $redisRules | Set-Content -LiteralPath $redisAcl -Encoding utf8
    $linuxAcl = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $redisAcl.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve fixture Redis ACL in WSL' }
    wsl.exe @docker run -d --name $redis --network $sandbox --network-alias p0redis --mount "type=bind,src=$linuxAcl,dst=/fixture.acl,readonly" $redisImage redis-server --appendonly no --aclfile /fixture.acl | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not start isolated Redis' }
    $ownedContainers += $redis

    $ready = $false
    for ($attempt = 0; $attempt -lt 40; $attempt++) {
        wsl.exe @docker exec $pg pg_isready -h 127.0.0.1 -d syncwave_identity -U postgres | Out-Null
        $pgReady = $LASTEXITCODE -eq 0
        $ping = wsl.exe @docker exec -e "REDISCLI_AUTH=$healthPassword" $redis redis-cli --user health ping
        if ($pgReady -and $LASTEXITCODE -eq 0 -and $ping -eq 'PONG') {
            $ready = $true
            break
        }
        Start-Sleep -Milliseconds 250
    }
    if (!$ready) { throw 'Identity fixture dependencies did not become ready' }

    $runtimePassword = New-FixtureSecret
    $migrationPassword = New-FixtureSecret
    $provision = @"
CREATE ROLE syncwave_identity_runtime LOGIN PASSWORD '$runtimePassword' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_identity_migrator LOGIN PASSWORD '$migrationPassword' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
ALTER DATABASE syncwave_identity OWNER TO syncwave_identity_migrator;
REVOKE CONNECT ON DATABASE syncwave_identity FROM PUBLIC;
GRANT CONNECT ON DATABASE syncwave_identity TO syncwave_identity_runtime;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_identity_runtime;
"@
    $provision | wsl.exe @docker exec -i $pg psql -X -U postgres -d syncwave_identity -v ON_ERROR_STOP=1 *> (Join-Path $output 'provision.log')
    if ($LASTEXITCODE -ne 0) { throw 'Could not provision isolated Identity database roles' }

    $identityDsn = "postgresql://syncwave_identity_runtime:${runtimePassword}@p0pg:5432/syncwave_identity"
    $identityCollaborationToken = New-FixtureSecret
    $envRows = @("SYNCWAVE_POSTGRES_URL=$identityDsn",
        "SYNCWAVE_IDENTITY_MIGRATE_POSTGRES_URL=postgresql://syncwave_identity_migrator:${migrationPassword}@p0pg:5432/syncwave_identity",
        "SYNCWAVE_REDIS_URL=redis://health:${healthPassword}@p0redis:6379/0",
        "SYNCWAVE_BUSINESS_REDIS_URL=redis://identity:${identityRedisPassword}@p0redis:6379/0",
        'SYNCWAVE_REALTIME_INTERNAL_URL=http://127.0.0.1:8080',
        "SYNCWAVE_REALTIME_SERVICE_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN=$identityCollaborationToken",
        "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN=$(New-FixtureSecret)")
    if ($LeaseChecks) {
        $collaborationPassword = New-FixtureSecret
        $collaborationMigratorPassword = New-FixtureSecret
        $provisionLease = @"
CREATE ROLE syncwave_collaboration_runtime LOGIN PASSWORD '$collaborationPassword' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_collaboration_migrator LOGIN PASSWORD '$collaborationMigratorPassword' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE DATABASE syncwave_collaboration OWNER syncwave_collaboration_migrator;
REVOKE CONNECT ON DATABASE syncwave_collaboration FROM PUBLIC;
GRANT CONNECT ON DATABASE syncwave_collaboration TO syncwave_collaboration_runtime;
\connect syncwave_collaboration
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_collaboration_runtime;
"@
        $provisionLease | wsl.exe @docker exec -i $pg psql -X -U postgres -d syncwave_identity -v ON_ERROR_STOP=1 *> (Join-Path $output 'provision-collaboration.log')
        if ($LASTEXITCODE -ne 0) { throw 'Could not provision isolated Collaboration database' }
        $natsHealthPassword = New-FixtureSecret
        $natsMessagePassword = New-FixtureSecret
        $natsOutbox = ''
        if ($CallEvents) {
            $natsOutboxPassword = New-FixtureSecret
            $natsOutboxPermissions = '{ publish: ["events.collaboration.>", "events.files.file_reference.>", "events.notification.fanout.>", "$JS.API.INFO", "$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS", "$JS.API.STREAM.INFO.SYNCWAVE_FILES_REF_EVENTS", "$JS.API.STREAM.INFO.SYNCWAVE_NOTIFICATION_FANOUT"], subscribe: ["_INBOX.>"] }'
            $natsOutbox = ",`n    { user: `"outbox`", password: `"$natsOutboxPassword`", permissions: $natsOutboxPermissions }"
        }
        if ($CallRealtime) {
            $natsGatewayPassword = New-FixtureSecret
            $natsRtcPassword = New-FixtureSecret
            $gatewayPermissions = '{ publish: ["presence.user.>"], subscribe: ["delivery.node.>","delivery.rtc.node.>","presence.user.>","_INBOX.>"] }'
            $rtcPermissions = '{ publish: ["delivery.rtc.node.>","events.realtime.dlq.rtc","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_REALTIME_DLQ","$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS","$JS.API.CONSUMER.INFO.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery","$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery","$JS.ACK.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery.>"], subscribe: ["_INBOX.>"] }'
            $natsOutbox += ",`n    { user: `"realtime`", password: `"$natsGatewayPassword`", permissions: $gatewayPermissions }"
            $natsOutbox += ",`n    { user: `"realtime-rtc`", password: `"$natsRtcPassword`", permissions: $rtcPermissions }"
        }
        $natsConfig = (New-TemporaryFile).FullName
        @"
jetstream: enabled
authorization {
  users: [
    { user: "health", password: "$natsHealthPassword" },
    { user: "message-api", password: "$natsMessagePassword" }$natsOutbox
  ]
}
"@ | Set-Content -LiteralPath $natsConfig -Encoding utf8
        $linuxNatsConfig = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $natsConfig.Replace('\', '/')
        if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve fixture NATS config in WSL' }
        $natsStartup = Join-Path $output 'nats-start.log'
        wsl.exe @docker run -d --name $nats --network $sandbox --network-alias p0nats --mount "type=bind,src=$linuxNatsConfig,dst=/fixture.conf,readonly" $natsImage -c /fixture.conf *> $natsStartup
        if ($LASTEXITCODE -ne 0) { Get-Content -LiteralPath $natsStartup -Tail 5; throw 'Could not start isolated JetStream' }
        $ownedContainers += $nats
        $envRows[0] = "SYNCWAVE_POSTGRES_URL=postgresql://syncwave_collaboration_runtime:${collaborationPassword}@p0pg:5432/syncwave_collaboration"
        $envRows += @(
            "SYNCWAVE_P0_IDENTITY_POSTGRES_URL=$identityDsn",
            "SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL=postgresql://syncwave_collaboration_migrator:${collaborationMigratorPassword}@p0pg:5432/syncwave_collaboration",
            'SYNCWAVE_NATS_URL=nats://p0nats:4222', 'SYNCWAVE_NATS_USER=health', "SYNCWAVE_NATS_PASSWORD=$natsHealthPassword",
            'SYNCWAVE_MESSAGE_NATS_USER=message-api', "SYNCWAVE_MESSAGE_NATS_PASSWORD=$natsMessagePassword",
            "SYNCWAVE_MESSAGE_REDIS_URL=redis://collaboration:${collaborationRedisPassword}@p0redis:6379",
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN=$identityCollaborationToken",
            "SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_SYNC_TOKEN_SECRET=$(New-FixtureSecret)",
            'SYNCWAVE_FILES_INTERNAL_URL=http://127.0.0.1:8080',
            "SYNCWAVE_FILES_SERVICE_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_FILES_READ_GRANT_SECRET=$(New-FixtureSecret)",
            "SYNCWAVE_P0_NODE_A_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_P0_NODE_B_TOKEN=$(New-FixtureSecret)",
            "SYNCWAVE_RTC_LIVEKIT_API_KEY=p0-$(New-FixtureSecret)",
            "SYNCWAVE_RTC_LIVEKIT_API_SECRET=$(New-FixtureSecret)"
        )
    }
    if ($MediaProbe) { $envRows += 'SYNCWAVE_RTC_P0_MEDIA_PROBE=/target/rtc-authority-probe' }
    if ($AdmissionProbe) { $envRows += 'SYNCWAVE_RTC_P0_ADMISSION_PROBE=/target/rtc-authority-probe' }
    if ($CallCommands) { $envRows += 'SYNCWAVE_RTC_P1_CALL_COMMANDS=true' }
    if ($CallGroupControls) { $envRows += 'SYNCWAVE_RTC_P1_GROUP_CONTROLS=true' }
    if ($CallReads) { $envRows += 'SYNCWAVE_RTC_P1_CALL_READS=true' }
    if ($CallDelivery) { $envRows += 'SYNCWAVE_RTC_P1_CALL_DELIVERY=true' }
    if ($DesktopRtcExecutable) {
        $envRows += 'SYNCWAVE_RTC_DESKTOP_EXCHANGE=/desktop-rtc-fixture'
        foreach ($name in 'IDENTITY','COLLABORATION','GATEWAY') {
            $envRows += "SYNCWAVE_RTC_DESKTOP_${name}_PORT=$($desktopPorts[$name])"
        }
        if ($DesktopRtcAudio) {
            $envRows += @("SYNCWAVE_RTC_DESKTOP_SIGNAL_ORIGIN=$desktopSignal",
                "SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET=$(New-FixtureSecret)", "SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET=$(New-FixtureSecret)")
            if ($DesktopRtcVideo) { $envRows += 'SYNCWAVE_RTC_DESKTOP_VIDEO=true' }
            if ($DesktopRtcShare) { $envRows += 'SYNCWAVE_RTC_DESKTOP_SHARE=true' }
        }
    }
    if ($CallRealtime) {
        $envRows += @('SYNCWAVE_RTC_P1_CALL_REALTIME=true', "SYNCWAVE_RTC_REALTIME_REDIS=redis://realtime:${realtimeRedisPassword}@p0redis:6379/0",
            "SYNCWAVE_RTC_GATEWAY_NATS_PASSWORD=$natsGatewayPassword", "SYNCWAVE_RTC_ROUTER_NATS_PASSWORD=$natsRtcPassword",
            "SYNCWAVE_RTC_HEALTH_REDIS=redis://health:${healthPassword}@p0redis:6379/0",
            "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN=$(New-FixtureSecret)", "SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN=$(New-FixtureSecret)")
    }
    if ($CallEvents) {
        $envRows += @('SYNCWAVE_RTC_P1_CALL_EVENTS=true', 'SYNCWAVE_OUTBOX_NATS_USER=outbox',
            "SYNCWAVE_OUTBOX_NATS_PASSWORD=$natsOutboxPassword", 'SYNCWAVE_OUTBOX_POLL_MS=25',
            'SYNCWAVE_OUTBOX_BACKOFF_BASE_MS=250', 'SYNCWAVE_OUTBOX_BACKOFF_MAX_MS=2000',
            'SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS=500', 'SYNCWAVE_OUTBOX_MAX_ATTEMPTS=10')
    }
    if ($MediaCallbacks) {
        $envRows += @('SYNCWAVE_RTC_P1_MEDIA_CALLBACKS=true',
            "SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET=$(New-FixtureSecret)",
            "SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET=$(New-FixtureSecret)")
    }
    if ($MediaReconcile) { $envRows += 'SYNCWAVE_RTC_P1_MEDIA_RECONCILE=true' }
    if ($CandidateFlavor) {
        $envRows += @("SYNCWAVE_RTC_P0_CANDIDATE=/target/rtc-livekit-$CandidateFlavor", 'SYNCWAVE_RTC_P0_CANDIDATE_DRIVER=/target/rtc-authority-probe')
    }
    if ($MediaPartition) { $envRows += 'SYNCWAVE_RTC_P0_MEDIA_FAULT=partition' }
    if ($PublishQuota) { $envRows += 'SYNCWAVE_RTC_P1_PUBLISH_QUOTA=true' }
    $envRows | Set-Content -LiteralPath $envFile -Encoding utf8
    $linuxEnv = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $envFile.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve fixture environment in WSL' }

    $rustArgs = @('--rm', '--network', $sandbox, '--env-file', $linuxEnv,
        '--mount', "type=bind,src=$source,dst=/workspace,readonly",
        '--mount', 'type=volume,src=syncwave-s1-cargo-cache,dst=/usr/local/cargo',
        '--mount', 'type=volume,src=syncwave-rtc-identity-target-20261219,dst=/target',
        '-e', 'RUSTUP_TOOLCHAIN=1.93.0-x86_64-unknown-linux-gnu',
        '-e', 'CARGO_TARGET_DIR=/target', '-e', 'CARGO_BUILD_JOBS=2', '-w', '/workspace', $rustImage)
    $desktopArgs = @()
    if ($DesktopRtcExecutable) {
        $linuxExchange = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $desktopExchange.Replace('\', '/')
        if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve desktop fixture exchange path' }
        foreach ($port in $desktopPorts.Values) { $desktopArgs += @('-p', "127.0.0.1::${port}") }
        $desktopArgs += @('--mount', "type=bind,src=$linuxExchange,dst=/desktop-rtc-fixture")
    }
    wsl.exe @docker run @rustArgs cargo run --offline --locked -p syncwave-identity --bin identity-migrate *> (Join-Path $output 'migration.log')
    $migrationExit = $LASTEXITCODE
    "migration_exit=$migrationExit" | Add-Content -LiteralPath $environment
    if ($migrationExit -ne 0) {
        Get-Content -LiteralPath (Join-Path $output 'migration.log') -Tail 14
        throw 'Identity migration failed'
    }

    if ($LeaseChecks) {
        wsl.exe @docker run @rustArgs cargo run --offline --locked -p syncwave-collaboration --bin collaboration-migrate *> (Join-Path $output 'migration-collaboration.log')
        $migrationExit = $LASTEXITCODE
        "collaboration_migration_exit=$migrationExit" | Add-Content -LiteralPath $environment
        if ($migrationExit -ne 0) {
            Get-Content -LiteralPath (Join-Path $output 'migration-collaboration.log') -Tail 15
            throw 'Collaboration migration failed'
        }
        if ($CallRealtime) {
            wsl.exe @docker run @rustArgs cargo build --offline --locked -p syncwave-realtime --bin realtime-gateway --bin realtime-rtc-router *> (Join-Path $output 'realtime-build.log')
            if ($LASTEXITCODE -ne 0) { Get-Content -LiteralPath (Join-Path $output 'realtime-build.log') -Tail 20; throw 'RTC Realtime build failed' }
        }
        if ($DesktopRtcExecutable) {
            $testContainer = "$sandbox-desktop"
            $detachedArgs = $rustArgs | Where-Object { $_ -ne '--rm' }
            wsl.exe @docker run -d --name $testContainer @desktopArgs @detachedArgs cargo test --offline --locked -p syncwave-collaboration --features integration --test rtc_lease_integration -- --exact @TestName --nocapture *> (Join-Path $output 'desktop-container-start.log')
            if ($LASTEXITCODE -ne 0) { Get-Content (Join-Path $output 'desktop-container-start.log') -Tail 10; throw 'Could not start isolated desktop backend' }
            $ownedContainers += $testContainer
            $endpoints = @{}
            $ports = $null
            $portLog = Join-Path $output 'desktop-port-map.log'
            for ($i = 0; $i -lt 5 -and !$ports; $i++) {
                wsl.exe @docker inspect --format '{{json .NetworkSettings.Ports}}' $testContainer *> $portLog
                if ($LASTEXITCODE -eq 0) { $ports = Get-Content -LiteralPath $portLog -Raw | ConvertFrom-Json -AsHashtable }
                if (!$ports) { Start-Sleep -Milliseconds 250 }
            }
            $endpointPairs = @(@('IDENTITY','identity'), @('COLLABORATION','collaboration'), @('GATEWAY','realtime'))
            foreach ($pair in $endpointPairs) {
                $port = $desktopPorts[$pair[0]]
                $mapping = @(if ($ports) { $ports["${port}/tcp"] })
                if ($mapping.Count -ne 1 -or $mapping[0].HostIp -ne '127.0.0.1' -or $mapping[0].HostPort -notmatch '^\d+$') { throw 'Invalid desktop loopback port mapping' }
                $endpoints[$pair[1]] = "http://127.0.0.1:$($mapping[0].HostPort)"
            }
            $endpoints | ConvertTo-Json -Compress | Set-Content -LiteralPath (Join-Path $desktopExchange 'desktop-host-endpoints.json')
            if (!$desktopJob) { $desktopJob = Start-RtcDesktopTest 'tests/rtc-incoming-real.e2e.mjs' }
            wsl.exe @docker logs --follow $testContainer *> (Join-Path $output 'test.log')
            $terminal = wsl.exe @docker wait $testContainer
            if ($LASTEXITCODE -ne 0) { throw 'Could not verify isolated desktop backend exit' }
            $exitCode = [int]$terminal
        } else {
            wsl.exe @docker run @rustArgs cargo test --offline --locked -p syncwave-collaboration --features integration --test rtc_lease_integration -- --exact @TestName --nocapture *> (Join-Path $output 'test.log')
            $exitCode = $LASTEXITCODE
        }
    } else {
        wsl.exe @docker run @rustArgs cargo test --offline --locked -p syncwave-identity --features integration --test auth_integration -- --exact @TestName *> (Join-Path $output 'test.log')
        $exitCode = $LASTEXITCODE
    }
    if ($desktopJob -and $exitCode -eq 0) {
        $completed = Wait-Job -Job $desktopJob -Timeout 20
        $nodeExit = Join-Path $desktopExchange 'node-exit.txt'
        if (!$completed -or !(Test-Path -LiteralPath $nodeExit)) { throw 'Packaged desktop fixture did not report completion' }
        $desktopExitCode = [int](Get-Content -LiteralPath $nodeExit -Raw)
        "desktop_exit_code=$desktopExitCode" | Add-Content -LiteralPath $environment
        if ($desktopExitCode -ne 0) { $exitCode = $desktopExitCode }
    }
    Get-Content -LiteralPath (Join-Path $output 'test.log') -Tail 35
    if ($exitCode -ne 0) {
        $containerState = Join-Path $output 'fixture-state.txt'
        foreach ($container in $ownedContainers) {
            wsl.exe @docker inspect --format '{{.Name}} {{.State.Status}} exit={{.State.ExitCode}}' $container |
                Add-Content -LiteralPath $containerState
        }
        wsl.exe @docker exec -e "REDISCLI_AUTH=$healthPassword" $redis redis-cli --user health ping |
            Add-Content -LiteralPath $containerState
    }
} finally {
    @("exit_code=$exitCode", "finished=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
    if ($ownedContainers) { wsl.exe @docker rm --force --volumes @ownedContainers | Out-Null }
    if ($ownsNetwork) { wsl.exe @docker network rm $sandbox | Out-Null }
    Remove-Item -LiteralPath $envFile, $redisAcl
    if ($natsConfig) { Remove-Item -LiteralPath $natsConfig }
    if ($desktopJob) { Stop-Job -Job $desktopJob; Remove-Job -Job $desktopJob }
    if ($desktopExchange) {
        $resolved = (Resolve-Path -LiteralPath $desktopExchange).Path
        $fixtureRoot = Join-Path ([IO.Path]::GetTempPath()) 'syncwave-rtc-exchange-'
        if (!$resolved.StartsWith($fixtureRoot, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unexpected desktop fixture directory' }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
exit $exitCode

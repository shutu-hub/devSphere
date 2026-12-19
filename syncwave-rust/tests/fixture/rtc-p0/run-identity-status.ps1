param(
    [Parameter(Mandatory)][string]$EvidencePath,
    [string[]]$TestName = @('rtc_status_batch_checks_real_sessions_for_collaboration_only')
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
$ownedContainers = @()
$ownsNetwork = $false
$envFile = (New-TemporaryFile).FullName
$pgImage = 'postgres@sha256:e5d2edd28b1f8d40a0a6c0c9cdc545b19b56a0d5d88f94bc11a97d970d4700d0'
$redisImage = 'redis@sha256:ff02b58f971e7d7d156a1267e283fcbbeee91773b6aa36c49dac28ecfe28eadf'
$rustImage = 'rust@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57'
$exitCode = 1

function New-FixtureSecret {
    [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(24))
}

@("started=$([DateTimeOffset]::UtcNow.ToString('o'))", "network=$sandbox (internal)",
    "postgres=$pgImage", "redis=$redisImage", "rust=$rustImage",
    "tests=$($TestName -join ',')") | Set-Content -LiteralPath $environment -Encoding utf8

try {
    wsl.exe @docker network create --internal $sandbox | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not create isolated network' }
    $ownsNetwork = $true
    $adminPassword = New-FixtureSecret
    wsl.exe @docker run -d --name $pg --network $sandbox --network-alias p0pg -e POSTGRES_DB=syncwave_identity -e "POSTGRES_PASSWORD=$adminPassword" $pgImage | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not start isolated PostgreSQL' }
    $ownedContainers += $pg
    wsl.exe @docker run -d --name $redis --network $sandbox --network-alias p0redis $redisImage redis-server --appendonly no | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not start isolated Redis' }
    $ownedContainers += $redis

    $ready = $false
    for ($attempt = 0; $attempt -lt 40; $attempt++) {
        wsl.exe @docker exec $pg pg_isready -h 127.0.0.1 -d syncwave_identity -U postgres | Out-Null
        $pgReady = $LASTEXITCODE -eq 0
        $ping = wsl.exe @docker exec $redis redis-cli ping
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

    @("SYNCWAVE_POSTGRES_URL=postgresql://syncwave_identity_runtime:${runtimePassword}@p0pg:5432/syncwave_identity",
        "SYNCWAVE_IDENTITY_MIGRATE_POSTGRES_URL=postgresql://syncwave_identity_migrator:${migrationPassword}@p0pg:5432/syncwave_identity",
        'SYNCWAVE_REDIS_URL=redis://p0redis:6379/0',
        'SYNCWAVE_REALTIME_INTERNAL_URL=http://127.0.0.1:8080',
        "SYNCWAVE_REALTIME_SERVICE_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN=$(New-FixtureSecret)",
        "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN=$(New-FixtureSecret)") |
        Set-Content -LiteralPath $envFile -Encoding utf8
    $linuxEnv = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $envFile.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve fixture environment in WSL' }

    $rustArgs = @('--rm', '--network', $sandbox, '--env-file', $linuxEnv,
        '--mount', "type=bind,src=$source,dst=/workspace,readonly",
        '--mount', 'type=volume,src=syncwave-s1-cargo-cache,dst=/usr/local/cargo',
        '--mount', 'type=volume,src=syncwave-rtc-identity-target-20261219,dst=/target',
        '-e', 'CARGO_TARGET_DIR=/target', '-e', 'CARGO_BUILD_JOBS=2', '-w', '/workspace', $rustImage)
    wsl.exe @docker run @rustArgs cargo run --offline --locked -p syncwave-identity --bin identity-migrate *> (Join-Path $output 'migration.log')
    $migrationExit = $LASTEXITCODE
    "migration_exit=$migrationExit" | Add-Content -LiteralPath $environment
    if ($migrationExit -ne 0) {
        Get-Content -LiteralPath (Join-Path $output 'migration.log') -Tail 14
        throw 'Identity migration failed'
    }

    wsl.exe @docker run @rustArgs cargo test --offline --locked -p syncwave-identity --features integration --test auth_integration -- --exact @TestName *> (Join-Path $output 'test.log')
    $exitCode = $LASTEXITCODE
    Get-Content -LiteralPath (Join-Path $output 'test.log') -Tail 35
} finally {
    @("exit_code=$exitCode", "finished=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
    if ($ownedContainers) { wsl.exe @docker rm --force --volumes @ownedContainers | Out-Null }
    if ($ownsNetwork) { wsl.exe @docker network rm $sandbox | Out-Null }
    Remove-Item -LiteralPath $envFile
}
exit $exitCode

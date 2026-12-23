param(
    [Parameter(Mandatory)][string]$ChromiumExecutable,
    [Parameter(Mandatory)][string]$PeerExecutable,
    [Parameter(Mandatory)][string]$CertificateDirectory,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][string]$EvidencePath,
    [ValidateSet('reject', 'trusted', 'profile-trusted')][string]$Mode = 'reject',
    [switch]$ReverseOrder,
    [switch]$RtcOnly
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../..')).Path
$evidence = [IO.Path]::GetFullPath($EvidencePath)
New-Item -ItemType Directory -Path $evidence -Force | Out-Null
$browser = (Resolve-Path -LiteralPath (Join-Path $project 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs')).Path
$livekit = (Resolve-Path -LiteralPath (Join-Path $project 'research/repos/livekit')).Path
$turn = Join-Path $PSScriptRoot 'browser_peer_turn.go'
$chrome = (Resolve-Path -LiteralPath $ChromiumExecutable).Path
$peer = (Resolve-Path -LiteralPath $PeerExecutable).Path
$nodeCommands = @(Get-Command node.exe -CommandType Application -All)
$nodeCommand = $nodeCommands | Where-Object Version -eq '24.24.0.0' | Select-Object -First 1
$node = if ($nodeCommand) { $nodeCommand.Source } else { $nodeCommands[0].Source }
$thumb = $Thumbprint.ToUpperInvariant()
$store = "Cert:/CurrentUser/Root/$thumb"
$machineStore = "Cert:/LocalMachine/Root/$thumb"
$root = (Resolve-Path -LiteralPath (Join-Path $CertificateDirectory 'root.cer')).Path
$rootPEM = (Resolve-Path -LiteralPath (Join-Path $CertificateDirectory 'root.pem')).Path
$leaf = (Resolve-Path -LiteralPath (Join-Path $CertificateDirectory 'turn.pem')).Path
$leafKey = (Resolve-Path -LiteralPath (Join-Path $CertificateDirectory 'turn-key.pem')).Path
$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($root)
try {
    if ($certificate.Thumbprint -ne $thumb -or $certificate.NotAfter -le (Get-Date)) {
        throw 'The test root identity or validity does not match the requested fixture'
    }
} finally {
    $certificate.Dispose()
}
if ((Test-Path -LiteralPath $store) -or (Test-Path -LiteralPath $machineStore)) { throw 'Expected absent test root before this run' }
if (Test-Path -LiteralPath (Join-Path $CertificateDirectory 'root-key.pem')) { throw 'The fixture must not retain the signing key' }

$hostname = 'turn.syncwave.test'
openssl.exe verify -CAfile $rootPEM -purpose sslserver -verify_hostname $hostname $leaf *> (Join-Path $evidence 'leaf-verification.log')
if ($LASTEXITCODE -ne 0) { throw 'The certificate fixture did not pass the explicit chain and hostname check' }

$variables = @{
    GOTOOLCHAIN = 'go1.27.4'
    GOPROXY = 'off'
    SYNCWAVE_R0_TURN_TRANSPORT = 'tls'
    SYNCWAVE_R0_TURN_TLS_HOST = $hostname
    SYNCWAVE_R0_TURN_TLS_CERT = $leaf
    SYNCWAVE_R0_TURN_TLS_KEY = $leafKey
    SYNCWAVE_R0_TURN_EXPECT_REJECTION = ($Mode -eq 'reject').ToString().ToLowerInvariant()
    SYNCWAVE_R0_TURN_PROFILE_ROOT = if ($Mode -eq 'profile-trusted') { $root } else { $null }
}
$previous = @{}
$trustLog = Join-Path $evidence 'windows-trust.log'
function Write-TrustEvent([string]$message) {
    "$([DateTimeOffset]::UtcNow.ToString('o')) $message thumbprint=$thumb" | Add-Content -LiteralPath $trustLog
}

$exitCode = 1
Write-TrustEvent 'absent_before_run'
try {
    foreach ($key in $variables.Keys) {
        $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        [Environment]::SetEnvironmentVariable($key, $variables[$key], 'Process')
    }
    if ($Mode -eq 'trusted') {
        Import-Certificate -FilePath $root -CertStoreLocation 'Cert:/CurrentUser/Root' | Out-Null
        if (!(Test-Path -LiteralPath $store)) { throw 'The approved test root was not imported' }
        Write-TrustEvent 'imported_current_user'
    }
    @(
        "mode=$Mode"
        "root_thumbprint=$thumb"
        "root_sha256=$((Get-FileHash -LiteralPath $root).Hash)"
        "leaf_sha256=$((Get-FileHash -LiteralPath $leaf).Hash)"
        "repo_head=$(git -C $project rev-parse HEAD)"
        "livekit_module=$(git -C $livekit rev-parse HEAD)"
        "go=$(go.exe version)"
        "chromium=$((Get-Item -LiteralPath $chrome).VersionInfo.FileVersion)"
    ) | Set-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    $sources = @($turn, $browser, $peer, $chrome)
    if ($Mode -eq 'profile-trusted') {
        $sources += Join-Path (Split-Path -Parent $browser) 'chromium-fixture-trust.mjs'
    }
    Get-FileHash -LiteralPath $sources | ForEach-Object {
        "$($_.Hash)  $(Split-Path $_.Path -Leaf)"
    } | Set-Content -LiteralPath (Join-Path $evidence 'sha256.txt')
    [string[]]$engines = if ($RtcOnly) { @('rtc') } elseif ($ReverseOrder) { @('rtc', 'str0m') } else { @('str0m', 'rtc') }
    "candidates=$($engines -join ',')" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    go.exe -C $livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge @engines `
        1> (Join-Path $evidence 'browser.json') 2> (Join-Path $evidence 'turn.log')
    $exitCode = $LASTEXITCODE
    Write-TrustEvent "fixture_exit=$exitCode"
} finally {
    foreach ($key in $previous.Keys) { [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process') }
    if ($Mode -eq 'trusted' -and (Test-Path -LiteralPath $store)) {
        Write-TrustEvent 'removing_from_current_user'
        certutil.exe -user -delstore Root $thumb *> (Join-Path $evidence 'root-removal.log')
        if ($LASTEXITCODE -ne 0) { throw "Scoped root removal exited $LASTEXITCODE" }
    }
    if ((Test-Path -LiteralPath $store) -or (Test-Path -LiteralPath $machineStore)) { throw 'The fixture root remains in a Windows trust store' }
    Write-TrustEvent 'absent_after_run'
}
exit $exitCode

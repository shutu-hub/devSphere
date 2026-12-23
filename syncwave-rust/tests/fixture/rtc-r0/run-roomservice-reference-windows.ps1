param(
    [Parameter(Mandatory)][string]$StockBinary,
    [Parameter(Mandatory)][string]$ChromiumExecutable,
    [Parameter(Mandatory)][string]$EvidencePath,
    [switch]$Signaling,
    [switch]$LegacySignaling
)

$ErrorActionPreference = 'Stop'
if ($LegacySignaling -and !$Signaling) { throw 'LegacySignaling requires the SDK signaling probe' }
$stock = (Resolve-Path -LiteralPath $StockBinary).Path
$source = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../research/repos/livekit')).Path
$fixture = Join-Path $PSScriptRoot $(if ($Signaling) { 'signaling_reference_test.go' } else { 'roomservice_reference_test.go' })
$browserName = if ($Signaling) { 'stock-signaling-browser.mjs' } else { 'roomservice-browser-rpc.mjs' }
$browserProbe = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "../../../../syncwave-web/tests/rtc-p0/$browserName")).Path
$evidence = [IO.Path]::GetFullPath($EvidencePath)
New-Item -ItemType Directory -Path $evidence -Force | Out-Null
$environment = Join-Path $evidence 'environment.txt'
$revision = git -C $source rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $revision -ne '8a74bad9688b94282ffb8f511a1f6645738886d1') {
    throw 'The pinned LiveKit revision is required'
}

$tcp = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$udp = [Net.Sockets.UdpClient]::new([Net.IPEndPoint]::new([Net.IPAddress]::Loopback, 0))
try {
    $tcp.Start()
    $port = $tcp.LocalEndpoint.Port
    $udpPort = $udp.Client.LocalEndPoint.Port
} finally {
    $tcp.Stop()
    $udp.Dispose()
}

$key = 'rtc-reference'
$secret = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
$env:LIVEKIT_CONFIG = @{
    port = $port
    bind_addresses = @('127.0.0.1')
    rtc = @{
        node_ip = '127.0.0.1'
        enable_loopback_candidate = $true
        use_external_ip = $false
        udp_port = $udpPort
        tcp_port = 0
        ips = @{ includes = @('127.0.0.1/32') }
    }
    keys = @{ $key = $secret }
} | ConvertTo-Json -Compress -Depth 6
$env:SYNCWAVE_RTC_R0_STOCK_URL = "http://127.0.0.1:$port"
$env:SYNCWAVE_RTC_R0_API_KEY = $key
$env:SYNCWAVE_RTC_R0_API_SECRET = $secret
$env:SYNCWAVE_RTC_R0_BROWSER_PROBE = $browserProbe
$env:SYNCWAVE_RTC_R0_CHROMIUM = (Resolve-Path -LiteralPath $ChromiumExecutable).Path
if ($Signaling) {
    $env:SYNCWAVE_RTC_R0_LEGACY_SIGNAL = $LegacySignaling.ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_R0_SIGNAL_SCHEMA = Join-Path $evidence 'signal-schema.json'
}
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
@(
    "started_utc=$([DateTimeOffset]::UtcNow.ToString('o'))"
    "source=$revision"
    "binary_sha256=$((Get-FileHash -LiteralPath $stock).Hash)"
    "fixture_sha256=$((Get-FileHash -LiteralPath $fixture).Hash)"
    "browser_fixture_sha256=$((Get-FileHash -LiteralPath $browserProbe).Hash)"
    "chromium_sha256=$((Get-FileHash -LiteralPath $env:SYNCWAVE_RTC_R0_CHROMIUM).Hash)"
    "go=$(go.exe version)"
    "endpoint=$env:SYNCWAVE_RTC_R0_STOCK_URL"
    "command=go test -mod=readonly -count=1 -v $(Split-Path -Leaf $fixture) (pinned LiveKit module)"
) | Set-Content -LiteralPath $environment

$node = $null
$exitCode = 1
try {
    $node = Start-Process -FilePath $stock -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $evidence 'livekit.log') -RedirectStandardError (Join-Path $evidence 'livekit-errors.log')
    $ready = $false
    for ($attempt = 0; $attempt -lt 50; $attempt++) {
        if ($node.HasExited) { throw "Stock LiveKit exited with $($node.ExitCode)" }
        try {
            $reply = Invoke-WebRequest -Uri $env:SYNCWAVE_RTC_R0_STOCK_URL -NoProxy -TimeoutSec 1
            $ready = $reply.StatusCode -eq 200
        } catch {
            Start-Sleep -Milliseconds 100
        }
        if ($ready) { break }
    }
    if (!$ready) { throw 'Stock LiveKit did not become ready on its isolated listener' }
    go.exe -C $source test -mod=readonly -count=1 -v $fixture *> (Join-Path $evidence 'test.log')
    $exitCode = $LASTEXITCODE
    Get-Content -LiteralPath (Join-Path $evidence 'test.log')
} finally {
    if ($node -and !$node.HasExited) { Stop-Process -Id $node.Id }
    @("exit_code=$exitCode", "finished_utc=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
}
exit $exitCode

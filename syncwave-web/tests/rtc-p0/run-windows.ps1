param(
    [Parameter(Mandatory)][string]$EvidencePath,
    [ValidateSet('playback', 'decoder', 'windows-output')][string]$Observation = 'playback',
    [switch]$Packaged
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$output = (New-Item -ItemType Directory -Path $EvidencePath -Force).FullName
$environment = Join-Path $output 'environment.txt'
$docker = @('-d','Ubuntu-22.04','--exec','docker')
$mode = wsl.exe -d Ubuntu-22.04 --exec wslinfo --networking-mode
if ($LASTEXITCODE -ne 0 -or $mode -ne 'mirrored') { throw 'This fixture publishes WSL UDP to Windows loopback and requires mirrored networking' }
$image = 'livekit/livekit-server@sha256:d5156d09b1053fd51a11d4cb568031185813044ea6a93a19363705fa270b1b3c'
$container = "syncwave-rtc-electron-$([guid]::NewGuid().ToString('N').Substring(0,10))"
$config = (New-TemporaryFile).FullName
$key = "rtc-fixture-$([guid]::NewGuid().ToString('N'))"
$secret = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
$address = [Net.IPAddress]::Loopback
$tcp = [Net.Sockets.TcpListener]::new($address, 0)
$udp = [Net.Sockets.UdpClient]::new([Net.IPEndPoint]::new($address, 0))
try {
    $tcp.Start()
    $signal = $tcp.LocalEndpoint.Port
    $media = $udp.Client.LocalEndPoint.Port
} finally {
    $tcp.Stop()
    $udp.Dispose()
}

$started = $false
$temporaryRuntime = $null
$exitCode = 1
try {
    @"
port: $signal
bind_addresses: ["127.0.0.1"]
rtc:
  udp_port: $media
  tcp_port: 0
  node_ip: 127.0.0.1
  enable_loopback_candidate: true
  use_external_ip: false
  ips:
    includes: ["127.0.0.1/32"]
  stun_servers: []
keys:
  ${key}: "$secret"
"@ | Set-Content -LiteralPath $config -Encoding utf8
    $source = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $config.Replace('\','/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve isolated LiveKit config' }
    $lock = Join-Path $PSScriptRoot '../../../research/repos/rtc-p0-javascript/package-lock.json'
    @("started=$([DateTimeOffset]::UtcNow.ToString('o'))","image=$image","mode=$mode","signal=$signal","udp=$media","observation=$Observation","packaged_fixture=$Packaged",
        "sdk_lock_sha256=$((Get-FileHash -LiteralPath $lock).Hash)") | Set-Content -LiteralPath $environment
    wsl.exe @docker run -d --name $container --network host --mount "type=bind,src=$source,dst=/fixture.yaml,readonly" $image --config /fixture.yaml
    if ($LASTEXITCODE -ne 0) { throw 'LiveKit fixture failed to start' }
    $started = $true
    $healthy = $false
    for ($attempt = 0; $attempt -lt 25; $attempt++) {
        try {
            $probe = Invoke-WebRequest "http://127.0.0.1:${signal}/" -NoProxy -TimeoutSec 2
            if ($probe.StatusCode -eq 200) {
                $healthy = $true
                break
            }
        } catch {
            $lastProbe = $_.Exception.Message
        }
        Start-Sleep -Milliseconds 200
    }
    if (!$healthy) { throw "LiveKit fixture health check failed. $lastProbe" }
    # Electron's sandbox cannot start from this workspace's Windows ACL.
    $temporaryRuntime = [IO.Directory]::CreateTempSubdirectory('syncwave-rtc-electron-').FullName
    $runtime = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../node_modules/electron/dist')).Path
    Copy-Item -LiteralPath $runtime -Destination (Join-Path $temporaryRuntime 'dist') -Recurse
    $runtimeBinary = Join-Path $temporaryRuntime 'dist/electron.exe'
    $env:SYNCWAVE_RTC_FIXTURE_RUNTIME = $temporaryRuntime
    if ($Packaged) {
        $appRoot = Join-Path $temporaryRuntime 'dist/resources/app'
        New-Item -ItemType Directory -Path $appRoot | Out-Null
        '{"name":"syncwave-rtc-p0","version":"1.0.0","main":"electron-main.cjs"}' |
            Set-Content -LiteralPath (Join-Path $appRoot 'package.json') -Encoding utf8
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'electron-main.cjs') -Destination $appRoot
        $packagedBinary = Join-Path $temporaryRuntime 'dist/SyncwaveRtcProbe.exe'
        Move-Item -LiteralPath $runtimeBinary -Destination $packagedBinary
        $env:SYNCWAVE_RTC_ELECTRON_BINARY = $packagedBinary
        $env:SYNCWAVE_RTC_PACKAGED_APP = $appRoot
    } else {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'electron-main.cjs') -Destination $temporaryRuntime
        $env:SYNCWAVE_RTC_ELECTRON_BINARY = $runtimeBinary
        $env:SYNCWAVE_RTC_ELECTRON_MAIN = Join-Path $temporaryRuntime 'electron-main.cjs'
    }
    $env:SYNCWAVE_RTC_SIGNAL_URL = "ws://127.0.0.1:$signal"
    $env:SYNCWAVE_RTC_API_KEY = $key
    $env:SYNCWAVE_RTC_API_SECRET = $secret
    $env:SYNCWAVE_RTC_OBSERVATION_MODE = $Observation
    node (Join-Path $PSScriptRoot 'run-electron.mjs') $output 2>&1 | Tee-Object -FilePath (Join-Path $output 'electron-run.log')
    $exitCode = $LASTEXITCODE
} finally {
    @("exit_code=$exitCode","finished=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
    if ($started) {
        wsl.exe @docker logs --tail 100 $container 2>&1 | ForEach-Object {
            $fields = [string]$_ -split "`t", 5
            if ($fields.Count -ge 4) { ($fields | Select-Object -First 4) -join "`t" }
            else { '[structured detail omitted]' }
        } | Set-Content -LiteralPath (Join-Path $output 'livekit.log') -Encoding utf8
        wsl.exe @docker rm --force $container | Out-Null
    }
    Remove-Item Env:SYNCWAVE_RTC_SIGNAL_URL, Env:SYNCWAVE_RTC_API_KEY, Env:SYNCWAVE_RTC_API_SECRET, Env:SYNCWAVE_RTC_ELECTRON_BINARY, Env:SYNCWAVE_RTC_ELECTRON_MAIN, Env:SYNCWAVE_RTC_OBSERVATION_MODE, Env:SYNCWAVE_RTC_FIXTURE_RUNTIME, Env:SYNCWAVE_RTC_PACKAGED_APP -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $config
    if ($temporaryRuntime) {
        $runtimeRoot = (Resolve-Path -LiteralPath $temporaryRuntime).Path
        $expectedRoot = Join-Path ([IO.Path]::GetTempPath()) 'syncwave-rtc-electron-'
        if (!$runtimeRoot.StartsWith($expectedRoot, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Refused to remove a directory outside the isolated fixture runtime'
        }
        Remove-Item -LiteralPath $runtimeRoot -Recurse
    }
}
exit $exitCode

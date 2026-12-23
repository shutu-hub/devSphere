param([Parameter(Mandatory)][string]$BuildPath)

$ErrorActionPreference = 'Stop'
$livekit = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../research/repos/livekit')).Path
$revision = git -C $livekit rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $revision -ne '8a74bad9688b94282ffb8f511a1f6645738886d1') {
    throw 'Expected the pinned LiveKit source'
}
if (git -C $livekit status --porcelain) { throw 'Expected a clean LiveKit checkout' }
$build = (New-Item -ItemType Directory -Path $BuildPath -Force).FullName
$client = Join-Path $livekit 'test/client/client.go'
$source = Get-Content -LiteralPath $client -Raw
$import = '"net/http"'
$anchor = 'conf.SettingEngine.SetLite(false)'
foreach ($match in $import,$anchor) {
    if ([regex]::Matches($source, [regex]::Escape($match)).Count -ne 1) {
        throw 'The pinned test client overlay anchor must occur once'
    }
}
$settings = @'
conf.SettingEngine.SetLite(false)
	conf.SettingEngine.SetIncludeLoopbackCandidate(true)
	conf.SettingEngine.SetNetworkTypes([]webrtc.NetworkType{webrtc.NetworkTypeUDP4})
	conf.SettingEngine.SetIPFilter(func(ip net.IP) bool { return ip.Equal(net.IPv4(127, 0, 0, 1)) })
'@
$patched = Join-Path $build 'identity-restart-client.go'
$source.Replace($import, ('"net"' + "`n`t" + $import)).Replace($anchor, $settings) |
    Set-Content -LiteralPath $patched
gofmt.exe -w $patched
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$replace = @{
    $client = $patched
    (Join-Path $livekit 'test/syncwave_livekit_p0_test.go') = (Join-Path $PSScriptRoot 'livekit_p0_test.go')
    (Join-Path $livekit 'test/syncwave_candidate_multinode_test.go') = (Join-Path $PSScriptRoot 'candidate_multinode_test.go')
}
$overlay = Join-Path $build 'identity-restart-overlay.json'
@{Replace=$replace} | ConvertTo-Json | Set-Content -LiteralPath $overlay
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$driver = Join-Path $build 'rtc-identity-restart.exe'
go.exe -C $livekit test -mod=readonly -overlay $overlay -c -o $driver ./test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-FileHash -LiteralPath $driver,$overlay,$patched
exit 0

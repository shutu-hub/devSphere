param(
    [Parameter(Mandatory)][string]$EvidencePath,
    [switch]$ProbeLease,
    [switch]$ExportAuthorityProbe
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if ($ExportAuthorityProbe -and !$ProbeLease) { throw 'Authority probe requires the lease overlay' }
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../research/repos/livekit')).Path
$revision = '8a74bad9688b94282ffb8f511a1f6645738886d1'
$checkedOut = git -C $repo rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $checkedOut -ne $revision) { throw "Expected LiveKit $revision" }
if (git -C $repo status --porcelain) { throw 'Expected clean upstream checkout' }

$goImage = 'golang:1.27.4-alpine3.24@sha256:70bd7ddea8b6cbe5d6943cde279d6b67feb10cc924fb9100d1d8757c1575b280'
$redisImage = 'redis@sha256:ff02b58f971e7d7d156a1267e283fcbbeee91773b6aa36c49dac28ecfe28eadf'
$docker = @('-d','Ubuntu-22.04','--exec','docker')
$source = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $repo.Replace('\','/')
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve upstream checkout in WSL' }
$fixture = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $PSScriptRoot.Replace('\','/')
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve fixture directory in WSL' }

$output = (New-Item -ItemType Directory -Path $EvidencePath -Force).FullName
$mountOutput = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $output.Replace('\','/')
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve evidence directory in WSL' }
$suffix = [guid]::NewGuid().ToString('N').Substring(0,10)
$sandbox = "syncwave-rtc-p0-$suffix"
$redis = "$sandbox-redis"
$runner = "$sandbox-runner"
$build = "$sandbox-build"
$binaryVolume = "$sandbox-bin"
$binaryName = 'livekit.integration'
if ($ExportAuthorityProbe) {
    $binaryVolume = 'syncwave-rtc-identity-target-20261219'
    $binaryName = 'rtc-authority-probe'
}
$createdNetwork = $false
$createdVolume = $false
$createdRedis = $false
$exitCode = 1
$environment = Join-Path $output 'environment.txt'
$overlay = Join-Path $output 'overlay.json'
$testFilter = '^Test(ClientCouldConnect|SinglePublisher|SingleNodeTokenRevocation|MultinodePublishingUponJoining|SyncwaveP0CrossNodeRevocation|SyncwaveP0NativeContinuesMediaDuringControlOutage|SyncwaveP0TurnTLS)$'
$overlayFiles = @{ '/src/test/syncwave_p0_test.go' = '/fixture/livekit_p0_test.go' }
$temporaryDowntrack = $null
$temporaryRTCService = $null
$leaseMount = @()
if ($ProbeLease) {
    $candidateSource = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../deploy/rtc-livekit')).Path
    $linuxCandidate = wsl.exe -d Ubuntu-22.04 --exec wslpath -a $candidateSource.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve shared lease source' }
    $leaseMount = @('--mount', "type=bind,src=$linuxCandidate,dst=/candidate,readonly")
    $testFilter = '^TestSyncwaveP0LeaseStopsMediaAtEgress$'
    $temporaryDowntrack = Join-Path $output '.p0-downtrack.go'
    $downtrack = Get-Content -Raw -LiteralPath (Join-Path $repo 'pkg/sfu/downtrack.go')
    $bindWriter = 'd.writeStream = t.WriteStream()'
    if ([regex]::Matches($downtrack, [regex]::Escape($bindWriter)).Count -ne 1) { throw 'Unexpected upstream egress writer anchor' }
    $downtrack.Replace($bindWriter, 'd.writeStream = p0WrapWriter(t.WriteStream(), d.params.Receiver.TrackID(), d.params.SubID)') |
        Set-Content -LiteralPath $temporaryDowntrack -Encoding utf8
    $overlayFiles['/src/pkg/sfu/downtrack.go'] = '/evidence/.p0-downtrack.go'
    $overlayFiles['/src/pkg/sfu/syncwave_p0_egress_lease.go'] = '/fixture/egress_lease_probe.go'
    $overlayFiles['/src/pkg/sfu/syncwave_p0_lease_authority.go'] = '/candidate/lease_authority.go'
    $overlayFiles['/src/pkg/sfu/syncwave_p0_lease_state.go'] = '/candidate/lease_state.go'
    $overlayFiles['/src/pkg/sfu/syncwave_protected_media.go'] = '/candidate/protected_media.go'
    $overlayFiles['/src/pkg/sfu/syncwave_protected_publications.go'] = '/candidate/protected_publications.go'
    $overlayFiles['/src/pkg/sfu/syncwave_protected_publications_test.go'] = '/fixture/protected_publications_test.go'
    $overlayFiles['/src/pkg/sfu/syncwave_p0_lease_authority_test.go'] = '/fixture/egress_lease_authority_test.go'
    $overlayFiles['/src/test/syncwave_p0_egress_lease_test.go'] = '/fixture/egress_lease_probe_test.go'
    $overlayFiles['/src/test/syncwave_p0_admission_revocation_test.go'] = '/fixture/admission_revocation_test.go'
    $overlayFiles['/src/test/syncwave_p0_candidate_multinode_test.go'] = '/fixture/candidate_multinode_test.go'
    $overlayFiles['/src/test/syncwave_publish_quota_test.go'] = '/fixture/publish_quota_test.go'
    $overlayFiles['/src/test/client/syncwave_unpublish_fixture.go'] = '/fixture/unpublish_client_probe.go'
    $rtcSource = Get-Content -LiteralPath (Join-Path $repo 'pkg/service/rtcservice.go') -Raw
    $rtcAnchor = "`t// Clients send connect parameters in the URL; WebSocket upgrades carry no"
    if ([regex]::Matches($rtcSource, [regex]::Escape($rtcAnchor)).Count -ne 1) { throw 'Expected unique protected RTC admission anchor' }
    $rtcGuard = @'
	if code, err := p0AuthorizeRTC(r.Context(), GetGrants(r.Context())); err != nil {
		return "", routing.ParticipantInit{}, code, err
	}
'@
    $temporaryRTCService = Join-Path $output '.p0-rtcservice.go'
    $rtcSource.Replace($rtcAnchor, "$rtcGuard`n`n$rtcAnchor") |
        Set-Content -LiteralPath $temporaryRTCService -Encoding utf8
    $overlayFiles['/src/pkg/service/rtcservice.go'] = '/evidence/.p0-rtcservice.go'
    $overlayFiles['/src/pkg/service/syncwave_p0_rtc_admission.go'] = '/fixture/rtc_admission_probe.go'
}
@{ Replace = $overlayFiles } | ConvertTo-Json | Set-Content -LiteralPath $overlay -Encoding utf8
$cache = @('--mount','type=volume,src=syncwave-rtc-go-mod-20261219,dst=/go/pkg/mod',
    '--mount','type=volume,src=syncwave-rtc-go-build-20261219,dst=/root/.cache/go-build')
@("started=$([DateTimeOffset]::UtcNow.ToString('o'))","upstream=$revision","go_image=$goImage",
    "redis_image=$redisImage","network=$sandbox (internal; no published ports)",
    "fixture_sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'livekit_p0_test.go')).Hash)",
    "build=CGO_ENABLED=0 go test -overlay=/evidence/overlay.json -c -o /binout/$binaryName ./test",
    "tests=$testFilter","lease_probe=$ProbeLease") | Set-Content -LiteralPath $environment -Encoding utf8
try {
    if ($ProbeLease) {
        wsl.exe @docker run --rm --network none -e GOPROXY=off --mount "type=bind,src=$source,dst=/src,readonly" --mount "type=bind,src=$fixture,dst=/fixture,readonly" --mount "type=bind,src=$mountOutput,dst=/evidence,readonly" @leaseMount @cache -w /src $goImage go test '-overlay=/evidence/overlay.json' -count=1 -v ./pkg/sfu -run '^Test(P0(Authority|Lease)|SyncwavePublication)' *> (Join-Path $output 'authority-unit.log')
        $unitExit = $LASTEXITCODE
        "authority_unit_exit=$unitExit" | Add-Content -LiteralPath $environment
        if ($unitExit -ne 0) {
            Get-Content -LiteralPath (Join-Path $output 'authority-unit.log') -Tail 22
            throw 'Media authority unit verification failed'
        }
    }
    if (!$ExportAuthorityProbe) {
        wsl.exe @docker volume create $binaryVolume
        if ($LASTEXITCODE -ne 0) { throw 'Could not create binary volume' }
        $createdVolume = $true
    }
    wsl.exe @docker run --rm --name $build --network none -e GOPROXY=off -e CGO_ENABLED=0 --mount "type=bind,src=$source,dst=/src,readonly" --mount "type=bind,src=$fixture,dst=/fixture,readonly" --mount "type=bind,src=$mountOutput,dst=/evidence,readonly" --mount "type=volume,src=$binaryVolume,dst=/binout" @leaseMount @cache -w /src $goImage go test '-overlay=/evidence/overlay.json' -c -o "/binout/$binaryName" ./test *> (Join-Path $output 'build.log')
    $buildExit = $LASTEXITCODE
    "build_exit=$buildExit" | Add-Content -LiteralPath $environment
    if ($buildExit -ne 0) {
        Get-Content -LiteralPath (Join-Path $output 'build.log') -Tail 25
        throw 'Fixture compilation failed'
    }
    if ($ExportAuthorityProbe) {
        $exitCode = 0
        exit 0
    }
    wsl.exe @docker network create --internal $sandbox
    if ($LASTEXITCODE -ne 0) { throw 'Could not create isolated network' }
    $createdNetwork = $true
    wsl.exe @docker run -d --name $redis --network $sandbox --network-alias turn.syncwave.test $redisImage redis-server --appendonly no
    if ($LASTEXITCODE -ne 0) { throw 'Could not start isolated Redis' }
    $createdRedis = $true

    $healthy = $false
    for ($attempt = 0; $attempt -lt 20; $attempt++) {
        $ping = wsl.exe @docker exec $redis redis-cli ping
        if ($LASTEXITCODE -eq 0 -and $ping -eq 'PONG') {
            $healthy = $true
            break
        }
        Start-Sleep -Milliseconds 250
    }
    if (!$healthy) { throw 'Isolated Redis did not become ready' }

    wsl.exe @docker run --rm --name $runner --network "container:$redis" -e SYNCWAVE_RTC_P0_ISOLATED=true --mount "type=volume,src=$binaryVolume,dst=/binout,readonly" --mount "type=bind,src=$source,dst=/src,readonly" -w /src/test $goImage go tool test2json -t /binout/livekit.integration '-test.v=test2json' '-test.count=1' '-test.timeout=145s' "-test.run=$testFilter" 2>&1 | ForEach-Object {
        $line = [string]$_
        $event = $line | ConvertFrom-Json -ErrorAction SilentlyContinue
        if ($event.Action -eq 'output') {
            if ($event.Output -match 'a=ice-(pwd|ufrag):|turn_credential|access_token=ey') {
                $event.Output = '[media signaling detail omitted]'
                $line = $event | ConvertTo-Json -Compress
            } elseif ($event.Output -match '^\d{4}-\d{2}-\d{2}T') {
                $event.Output = (($event.Output -split "`t", 5) | Select-Object -First 4) -join "`t"
                $line = $event | ConvertTo-Json -Compress
            }
        }
        $line = $line -replace '(?i)(?:eyJ[A-Za-z0-9_-]{12,}\.){2}[A-Za-z0-9_-]+', '[jwt]'
        $line = $line -replace '(?i)([?&](?:access_token|token)=)[^&\s"]+', '$1[redacted]'
        $line -replace '(?<!\d)(?:\d{1,3}\.){3}\d{1,3}(?!\d)', '[address]'
    } | Set-Content -LiteralPath (Join-Path $output 'integration.jsonl') -Encoding utf8
    $exitCode = $LASTEXITCODE
    rg '"Action":"(fail|skip)"|TURN/TLS bidirectional|Unpatched SFU still received media|P0 egress leases' (Join-Path $output 'integration.jsonl') | Select-Object -Last 22
} finally {
    @("exit_code=$exitCode","finished=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
    if ($createdRedis) { wsl.exe @docker rm --force $redis | Out-Null }
    if ($createdNetwork) { wsl.exe @docker network rm $sandbox | Out-Null }
    if ($createdVolume) { wsl.exe @docker volume rm $binaryVolume | Out-Null }
    if ($temporaryDowntrack) { Remove-Item -LiteralPath $temporaryDowntrack }
    if ($temporaryRTCService) { Remove-Item -LiteralPath $temporaryRTCService }
}
exit $exitCode

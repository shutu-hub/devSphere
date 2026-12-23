param(
  [Parameter(Mandatory)][string]$BuildPath,
  [switch]$DrainFilteredRtp
)

$ErrorActionPreference = 'Stop'
$repository = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../research/repos/livekit')).Path
$upstream = '8a74bad9688b94282ffb8f511a1f6645738886d1'
$actual = git -C $repository rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $actual -ne $upstream) { throw 'Expected the pinned LiveKit source' }
if (git -C $repository status --porcelain) { throw 'Expected a clean LiveKit checkout' }
$build = (New-Item -ItemType Directory -Path $BuildPath -Force).FullName
$overlay = Join-Path $build 'overlay.json'
$driver = Join-Path $build 'rtc-capacity-worker.exe'
$log = Join-Path $build 'build.log'
$environment = Join-Path $build 'environment.txt'
$replace = [ordered]@{}
$files = @('livekit_p0_test.go','candidate_multinode_test.go','publish_quota_test.go','full_room_media_test.go',
    'capacity_runtime_metrics.go','soak_room_control.go','soak_room_control_test.go')
foreach ($name in $files) {
  $replace[(Join-Path $repository "test/syncwave_$name")] = (Join-Path $PSScriptRoot $name)
}
$replace[(Join-Path $repository 'test/client/syncwave_unpublish_fixture.go')] = Join-Path $PSScriptRoot 'unpublish_client_probe.go'
if ($DrainFilteredRtp) {
  $client = Join-Path $repository 'test/client/client.go'
  $clientSource = Get-Content -LiteralPath $client -Raw
  $startOfReadLoop = '(?m)^\tnumBytes := 0(?=\r?$)'
  if ([regex]::Matches($clientSource, $startOfReadLoop).Count -ne 1) { throw 'Expected the pinned subscriber read loop' }
  $drain = @'
	// The filtered ingress writer counts the authenticated packets for this capacity run.
	// Drain the same receive buffer without decoding and storing each RTP packet a second time.
	if c.subscriberRTPFilter != nil {
		buffer := make([]byte, 2048)
		received := false
		for {
			size, _, err := track.Read(buffer)
			if c.ctx.Err() != nil || rtc.IsEOF(err) {
				return
			}
			if err != nil {
				logger.Warnw("error draining filtered RTP", err)
				continue
			}
			if !received && size > 0 {
				// Keep the existing readiness check on the actual track read.
				c.lock.Lock()
				c.bytesReceived[publisherID] += uint64(size)
				c.lock.Unlock()
				received = true
			}
		}
	}

'@
  $updated = [regex]::Replace($clientSource, $startOfReadLoop, [System.Text.RegularExpressions.MatchEvaluator]{
    param($match)
    $drain + [Environment]::NewLine + $match.Value
  })
  $clientOverlay = Join-Path $build 'capacity-client.go'
  Set-Content -LiteralPath $clientOverlay -Value $updated -Encoding utf8 -NoNewline
  $replace[$client] = $clientOverlay
}
@{ Replace = $replace } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $overlay
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$env:CGO_ENABLED = '0'
$env:GOOS = 'windows'
$env:GOARCH = 'amd64'
@("upstream=$upstream", "go=$(go.exe version)", "drain_filtered_rtp=$DrainFilteredRtp", "command=go test -mod=readonly -overlay=$overlay -c -o $driver ./test",
  "started_utc=$([DateTimeOffset]::UtcNow.ToString('o'))") | Set-Content -LiteralPath $environment
foreach ($item in $replace.Values) {
  "$(Split-Path -Leaf $item) sha256=$((Get-FileHash -LiteralPath $item).Hash)" | Add-Content -LiteralPath $environment
}
go.exe -C $repository test -mod=readonly -overlay $overlay -c -o $driver ./test *> $log
$result = $LASTEXITCODE
if ($result -eq 0) {
  "binary_sha256=$((Get-FileHash -LiteralPath $driver).Hash)" | Add-Content -LiteralPath $environment
} else {
  Get-Content -LiteralPath $log -Tail 40
}
@("exit_code=$result", "finished_utc=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
exit $result

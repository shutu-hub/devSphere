param(
    [Parameter(Mandatory)][string]$TestLog,
    [Parameter(Mandatory)][string]$ResultPath,
    [switch]$PartitionFirst
)

$ErrorActionPreference = 'Stop'
$packets = @{}
$scopes = @{}
$cutoffs = @{}
$ports = [Collections.Generic.HashSet[int]]::new()
$readyPorts = [Collections.Generic.HashSet[int]]::new()
$markers = [Collections.Generic.HashSet[string]]::new()
foreach ($line in Get-Content -LiteralPath $TestLog) {
    if ($line -match '^SYNCWAVE_GO_RTP_EGRESS_LIMIT ') {
        throw 'Node egress trace exceeded its bound'
    }
    if ($line -match '^SYNCWAVE_GO_RTP_EGRESS_READY port=(\d+)$') {
        [void]$readyPorts.Add([int]$Matches[1])
    } elseif ($line -match '^SYNCWAVE_GO_RTP_EGRESS at_us=(\d+) port=(\d+) ssrc=(\d+) pt=(\d+)$') {
        $id = [long]$Matches[3]
        if (!$packets.ContainsKey($id)) {
            $packets[$id] = [Collections.Generic.List[object]]::new()
        }
        $packets[$id].Add(@{ At = [long]$Matches[1]; Port = [int]$Matches[2]; Pt = [int]$Matches[4] })
    } elseif ($line -match '^R1_V1_GO_EGRESS_SCOPE (\{.*\})$') {
        $scope = $Matches[1] | ConvertFrom-Json
        if ($scopes.ContainsKey($scope.phase)) { throw "Duplicate scope $($scope.phase)" }
        $scopes[$scope.phase] = $scope
    } elseif ($line -match '^R1_V1_SHARE_RECEIVER_CUTOFF (\{.*\})$') {
        $cutoff = $Matches[1] | ConvertFrom-Json
        $cutoffs[$cutoff.label] = $cutoff
    } elseif ($line -match '^R1_V1_JOIN_(REVOKED|ISOLATED) mediaStopped=true ') {
        [void]$markers.Add($Matches[1])
    }
}

$phases = if ($PartitionFirst) { @('partition') } else { @('logout','partition') }
$result = foreach ($phase in $phases) {
    $scope = $scopes[$phase]
    $allMedia = $phase -eq 'logout' -or $PartitionFirst
    $count = if ($allMedia) { 2 } else { 1 }
    if (!$scope -or $scope.startedAt -le 0 -or $scope.receivers.Count -ne $count) {
        throw "The $phase phase is missing actual receiver scope"
    }
    $label = if ($phase -eq 'logout') { 'Go logout' } else { 'Go authority partition' }
    $marker = if ($phase -eq 'logout') { 'REVOKED' } else { 'ISOLATED' }
    $cutoff = $cutoffs[$label]
    if (!$cutoff.stopped -or $cutoff.beforeMs -gt 3000 -or $cutoff.afterMs -lt 3850 -or !$markers.Contains($marker)) {
        throw "The $phase observation did not run through its cutoff"
    }
    $startedUs = [long]$scope.startedAt * 1000
    $required = if ($allMedia) { @('camera','screen','opus') } else { @('opus') }
    $tracks = [Collections.Generic.List[object]]::new()
    $seen = [Collections.Generic.HashSet[long]]::new()
    foreach ($receiver in $scope.receivers) {
        $ids = [ordered]@{}
        foreach ($kind in $required) {
            if (@($receiver.$kind).Count -ne 1 -or [long]$receiver.$kind[0] -le 0) {
                throw "The $phase phase is missing an active $kind SSRC"
            }
            $ids[$kind] = [long]$receiver.$kind[0]
        }
        foreach ($kind in 'cameraRtx','screenRtx') {
            if ($receiver.$kind) { $ids[$kind] = [long]$receiver.$kind }
        }
        foreach ($entry in $ids.GetEnumerator()) {
            $packetsForTrack = @($packets[$entry.Value] | Where-Object { $null -ne $_ })
            $repair = $entry.Key.EndsWith('Rtx')
            if (!$seen.Add($entry.Value)) { throw 'Receiver routes do not have distinct SSRCs' }
            if (!$packetsForTrack.Count -and !$repair) { throw "No actual UDP writes for $($entry.Key) $($entry.Value)" }
            $before = @($packetsForTrack | Where-Object At -lt $startedUs)
            if ($packetsForTrack.Count -and !$before.Count) {
                throw "No pre-fault media for $phase/$($entry.Key) $($entry.Value)"
            }
            $recent = @($before | Where-Object At -ge ($startedUs - 5000000)).Count
            if (!$repair -and $recent -eq 0) { throw "No recent pre-fault UDP writes for $phase/$($entry.Key)" }
            $last = $null
            if ($packetsForTrack.Count) {
                foreach ($packet in $packetsForTrack) { [void]$ports.Add($packet.Port) }
                $last = ($packetsForTrack.At | Measure-Object -Maximum).Maximum
                # UnixMicro records the start of the final microsecond, so include that microsecond in the bound.
                if ($last + 1 -gt $startedUs + 3000000) {
                    throw "$phase/$($entry.Key) $($entry.Value) was sent beyond the three-second cutoff"
                }
            }
            $tracks.Add([pscustomobject]@{
                kind = $entry.Key
                ssrc = $entry.Value
                payloadTypes = @($packetsForTrack.Pt | Sort-Object -Unique)
                packets = $packetsForTrack.Count
                packetsInLastFiveSecondsBeforeFault = $recent
                lastWriteUs = $last
                upperMs = if ($null -ne $last) { [math]::Ceiling(($last + 1 - $startedUs) / 1000) } else { $null }
            })
        }
    }
    [pscustomobject]@{
        phase = $phase
        startedAt = $scope.startedAt
        observedUntilMs = $cutoff.afterMs
        upperMs = ($tracks | Where-Object { $null -ne $_.upperMs } | Measure-Object upperMs -Maximum).Maximum
        tracks = $tracks.ToArray()
    }
}
$port = $ports | Select-Object -First 1
if ($ports.Count -ne 1 -or !$readyPorts.Contains($port)) {
    throw 'The scoped media writes must belong to the same observed Go UDP mux'
}
[pscustomobject]@{
    udpPort = $port
    clockResolutionUs = 1
    phases = @($result)
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ResultPath

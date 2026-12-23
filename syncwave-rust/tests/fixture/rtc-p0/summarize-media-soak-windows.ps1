param([Parameter(Mandatory)][string]$EvidencePath)

$ErrorActionPreference = 'Stop'
$directory = (Resolve-Path -LiteralPath $EvidencePath).Path
$envFile = Join-Path $directory 'environment.txt'
$settings = @{}
foreach ($line in Get-Content -LiteralPath $envFile) {
  if ($line -match '^([a-z_]+)=(\S+)$') { $settings[$Matches[1]] = $Matches[2] }
}
$seconds = [int]$settings.media_load_seconds
$period = [int]$settings.media_soak_sample_seconds
$workers = [int]$settings.media_load_workers
$rounds = [int]$settings.media_churn_rounds
$mix = @($settings.media_load_mix -split ',' | ForEach-Object { [int]$_ })
if ($period -le 0 -or $seconds -le 0 -or $seconds % $period -ne 0 -or $workers -le 0 -or $rounds -le 0 -or
    $mix.Count -ne 3 -or ($mix | Where-Object { $_ -le 0 })) {
  throw 'Evidence does not contain a valid mixed run and exact sample period'
}
$rooms = ($mix | Measure-Object -Sum).Sum
$intervals = $seconds / $period

function Test-SoakMediaWindow($sample, [int]$room, [int[]]$mix, [int]$period) {
  $isGroup = $room -ge $mix[0] + $mix[1]
  $seats = if ($isGroup) { 16 } else { 2 }
  $cameras = if ($isGroup) { 8 } elseif ($room -ge $mix[0]) { 2 } else { 0 }
  $sources = @{ voice = $seats; camera = $cameras; screen = [int]$isGroup }
  $valid = $sample.passed -and $sample.route_matched -and !$sample.graph_changed -and
    $sample.source_write_errors -eq 0 -and $sample.seats -eq $seats -and $sample.cameras -eq $cameras -and
    [bool]$sample.screen -eq $isGroup -and $sample.late_ms -lt $period * 1000
  foreach ($kind in 'voice','camera','screen') {
    $metric = $sample.media.$kind
    $valid = $valid -and $null -ne $metric -and $metric.sources -eq $sources[$kind] -and
      $metric.subscriptions -eq $sources[$kind] * ($seats - 1) -and
      $metric.receive_deficits -eq 0 -and $metric.source_deficits -eq 0
  }
  $valid
}

$byRoom = @{}
$files = @(Get-ChildItem -LiteralPath $directory -Filter 'soak-cycle-*-worker-*.jsonl' -File)
foreach ($file in $files) {
  if ($file.Name -notmatch '^soak-cycle-(\d+)-worker-(\d+)\.jsonl$') { throw "Invalid worker ledger name $($file.Name)" }
  $cycle = [int]$Matches[1]
  $worker = [int]$Matches[2]
  if ($cycle -lt 1 -or $cycle -gt $rounds -or $worker -ge $workers) { throw "Unplanned worker ledger $($file.Name)" }
  foreach ($line in [IO.File]::ReadLines($file.FullName)) {
    $sample = $line | ConvertFrom-Json
    $room = [int]$sample.room
    if ($room -lt 0 -or $room -ge $rooms -or $room % $workers -ne $worker) { throw "Unplanned room $room in $($file.Name)" }
    $key = "$cycle/$room"
    if (!$byRoom.ContainsKey($key)) {
      $byRoom[$key] = @{ seen = 0; lastElapsedMs = 0; first = [DateTimeOffset]$sample.started_utc; last = $null; lastWall = $null; invalid = 0; maxLateMs = 0 }
    }
    $r = $byRoom[$key]
    $r.seen++
    if ($sample.index -ne $r.seen -or $sample.index -gt $intervals -or $sample.period_seconds -ne $period -or
        [DateTimeOffset]$sample.started_utc -ne $r.first -or $sample.elapsed_ms -lt $r.lastElapsedMs -or
        $sample.elapsed_ms -ne ($sample.index * $period * 1000 + $sample.late_ms) -or
        ($sample.elapsed_ms - $r.lastElapsedMs - $sample.interval_ms) -gt 1 -or
        ($sample.elapsed_ms - $r.lastElapsedMs - $sample.interval_ms) -lt -1) {
      throw "Missing, duplicate or inconsistent temporal sample for room $key at index $($sample.index)"
    }
    $wallEnd = [DateTimeOffset]$sample.utc
    $r.lastWall = $wallEnd
    $monotonicEnd = $r.first.AddMilliseconds([long]$sample.elapsed_ms)
    $r.last = if ($wallEnd -lt $monotonicEnd) { $wallEnd } else { $monotonicEnd }
    $r.lastElapsedMs = [long]$sample.elapsed_ms
    $r.maxLateMs = [Math]::Max($r.maxLateMs, [long]$sample.late_ms)
    if (!(Test-SoakMediaWindow $sample $room $mix $period)) { $r.invalid++ }
  }
}

$results = @(for ($cycle = 1; $cycle -le $rounds; $cycle++) {
  $series = @(0..($rooms-1) | ForEach-Object { $byRoom["$cycle/$_"] } | Where-Object { $_ })
  $lastStart = $series | ForEach-Object { $_.first } | Sort-Object -Descending | Select-Object -First 1
  $firstEnd = $series | ForEach-Object { $_.last } | Sort-Object | Select-Object -First 1
  $overlap = if ($lastStart -and $firstEnd) { [Math]::Max(0.0, ($firstEnd - $lastStart).TotalSeconds) } else { 0 }
  $observed = ($series | ForEach-Object { $_.seen } | Measure-Object -Sum).Sum
  $invalid = ($series | ForEach-Object { $_.invalid } | Measure-Object -Sum).Sum
  $complete = $series.Count -eq $rooms -and $observed -eq $rooms * $intervals
  [ordered]@{
    cycle = $cycle; expectedRooms = $rooms; observedRooms = $series.Count; expectedWindows = $rooms * $intervals;
    observedWindows = 0 + $observed; invalidWindows = 0 + $invalid;
    startUtc = $lastStart; endUtc = $firstEnd; overlapSeconds = $overlap; overlapping24Hours = $overlap -ge 86400;
    maxLateMs = ($series | ForEach-Object { $_.maxLateMs } | Measure-Object -Maximum).Maximum;
    complete = $complete; allWindowsValid = $complete -and $invalid -eq 0;
  }
})

$meters = @{}
$resourcePath = Join-Path $directory 'media-resources.jsonl'
if (Test-Path -LiteralPath $resourcePath -PathType Leaf) {
  foreach ($line in [IO.File]::ReadLines($resourcePath)) {
    $sample = $line | ConvertFrom-Json
    if ($sample.role -notin 'sfu_a','sfu_b' -or $sample.cycle -lt 1 -or $sample.cycle -gt $rounds) { continue }
    $window = $results[$sample.cycle - 1]
    if (!$window.startUtc -or !$window.endUtc -or $window.overlapSeconds -le 0) { continue }
    $stamp = [DateTimeOffset]$sample.utc
    $key = "$($sample.cycle)/$($sample.role)/$($sample.pid)"
    if (!$meters.ContainsKey($key)) {
      $meters[$key] = @{ cycle = $sample.cycle; role = $sample.role; pid = $sample.pid;
        count = 0; sumX = 0.0; sumXX = 0.0; sumY = 0.0; sumXY = 0.0;
        first = $null; last = $null; before = $null; recovered = $null; peakMb = 0.0; peakHandles = 0 }
    }
    $m = $meters[$key]
    $y = $sample.rss_bytes / 1MB
    if ($stamp -lt $window.startUtc) { $m.before = $y; continue }
    if ($stamp -gt $window.endUtc) { $m.recovered = $y; continue }
    if (!$m.first) { $m.first = $sample }
    $m.last = $sample
    $x = ($stamp - $window.startUtc).TotalHours
    $m.count++
    $m.sumX += $x
    $m.sumXX += $x * $x
    $m.sumY += $y
    $m.sumXY += $x * $y
    $m.peakMb = [Math]::Max($m.peakMb, $y)
    $m.peakHandles = [Math]::Max($m.peakHandles, [int]$sample.handles)
  }
}
$resources = @(foreach ($m in ($meters.Values | Sort-Object cycle, role, pid)) {
  $denominator = $m.count * $m.sumXX - $m.sumX * $m.sumX
  $cpuElapsed = if ($m.count -ge 2) {
    ([DateTimeOffset]$m.last.utc - [DateTimeOffset]$m.first.utc).TotalSeconds
  } else { 0 }
  [ordered]@{
    cycle = $m.cycle; role = $m.role; pid = $m.pid; samplesInWindow = $m.count;
    beforeRssMiB = $m.before; peakRssMiB = if ($m.count) { $m.peakMb } else { $null };
    afterRssMiB = $m.recovered; peakHandles = if ($m.count) { $m.peakHandles } else { $null };
    rssMiBPerHour = if ($denominator -gt 0) { ($m.count * $m.sumXY - $m.sumX * $m.sumY) / $denominator } else { $null };
    averageCpuCores = if ($cpuElapsed -gt 0) { ($m.last.cpu_seconds - $m.first.cpu_seconds) / $cpuElapsed } else { $null };
  }
})
$retirement = $null
$handoff = $null
if ($settings.ContainsKey('media_soak_retire_room')) {
  $room = [int]$settings.media_soak_retire_room
  $windows = [int]$settings.media_soak_retire_after_windows
  if ($room -lt 0 -or $room -ge $rooms -or $windows -le 0 -or $windows -ge $intervals) {
    throw 'Invalid retirement scope in environment evidence'
  }
  $log = Join-Path $directory 'test.log'
  $lines = if (Test-Path -LiteralPath $log -PathType Leaf) { @(Get-Content -LiteralPath $log) } else { @() }
  $markers = @(foreach ($line in $lines) {
    if ($line -match '^SYNCWAVE_RTC_SOAK_RETIRED (\{.*\})$') { $Matches[1] | ConvertFrom-Json }
  })
  $handoffPlanned = $settings.media_soak_replace_room -eq 'true'
  $checks = @(for ($cycle = 1; $cycle -le $rounds; $cycle++) {
    $sample = $byRoom["$cycle/$room"]
    $marker = if ($markers.Count -ge $cycle) { $markers[$cycle - 1] } else { $null }
    $other = @(0..($rooms-1) | Where-Object {$_ -ne $room} | ForEach-Object { $byRoom["$cycle/$_"] } | Where-Object { $_ })
    $othersComplete = $other.Count -eq $rooms - 1 -and @($other | Where-Object { $_.seen -ne $intervals -or $_.invalid -ne 0 }).Count -eq 0
    $expectedSeats = if ($room -ge $mix[0] + $mix[1]) { 16 } else { 2 }
    $plannedWindows = if ($handoffPlanned) { $marker.windows } else { $windows }
    $valid = $sample -and $marker -and $othersComplete -and $sample.seen -eq $plannedWindows -and
      $sample.invalid -eq 0 -and $plannedWindows -ge $windows -and $plannedWindows -lt $intervals -and
      $marker.room -eq $room -and $marker.windows -eq $plannedWindows -and $marker.failing_windows -eq 0 -and
      $marker.seats -eq $expectedSeats -and $marker.leave_acks -eq $expectedSeats -and
      [DateTimeOffset]$marker.observed_until_utc -eq $sample.lastWall -and
      [DateTimeOffset]$marker.closed_at_utc -ge $sample.lastWall
    [ordered]@{ cycle = $cycle; observed = $null -ne $marker; passed = [bool]$valid; otherRoomsCompleted = $othersComplete; media = $marker }
  })
  $retirement = [ordered]@{
    status = if ($markers.Count -eq 0 -and !$settings.ContainsKey('exit_code')) { 'blocked' } elseif ($settings.exit_code -eq '0' -and
      $markers.Count -eq $rounds -and !($checks | Where-Object { !$_.passed })) { 'passed' } else { 'failed' };
    scope = 'Selected room media retirement; replacement overlap and periodic rotations are separate evidence.';
    room = $room; retireAfterWindows = $windows; checks = $checks;
  }
  if ($handoffPlanned) {
    $events = @(foreach ($line in $lines) {
      if ($line -match '^SYNCWAVE_RTC_SOAK_HANDOFF (\{.*\})$') { $Matches[1] | ConvertFrom-Json }
    })
    $handoffChecks = @(for ($cycle = 1; $cycle -le $rounds; $cycle++) {
      $case = @($events | Where-Object cycle -eq $cycle)
      $file = Join-Path $directory "soak-handoff-replacement-$cycle.jsonl"
      $samples = @(if (Test-Path -LiteralPath $file -PathType Leaf) {
        [IO.File]::ReadLines($file) | ForEach-Object { ConvertFrom-Json $_ }
      })
      $expectedCount = $intervals - $windows
      $rowsValid = $samples.Count -eq $expectedCount
      $previous = 0
      for ($i = 0; $i -lt $samples.Count; $i++) {
        $sample = $samples[$i]
        $rowsValid = $rowsValid -and $sample.room -eq $room -and $sample.index -eq ($i + 1) -and
          [DateTimeOffset]$sample.started_utc -eq [DateTimeOffset]$samples[0].started_utc -and
          $sample.period_seconds -eq $period -and $sample.elapsed_ms -eq ($sample.index * $period * 1000 + $sample.late_ms) -and
          [Math]::Abs(($sample.elapsed_ms - $previous) - $sample.interval_ms) -le 1 -and
          (Test-SoakMediaWindow $sample $room $mix $period)
        $previous = $sample.elapsed_ms
      }
      $old = $checks[$cycle - 1]
      $otherEnd = 0..($rooms-1) | Where-Object { $_ -ne $room } | ForEach-Object { $byRoom["$cycle/$_"].last } | Sort-Object | Select-Object -First 1
      $linked = $case.Count -eq 1 -and $case[0].room -eq $room -and $case[0].old_call -ne $case[0].replacement_call -and
        $case[0].old_ended -and $lines -contains "rtc_soak_handoff_replacement_end cycle=$cycle call=$($case[0].replacement_call) media_ok=true ended=true"
      $overlap = $rowsValid -and $old.passed -and $linked -and
        [DateTimeOffset]$case[0].replacement_verified_at -eq [DateTimeOffset]$samples[0].utc -and
        [DateTimeOffset]$case[0].old_observed_until -eq [DateTimeOffset]$old.media.observed_until_utc -and
        [DateTimeOffset]$samples[0].utc -le [DateTimeOffset]$old.media.observed_until_utc -and
        $otherEnd -and [DateTimeOffset]$samples[-1].utc -ge $otherEnd
      [ordered]@{ cycle = $cycle; observedReplacementWindows = $samples.Count; expectedReplacementWindows = $expectedCount;
        overlapVerified = [bool]$overlap; authorityCleanupVerified = [bool]$linked }
    })
    $handoff = [ordered]@{
      status = if (!$settings.ContainsKey('exit_code')) { 'blocked' } elseif ($settings.exit_code -eq '0' -and
        $events.Count -eq $rounds -and !($handoffChecks | Where-Object { !$_.overlapVerified })) { 'passed' } else { 'failed' };
      scope = 'A same-profile replacement for the selected slot; periodic repetition and network switches remain separate.';
      checks = $handoffChecks;
    }
  }
}
[ordered]@{
  status = if ($results | Where-Object { $_.invalidWindows -gt 0 }) { 'failed' } elseif ($results | Where-Object { !$_.complete }) { 'blocked' } else { 'passed' };
  scope = 'Steady media and observed window coverage. Network switches, room rotation and independent acceptance need their own evidence.';
  durationRequestedSeconds = $seconds; periodSeconds = $period; cycles = $results; resources = $resources; retirement = $retirement; handoff = $handoff;
} | ConvertTo-Json -Depth 6 | Tee-Object -FilePath (Join-Path $directory 'soak-window-summary.json')

param([Parameter(Mandatory)][string]$EvidencePath)

$ErrorActionPreference = 'Stop'
$directory = (Resolve-Path -LiteralPath $EvidencePath).Path
$rows = @(Get-Content -LiteralPath (Join-Path $directory 'latency-trials.jsonl') | ForEach-Object { ConvertFrom-Json $_ })
$campaign = @($rows | Where-Object event -eq 'campaign-start')
if ($campaign.Count -ne 1) { throw 'Expected exactly one issued campaign' }
$networkProfile = $campaign[0].networkProfile ?? 'weak-turn-udp'
if ($networkProfile -notin @('healthy-direct-udp','weak-turn-udp')) { throw "Unknown latency network profile: $networkProfile" }
$layout = $campaign[0].layout ?? 'alternating_audio_video'
if ($layout -notin @('alternating_audio_video','video_only')) { throw "Unknown latency trial layout: $layout" }
$kinds = if ($layout -eq 'video_only') { @('video') } else { @('audio','video') }
$planned = $kinds.Count * $campaign[0].trialsPerKind
$healthyDirect = $networkProfile -eq 'healthy-direct-udp'
$requiredSuccessRate = if ($healthyDirect) { 0.999 } else { 0.99 }
$starts = @($rows | Where-Object event -eq 'attempt-start')
$trialById = @{}
foreach ($trial in ($rows | Where-Object event -eq 'trial')) {
  if ($trialById.ContainsKey($trial.trial)) { throw "Duplicate browser trial $($trial.trial)" }
  $trialById[$trial.trial] = $trial
}
$authorityById = @{}
$ledger = Join-Path $directory 'latency-authority.jsonl'
if (Test-Path -LiteralPath $ledger -PathType Leaf) {
  foreach ($entry in (Get-Content -LiteralPath $ledger | ForEach-Object { ConvertFrom-Json $_ })) {
    if ($authorityById.ContainsKey($entry.trial)) { throw "Duplicate authority trial $($entry.trial)" }
    $authorityById[$entry.trial] = $entry
  }
}
$seen = @{}
foreach ($attempt in $starts) {
  $expectedKind = @($kinds)[($attempt.trial - 1) % $kinds.Count]
  if ($seen.ContainsKey($attempt.trial) -or $attempt.trial -ne $seen.Count + 1 -or
      $attempt.trial -gt $planned -or $attempt.mediaKind -ne $expectedKind) {
    throw "Unexpected attempt number or media kind: $($attempt.trial)"
  }
  $seen[$attempt.trial] = $true
}
foreach ($trial in @($trialById.Values) + @($authorityById.Values)) {
  if (!$seen.ContainsKey($trial.trial)) { throw "Terminal record without an issued attempt: $($trial.trial)" }
}

function Get-Percentiles([int]$Denominator, [double[]]$Values) {
  $samples = @($Values | Sort-Object)
  $percentiles = [ordered]@{}
  foreach ($p in 50,95,99) {
    $rank = [int][Math]::Ceiling($Denominator * $p / 100.0)
    $percentiles["p${p}Ms"] = if ($rank -gt 0 -and $rank -le $samples.Count) { $samples[$rank-1] } else { $null }
  }
  [ordered]@{ denominator = $Denominator; measurable = $samples.Count; censored = $Denominator - $samples.Count; quantiles = $percentiles }
}

$results = @(foreach ($kind in $kinds) {
  $issued = @($starts | Where-Object mediaKind -eq $kind)
  $pending = @($issued | Where-Object { !$trialById.ContainsKey($_.trial) -or !$authorityById.ContainsKey($_.trial) }).Count
  $unissued = $campaign[0].trialsPerKind - $issued.Count
  $accepted = @(
    foreach ($attempt in $issued) {
      $trial = $trialById[$attempt.trial]
      $authority = $authorityById[$attempt.trial]
      if ($trial.status -eq 'passed' -and $authority.passed) { $trial }
    }
  )
  $ceiling = if ($healthyDirect) {
    if ($kind -eq 'audio') { 2000 } else { 3000 }
  } else {
    if ($kind -eq 'audio') { 3000 } else { 5000 }
  }
  $worst = @($accepted | ForEach-Object { [Math]::Max($_.firstOutputMs[0], $_.firstOutputMs[1]) })
  $worstEndpoint = Get-Percentiles $issued.Count $worst
  $successRate = if ($issued.Count) { $accepted.Count / $issued.Count } else { $null }
  $ring = Get-Percentiles $issued.Count @($accepted | ForEach-Object { $_.ringMs })
  $pathRtt = $null
  $ringObservation = $null
  if ($healthyDirect) {
    $observed = @($issued | ForEach-Object { $trialById[$_.trial] } | Where-Object { $null -ne $_ })
    $roundTrips = @($observed.outputs | ForEach-Object { $_.pathRttMs } | Where-Object { $null -ne $_ })
    $pathRtt = Get-Percentiles ($issued.Count * 2) $roundTrips
    $pathRtt.minimumMs = ($roundTrips | Measure-Object -Minimum).Minimum
    $pathRtt.maximumMs = ($roundTrips | Measure-Object -Maximum).Maximum
    $pathRtt.below30Ms = @($roundTrips | Where-Object { $_ -lt 30 }).Count
    $pathRtt.above50Ms = @($roundTrips | Where-Object { $_ -gt 50 }).Count

    $withRenderer = @($observed | Where-Object { $null -ne $_.rendererRingMs })
    $withPolling = @($observed | Where-Object { $null -ne $_.ringPollMs })
    $withBoth = @($withPolling | Where-Object { $null -ne $_.rendererRingMs })
    $ringObservation = [ordered]@{
      renderer = Get-Percentiles $issued.Count $withRenderer.rendererRingMs
      polling = Get-Percentiles $issued.Count $withPolling.ringPollMs
      pollingLag = Get-Percentiles $issued.Count @($withBoth | ForEach-Object { $_.ringPollMs - $_.rendererRingMs })
      pollingAbove300Ms = @($withPolling | Where-Object ringPollMs -gt 300).Count
    }
  }
  $within = @($worst | Where-Object { $_ -le $ceiling }).Count
  $requiredP95Count = [Math]::Ceiling($campaign[0].trialsPerKind * 0.95)
  $requiredSuccessCount = [Math]::Ceiling($campaign[0].trialsPerKind * $requiredSuccessRate)
  [ordered]@{
    mediaKind = $kind; planned = $campaign[0].trialsPerKind; started = $issued.Count;
    verifiedCalls = $accepted.Count; failedOrUnverified = $issued.Count - $accepted.Count;
    unissued = $unissued; pendingEvidence = $pending;
    successRate = $successRate;
    ceilingMs = $ceiling; withinCeiling = $within;
    ring = $ring;
    ringObservation = $ringObservation;
    pathRtt = $pathRtt;
    worstEndpoint = $worstEndpoint;
    successRateReachesPlan = $null -ne $successRate -and $successRate -ge $requiredSuccessRate;
    ringP95WithinCeiling = if ($healthyDirect) { $null -ne $ring.quantiles.p95Ms -and $ring.quantiles.p95Ms -le 300 } else { $null };
    p95WithinCeiling = $null -ne $worstEndpoint.quantiles.p95Ms -and $worstEndpoint.quantiles.p95Ms -le $ceiling;
    plannedDenominatorBestCase = [ordered]@{
      requiredWithinCeilingForP95 = $requiredP95Count; atMostWithinCeiling = $within + $unissued + $pending;
      p95BudgetStillPossible = $within + $unissued + $pending -ge $requiredP95Count;
      requiredSuccessful = $requiredSuccessCount; atMostSuccessful = $accepted.Count + $unissued + $pending;
      successRateStillPossible = $accepted.Count + $unissued + $pending -ge $requiredSuccessCount;
    };
    caller = Get-Percentiles $issued.Count @($accepted | ForEach-Object { $_.firstOutputMs[0] });
    callee = Get-Percentiles $issued.Count @($accepted | ForEach-Object { $_.firstOutputMs[1] });
  }
})

$campaignEnded = @($rows | Where-Object event -eq 'campaign-end').Count -eq 1
$formalHealthyDirectPassed = if ($healthyDirect) {
  $campaignEnded -and $layout -eq 'alternating_audio_video' -and $campaign[0].trialsPerKind -ge 1000 -and
    @($results | Where-Object {
      $_.unissued -ne 0 -or $_.pendingEvidence -ne 0 -or !$_.successRateReachesPlan -or
        !$_.ringP95WithinCeiling -or !$_.p95WithinCeiling
    }).Count -eq 0
} else { $null }

[ordered]@{
  networkProfile = $networkProfile;
  layout = $layout;
  requiredSuccessRate = $requiredSuccessRate;
  campaignEnded = $campaignEnded;
  formalHealthyDirectPassed = $formalHealthyDirectPassed;
  method = 'Nearest rank. Each unsuccessful or unverified issued call occupies the tail. A null quantile has no verified value at that rank.';
  groups = $results;
} | ConvertTo-Json -Depth 10 | Tee-Object -FilePath (Join-Path $directory 'latency-summary.json')

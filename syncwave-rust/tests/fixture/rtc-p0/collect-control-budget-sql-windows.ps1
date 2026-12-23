param(
  [Parameter(Mandatory)][string]$LogDirectory,
  [Parameter(Mandatory)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$relation = '\b(?:rtc_(calls|call_members|call_commands|call_summaries|user_slots|media_event_receipts|media_node_drains)|outbox_events)\b|syncwave:rtc:media-placement'
$groups = [Collections.Generic.Dictionary[string,Collections.Generic.List[double]]]::new()
$queryIds = [Collections.Generic.Dictionary[string,int]]::new()
$paths = @{}
$executions = [IO.StreamWriter]::new((Join-Path $EvidencePath 'sql-executions.jsonl'))
$plans = [IO.StreamWriter]::new((Join-Path $EvidencePath 'sql-plans.jsonl'))
try {
  foreach ($log in (Get-ChildItem -LiteralPath $LogDirectory -Filter '*.json' -File | Sort-Object Name)) {
    foreach ($line in [IO.File]::ReadLines($log.FullName)) {
      $entry = $line | ConvertFrom-Json -AsHashtable
      $message = $entry.message
      if ($entry.dbname -ne 'syncwave_collaboration' -or $entry.user -ne 'syncwave_collaboration_runtime' -or $message -notmatch $relation) { continue }
      if ($message -match '(?s)^(?:duration|耗时): (?<duration>[0-9.]+) ms\s+(?:(?:execute|执行) [^:]+|statement|语句): (?<sql>.*)$') {
        $sql = ($Matches.sql.Trim() -replace '\s+', ' ')
        if ($sql -match '\bpg_stat_statements\b') { continue }
        $duration = [double]::Parse($Matches.duration, [Globalization.CultureInfo]::InvariantCulture)
        if (!$queryIds.ContainsKey($sql)) { $queryIds[$sql] = $queryIds.Count + 1 }
        if (!$groups.ContainsKey($sql)) { $groups[$sql] = [Collections.Generic.List[double]]::new() }
        $groups[$sql].Add($duration)
        $executions.WriteLine((@{ timestamp = $entry.timestamp; duration_ms = $duration; query_id = $queryIds[$sql] } | ConvertTo-Json -Compress))
      } elseif ($message -match '(?s)^duration: [0-9.]+ ms\s+plan:\s+(?<plan>\{.*\})\s*$') {
        $plan = $Matches.plan | ConvertFrom-Json -AsHashtable -Depth 100
        $sql = ($plan.'Query Text'.Trim() -replace '\s+', ' ')
        if ($sql -match '\bpg_stat_statements\b') { continue }
        if (!$queryIds.ContainsKey($sql)) { $queryIds[$sql] = $queryIds.Count + 1 }
        $paths[$sql] = 1 + [int]$paths[$sql]
        $plans.WriteLine((@{ timestamp = $entry.timestamp; query_id = $queryIds[$sql]; plan = $plan.Plan } | ConvertTo-Json -Depth 100 -Compress))
      }
    }
  }
} finally {
  $executions.Dispose()
  $plans.Dispose()
}

$summary = foreach ($group in $groups.GetEnumerator() | Sort-Object Key) {
  $result = $group.Value
  $result.Sort()
  [ordered]@{
    query_id = $queryIds[$group.Key]; query = $group.Key; executions = $result.Count; sampled_plans = [int]$paths[$group.Key]
    p50_ms = $result[[int][Math]::Ceiling(0.50 * $result.Count) - 1]
    p95_ms = $result[[int][Math]::Ceiling(0.95 * $result.Count) - 1]
    p99_ms = $result[[int][Math]::Ceiling(0.99 * $result.Count) - 1]
  }
}
ConvertTo-Json -InputObject @($summary) -Depth 8 | Set-Content -LiteralPath (Join-Path $EvidencePath 'sql-duration-summary.json')
if (!$groups.Count -or !$paths.Count) { throw 'SQL trace captured no RTC durations or no execution plans' }

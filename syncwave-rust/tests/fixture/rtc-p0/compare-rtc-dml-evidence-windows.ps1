param(
  [Parameter(Mandatory)][string]$EvidenceRoot,
  [Parameter(Mandatory)][string]$OutputPath
)

$ErrorActionPreference = 'Stop'
$sourceRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../services/collaboration/src')).Path
$evidence = (Resolve-Path -LiteralPath $EvidenceRoot).Path
$sourceFiles = @('rtc_commands.rs', 'rtc_commands/group.rs', 'rtc_media_events.rs', 'rtc_media_reconcile.rs', 'rtc_call_summary.rs')
$string = '(?is)r(?<hash>#+)"(?<raw>\s*(?:INSERT\s+INTO|UPDATE|DELETE\s+FROM|WITH)\b.*?)"\k<hash>|"(?<normal>\s*(?:INSERT\s+INTO|UPDATE|DELETE\s+FROM|WITH)\b(?:\\.|[^"\\])*)"'
$mutates = '(?i)\b(?<command>INSERT\s+INTO|UPDATE|DELETE\s+FROM)\s+(?<table>rtc_[a-z_]+)\b'

function Normalize-Sql([string]$Text) {
  ($Text -replace '\\\r?\n[ \t]*','' -replace '\s+',' ').Trim()
}

$samples = [Collections.Generic.Dictionary[string,Collections.Generic.List[object]]]::new([StringComparer]::Ordinal)
foreach ($artifact in (Get-ChildItem -LiteralPath $evidence -Filter 'sql-duration-summary.json' -File -Recurse | Sort-Object FullName)) {
  $directory = $artifact.DirectoryName
  $relative = [IO.Path]::GetRelativePath($evidence, $directory).Replace('\','/')
  $planFile = Join-Path $directory 'sql-plans.jsonl'
  $timings = Join-Path $directory 'sql-executions.jsonl'
  foreach ($entry in (Get-Content -LiteralPath $artifact.FullName -Raw | ConvertFrom-Json)) {
    $sql = Normalize-Sql $entry.query
    if ($sql -notmatch $mutates) { continue }
    if (!$samples.ContainsKey($sql)) { $samples[$sql] = [Collections.Generic.List[object]]::new() }
    $samples[$sql].Add([ordered]@{
      run = $relative; queryId = $entry.query_id; executions = $entry.executions; p99Ms = $entry.p99_ms;
      sampledPlans = $entry.sampled_plans; planFilePresent = (Test-Path -LiteralPath $planFile -PathType Leaf);
      timingFilePresent = (Test-Path -LiteralPath $timings -PathType Leaf);
    })
  }
}

$inventory = @(foreach ($name in $sourceFiles) {
  $file = Join-Path $sourceRoot $name
  $text = Get-Content -LiteralPath $file -Raw
  $hash = (Get-FileHash -LiteralPath $file).Hash
  foreach ($match in [regex]::Matches($text, $string)) {
    $literal = if ($match.Groups['raw'].Success) { $match.Groups['raw'].Value } else { $match.Groups['normal'].Value }
    $sql = Normalize-Sql $literal
    $operations = @([regex]::Matches($sql, $mutates) | ForEach-Object {
      [ordered]@{ command = ($_.Groups['command'].Value -replace '\s+',' ').ToUpperInvariant(); table = $_.Groups['table'].Value }
    })
    if (!$operations.Count) { continue }
    $line = 1 + [regex]::Matches($text.Substring(0, $match.Index), "`n").Count
    $found = if ($samples.ContainsKey($sql)) { $samples[$sql].ToArray() } else { @() }
    $hasEvidence = @($found | Where-Object {
      $_.executions -gt 0 -and $_.sampledPlans -gt 0 -and $_.timingFilePresent -and $_.planFilePresent
    }).Count -gt 0
    [ordered]@{
      source = $name; line = $line; sourceSha256 = $hash; sql = $sql; operations = $operations;
      matchedTimingAndPlan = $hasEvidence; evidence = @($found);
    }
  }
})
if (!$inventory.Count) { throw 'No RTC runtime write literals found' }

[ordered]@{
  scope = 'RTC-specific write literals in the selected Collaboration modules; shared outbox writes, SELECT, dynamic SQL and qualification of workload representativeness require separate checks.';
  match = 'Exact normalized SQL text in recorded duration summaries. Both underlying artifact files and positive execution/plan counts are required. Source and environment still require revision review.';
  sourceSites = $inventory.Count;
  matchedTimingAndPlan = @($inventory | Where-Object matchedTimingAndPlan).Count;
  missingTimingOrPlan = @($inventory | Where-Object { !$_.matchedTimingAndPlan }).Count;
  statements = $inventory;
} | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $OutputPath -Encoding utf8

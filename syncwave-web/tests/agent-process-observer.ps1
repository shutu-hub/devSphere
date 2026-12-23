param(
    [Parameter(Mandatory)][ValidatePattern('^[1-9][0-9]*(,[1-9][0-9]*)*$')][string]$RootPids,
    [Parameter(Mandatory)][string]$AppImage,
    [Parameter(Mandatory)][long]$EndsAt,
    [Parameter(Mandatory)][string]$ReportPath
)

$ErrorActionPreference = 'Stop'
$roots = @($RootPids.Split(',') | ForEach-Object { [uint32]$_ })
$appName = [IO.Path]::GetFileNameWithoutExtension($AppImage)
$runtimeName = 'codex-app-server-x86_64-pc-windows-msvc'
$ancestry = @{}
$rootStarts = $null
$rootAlive = $true
$settled = 0
while (($rootAlive -or $settled -lt 3) -and [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() -le $EndsAt) {
    # Inspect ancestry without reading command lines, environments, or profile data.
    $processes = @(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,CreationDate)
    $identities = @{}
    foreach ($process in $processes) { $identities[$process.ProcessId] = $process.CreationDate }
    if ($null -eq $rootStarts) {
        $rootStarts = @{}
        foreach ($root in $roots) {
            if ($identities.ContainsKey($root)) { $rootStarts[$root] = $identities[$root] }
        }
    }
    $descendants = [Collections.Generic.HashSet[uint32]]::new()
    $rootAlive = $false
    foreach ($root in $rootStarts.Keys) {
        if ($rootStarts[$root] -eq $identities[$root]) {
            $rootAlive = $true
            $null = $descendants.Add($root)
        }
    }
    foreach ($id in $ancestry.Keys) {
        if ($ancestry[$id] -eq $identities[$id]) { $null = $descendants.Add($id) }
    }
    do {
        $before = $descendants.Count
        foreach ($process in $processes) {
            $parent = $process.ParentProcessId
            if ($descendants.Contains($parent) -and $identities[$parent] -le $process.CreationDate) {
                $null = $descendants.Add($process.ProcessId)
            }
        }
    } while ($before -ne $descendants.Count)

    $ancestry = @{}
    foreach ($id in $descendants) { $ancestry[$id] = $identities[$id] }
    $candidates = @(Get-Process -Name $appName,$runtimeName -ErrorAction SilentlyContinue |
        Where-Object { $descendants.Contains([uint32]$_.Id) })
    $raced = 0
    $active = @(foreach ($candidate in $candidates) {
        $id = [uint32]$candidate.Id
        try {
            [ordered]@{
                pid = $id
                startedAt = ([DateTimeOffset]$identities[$id]).ToUnixTimeMilliseconds()
                image = $candidate.ProcessName
                rssBytes = $candidate.WorkingSet64
                privateBytes = $candidate.PrivateMemorySize64
                cpuMs = [math]::Round($candidate.TotalProcessorTime.TotalMilliseconds, 2)
                handles = $candidate.HandleCount
            }
        } catch {
            if (!$candidate.HasExited) { throw }
            $raced += 1
        }
    })
    if (!$rootAlive -and $candidates.Count -eq 0) { $settled += 1 } else { $settled = 0 }
    [ordered]@{
        at = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        runnerAlive = $rootAlive
        racedProcesses = $raced
        processes = $active
    } | ConvertTo-Json -Depth 4 -Compress | Add-Content -LiteralPath $ReportPath -Encoding utf8
    if ($settled -lt 3) { Start-Sleep -Seconds 2 }
}

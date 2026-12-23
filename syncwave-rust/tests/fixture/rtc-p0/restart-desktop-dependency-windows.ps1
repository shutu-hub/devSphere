param(
  [Parameter(Mandatory)][ValidateSet('Redis','JetStream')][string]$Dependency,
  [Parameter(Mandatory)][string]$ProcessSpec,
  [Parameter(Mandatory)][string]$Exchange,
  [Parameter(Mandatory)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$spec = $ProcessSpec | ConvertFrom-Json
$expected = Get-Process -Id $spec.pid
if ($expected.StartTime.ToUniversalTime().Ticks.ToString() -ne $spec.started -or $expected.Path -ine $spec.executable) {
  throw 'Dependency process identity differs from the isolated fixture'
}
$fixtureConfig = (Resolve-Path -LiteralPath $spec.config).Path
if ((Split-Path -Leaf (Split-Path -Parent $fixtureConfig)) -notmatch '^rtc-group-fixture-[0-9a-f]{10}$') {
  throw 'Dependency restart config is outside the generated fixture'
}
$command = Get-CimInstance Win32_Process -Filter "ProcessId=$($spec.pid)"
if (!$command.CommandLine.Contains($spec.config)) { throw 'Dependency process is not using the isolated configuration' }
$stop = Join-Path $Exchange 'dependency-stop-job'
$log = Join-Path $EvidencePath 'dependency-lifecycle.log'

function Read-ControlMarker([string]$name, [int]$seconds) {
  $file = Join-Path $Exchange $name
  $deadline = [DateTimeOffset]::Now.AddSeconds($seconds)
  while ([DateTimeOffset]::Now -lt $deadline) {
    if (Test-Path -LiteralPath $stop) { return $false }
    if (Test-Path -LiteralPath $file) { return $true }
    Start-Sleep -Milliseconds 60
  }
  throw "Timed out waiting for $name"
}

function Test-DependencyPort {
  $tcp = [Net.Sockets.TcpClient]::new()
  try { $tcp.Connect('127.0.0.1', [int]$spec.port); return $true } catch [Net.Sockets.SocketException] { return $false } finally { $tcp.Dispose() }
}

$restarted = $null
try {
  if (!(Read-ControlMarker 'desktop-dependency-restart' 220)) { return }
  Stop-Process -InputObject $expected
  if (!$expected.WaitForExit(5000) -or (Test-DependencyPort)) { throw 'The fixture dependency did not stop' }
  [IO.File]::AppendAllText($log, "down utc=$([DateTimeOffset]::UtcNow.ToString('o')) dependency=$Dependency original_pid=$($expected.Id)`n")
  [IO.File]::WriteAllText((Join-Path $Exchange 'desktop-dependency-down'), 'down')
  if (!(Read-ControlMarker 'desktop-dependency-observed' 25)) { return }

  $restarted = Start-Process -FilePath $spec.executable -ArgumentList @($spec.arguments) -PassThru -WindowStyle Hidden `
    -RedirectStandardOutput (Join-Path $EvidencePath 'dependency-restart.log') -RedirectStandardError (Join-Path $EvidencePath 'dependency-restart-errors.log')
  $ready = $false
  for ($attempt = 0; $attempt -lt 100; $attempt++) {
    if ($restarted.HasExited) { throw "Restarted fixture dependency exited with $($restarted.ExitCode)" }
    if (Test-DependencyPort) { $ready = $true; break }
    Start-Sleep -Milliseconds 60
  }
  if (!$ready) { throw 'Restarted dependency did not listen on its original port' }
  [IO.File]::AppendAllText($log, "up utc=$([DateTimeOffset]::UtcNow.ToString('o')) dependency=$Dependency restarted_pid=$($restarted.Id)`n")
  [IO.File]::WriteAllText((Join-Path $Exchange 'desktop-dependency-restored'), 'restored')
  $null = Read-ControlMarker 'dependency-stop-job' 120
} finally {
  if ($restarted -and !$restarted.HasExited) {
    Stop-Process -InputObject $restarted
    if (!$restarted.WaitForExit(5000)) { throw 'Restarted fixture dependency did not exit during cleanup' }
    [IO.File]::AppendAllText($log, "cleaned utc=$([DateTimeOffset]::UtcNow.ToString('o')) pid=$($restarted.Id)`n")
  }
}

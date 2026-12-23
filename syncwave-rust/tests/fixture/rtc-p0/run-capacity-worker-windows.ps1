$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
try {
  $stage = 'utility_module'
  Import-Module (Join-Path $PSHOME 'Modules/Microsoft.PowerShell.Utility/Microsoft.PowerShell.Utility.psd1')
  $stage = 'host_check'
  $nodeId = [BitConverter]::ToString(
    [Security.Cryptography.SHA256]::Create().ComputeHash(
      [Text.Encoding]::UTF8.GetBytes([Environment]::MachineName.ToUpperInvariant())
    )
  ).Replace('-', '')
  if ($nodeId -eq $controllerId) { throw 'same_host' }
  $stage = 'tunnel_check'
  foreach ($port in $tunnelPorts) {
    $listeners = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
    if ($listeners.Count -ne 1 -or $listeners[0].LocalAddress -ne '127.0.0.1') { throw 'tunnel_bind' }
  }
  $stage = 'file_checks'
  if ((Get-FileHash -LiteralPath $driver).Hash -ne $driverHash) { throw 'driver_hash' }
  $manifest = Join-Path $sources 'manifest.json'
  if ((Get-FileHash -LiteralPath $manifest).Hash -ne $manifestHash) { throw 'manifest_hash' }
  $media = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
  foreach ($file in 'voice.json', 'camera-360p.json', 'screen-720p.json') {
    $source = @($media.fixtures | Where-Object file -eq $file)
    if ($source.Count -ne 1 -or (Get-FileHash -LiteralPath (Join-Path $sources $file)).Hash -ne $source[0].sha256) {
      throw 'source_hash'
    }
  }
  $stage = 'worker_start'
  $start = New-Object Diagnostics.ProcessStartInfo
  $start.FileName = $driver
  $start.Arguments = "-test.run=^TestSyncwaveConcurrentRoomSources$ -test.v -test.parallel=$rooms -test.timeout=$($seconds + 120)s"
  $start.UseShellExecute = $false
  $start.EnvironmentVariables['SYNCWAVE_RTC_MEDIA_LOAD_SOURCES'] = $sources
  $start.EnvironmentVariables['SYNCWAVE_RTC_MEDIA_LOAD_PROFILE'] = $profiles
  $start.EnvironmentVariables['SYNCWAVE_RTC_MEDIA_LOAD_SECONDS'] = [string]$seconds
  $start.EnvironmentVariables['SYNCWAVE_RTC_MEDIA_LOAD_WORKER'] = [string]$worker
  if ($goProcs) { $start.EnvironmentVariables['GOMAXPROCS'] = $goProcs }
  [Console]::WriteLine("SYNCWAVE_RTC_WORKER_HOST index=$worker id=$nodeId")
  $process = [Diagnostics.Process]::Start($start)
  try {
    while (!$process.WaitForExit(5000)) {
      $process.Refresh()
      if ($process.HasExited) { break }
      [Console]::WriteLine("SYNCWAVE_RTC_WORKER_USAGE index=$worker utc=$([DateTime]::UtcNow.ToString('o')) pid=$($process.Id) cpu_ms=$([long]$process.TotalProcessorTime.TotalMilliseconds) rss_bytes=$($process.WorkingSet64) handles=$($process.HandleCount)")
    }
    exit $process.ExitCode
  } finally {
    $process.Dispose()
  }
} catch {
  $code = $_.Exception.Message
  if ($code -notin 'same_host','tunnel_bind','driver_hash','manifest_hash','source_hash') { $code = $stage }
  [Console]::WriteLine("SYNCWAVE_RTC_WORKER_ERROR index=$worker code=$code")
  exit 1
}

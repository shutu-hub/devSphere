param(
  [Parameter(Mandatory)][string]$ToolchainPath,
  [Parameter(Mandatory)][string]$EvidencePath,
  [Parameter(Mandatory)][string]$DesktopExecutable,
  [string]$ProtectedLiveKit,
  [string]$RustDesktopSfu,
  [Parameter(Mandatory)][string]$TurnCertificateDirectory,
  [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$ApprovedThumbprint
)

$ErrorActionPreference = 'Stop'
if ([bool]$ProtectedLiveKit -eq [bool]$RustDesktopSfu) { throw 'Choose exactly one isolated desktop media engine' }
$rootFile = (Resolve-Path -LiteralPath (Join-Path $TurnCertificateDirectory 'root.cer')).Path
$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($rootFile)
$thumbprint = $ApprovedThumbprint.ToUpperInvariant()
try {
  if ($certificate.Thumbprint -cne $thumbprint) { throw 'Fixture certificate does not match the approved thumbprint' }
} finally {
  $certificate.Dispose()
}

$store = 'Cert:\CurrentUser\Root'
$entry = Join-Path $store $thumbprint
if (Test-Path -LiteralPath $entry) { throw "Approved thumbprint is already in $store" }
$evidence = [IO.Path]::GetFullPath($EvidencePath)
New-Item -ItemType Directory -Path $evidence -Force | Out-Null
$trustLog = Join-Path $evidence 'windows-trust.log'
function Write-TrustEvent([string]$event) {
  "$([DateTimeOffset]::UtcNow.ToString('o')) $event store=$store thumbprint=$thumbprint" |
    Add-Content -LiteralPath $trustLog
}

Write-TrustEvent 'absent_before_import'
try {
  Import-Certificate -FilePath $rootFile -CertStoreLocation $store | Out-Null
  if (!(Test-Path -LiteralPath $entry)) { throw 'Fixture root is missing after import' }
  Write-TrustEvent 'imported'
  $fixture = Join-Path $PSScriptRoot 'run-group-http-windows.ps1'
  $arguments = @('-NoProfile', '-File', $fixture, '-ToolchainPath', $ToolchainPath,
    '-DesktopExecutable', $DesktopExecutable,
    '-TurnCertificateDirectory', $TurnCertificateDirectory, '-DesktopScenario', 'turn-tls',
    '-EvidencePath', $evidence)
  if ($RustDesktopSfu) { $arguments += @('-RustDesktopSfu', $RustDesktopSfu) }
  else { $arguments += @('-ProtectedLiveKit', $ProtectedLiveKit) }
  & pwsh @arguments
  $fixtureExit = $LASTEXITCODE
  Write-TrustEvent "fixture_exit=$fixtureExit"
  if ($fixtureExit -ne 0) { throw "Trusted TURN/TLS fixture exited with $fixtureExit" }
} finally {
  if (Test-Path -LiteralPath $entry) {
    Write-TrustEvent 'removing_with_windows_confirmation'
    certutil.exe -user -delstore Root $thumbprint *> (Join-Path $evidence 'windows-trust-removal.log')
    if ($LASTEXITCODE -ne 0) { throw "Windows root removal returned $LASTEXITCODE" }
  }
  if (Test-Path -LiteralPath $entry) { throw "Fixture root remains installed at $entry" }
  Write-TrustEvent 'absent_after_cleanup'
}

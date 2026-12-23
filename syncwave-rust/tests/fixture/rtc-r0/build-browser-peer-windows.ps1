param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Cargo,
    [Parameter(Mandatory)][string]$Str0mSource,
    [Parameter(Mandatory)][string]$RtcSource,
    [switch]$RtcOnly,
    [switch]$Release
)

$ErrorActionPreference = 'Stop'
$Str0mSource = (Resolve-Path -LiteralPath $Str0mSource).Path.Replace('\', '/')
$RtcSource = (Resolve-Path -LiteralPath $RtcSource).Path.Replace('\', '/')
if ((git -C $Str0mSource rev-parse HEAD) -ne 'ad51d55da3497b179d89d308fd29343eb84d2e00' -or
    (git -C $RtcSource rev-parse HEAD) -ne '1414099b968376e7547b5cf56240e6c06df054df') {
    throw 'Both candidate source paths must point to the pinned Git revisions.'
}
foreach ($source in $Str0mSource, $RtcSource) {
    $changes = git -C $source status --porcelain --untracked-files=no
    if ($LASTEXITCODE -ne 0 -or $changes) { throw "Candidate source has tracked changes: $source" }
}

New-Item -ItemType Directory -Path $Stage -Force | Out-Null
$Stage = (Resolve-Path -LiteralPath $Stage).Path
if ($Stage -match '[^\x00-\x7f]') { throw 'Use an ASCII staging path for the GNU Windows toolchain.' }
$src = Join-Path $Stage 'src'
New-Item -ItemType Directory -Path $src -Force | Out-Null
Copy-Item -Path (Join-Path $PSScriptRoot 'browser-peer/*.rs') -Destination $src
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'browser-peer/Cargo.lock') -Destination (Join-Path $Stage 'Cargo.lock')
$str0mPath = ConvertTo-Json -InputObject $Str0mSource -Compress
$rtcPath = ConvertTo-Json -InputObject $RtcSource -Compress
@"
[package]
name = "syncwave-rtc-browser-peer"
version = "0.1.0"
edition = "2024"
publish = false

[features]
default = ["str0m-engine", "rtc-engine"]
str0m-engine = ["dep:str0m"]
rtc-engine = ["dep:rtc"]

[dependencies]
bytes = "1.12.0"
serde = { version = "1.0.228", features = ["derive"] }
serde_json = "1"
str0m = { path = $str0mPath, optional = true, default-features = false, features = ["rust-crypto", "sctp-rand"] }
rtc = { path = $rtcPath, optional = true, default-features = false, features = ["crypto-ring"] }
"@ | Set-Content -LiteralPath (Join-Path $Stage 'Cargo.toml') -Encoding utf8

$cargoArguments = @('build', '--offline', '--locked', '--manifest-path', (Join-Path $Stage 'Cargo.toml'))
if ($RtcOnly) { $cargoArguments += @('--no-default-features', '--features', 'rtc-engine') }
if ($Release) { $cargoArguments += '--release' }
$buildTemp = Join-Path $Stage 'temp'
New-Item -ItemType Directory -Path $buildTemp -Force | Out-Null
$oldTemp = $env:TEMP
$oldTmp = $env:TMP
try {
    $env:TEMP = $buildTemp
    $env:TMP = $buildTemp
    & $Cargo @cargoArguments
    $buildExit = $LASTEXITCODE
} finally {
    $env:TEMP = $oldTemp
    $env:TMP = $oldTmp
}
exit $buildExit

param(
    [Parameter(Mandatory)] [string] $ResvgModule
)

$ErrorActionPreference = 'Stop'
$source = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'catalog-source.json') -Raw | ConvertFrom-Json
$origin = 'https://raw.githubusercontent.com/microsoft/fluentui-emoji/' + $source.upstreamCommit
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ('syncwave-fluent-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null

foreach ($pack in $source.packs) {
    foreach ($item in $source.items) {
        $sourceName = $item.directory.ToLowerInvariant().Replace(' ', '_') + '_' + $pack.suffix
        $sourcePath = 'assets/' + [uri]::EscapeDataString($item.directory) + '/' + $pack.directory + '/' + $sourceName
        $localPath = Join-Path $staging ($pack.slug + '-' + $sourceName)
        Invoke-WebRequest "$origin/$sourcePath" -OutFile $localPath -TimeoutSec 30
    }
}

Invoke-WebRequest "$origin/LICENSE" -OutFile (Join-Path $staging 'LICENSE') -TimeoutSec 30
node (Join-Path $PSScriptRoot 'build-assets.mjs') $staging $ResvgModule
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

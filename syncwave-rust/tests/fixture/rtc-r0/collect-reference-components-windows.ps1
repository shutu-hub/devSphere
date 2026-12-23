param(
    [Parameter(Mandatory)][string]$StockBinary,
    [Parameter(Mandatory)][string]$ProtectedBinary,
    [Parameter(Mandatory)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../..')).Path
$livekit = Join-Path $repo 'research/repos/livekit'
$revision = git -C $livekit rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $revision -ne '8a74bad9688b94282ffb8f511a1f6645738886d1') {
    throw 'Unexpected LiveKit source revision'
}
$dirty = git -C $livekit status --porcelain
if ($LASTEXITCODE -ne 0 -or $dirty) { throw 'Expected a clean pinned LiveKit source checkout' }
$evidence = [IO.Path]::GetFullPath($EvidencePath)
New-Item -ItemType Directory -Path $evidence -Force | Out-Null

function Get-LicenseFiles([string]$directory) {
    if (!(Test-Path -LiteralPath $directory -PathType Container)) { return }
    Get-ChildItem -LiteralPath $directory -File |
        Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE)([.\-_].*)?$' |
        Sort-Object Name | ForEach-Object {
            [ordered]@{ name = $_.Name; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash }
        }
}

function Get-BinaryInfo([string]$binary, [string]$role) {
    $path = (Resolve-Path -LiteralPath $binary).Path
    $raw = go.exe version -m -json $path
    if ($LASTEXITCODE -ne 0) { throw "Cannot read Go build metadata for $role" }
    $raw | Set-Content -LiteralPath (Join-Path $evidence "$role-go-buildinfo.json")
    $info = ($raw -join "`n") | ConvertFrom-Json
    $platform = @{}; foreach ($setting in $info.Settings) { $platform[$setting.Key] = $setting.Value }
    if ($info.Path -ne 'github.com/livekit/livekit-server/cmd/server' -or $info.GoVersion -ne 'go1.27.4' -or
        $platform.GOOS -ne 'windows' -or $platform.GOARCH -ne 'amd64' -or !$info.Deps.Count) {
        throw "Unexpected Go build target or toolchain for $role"
    }
    [ordered]@{ role = $role; binary_sha256 = (Get-FileHash -LiteralPath $path).Hash; info = $info }
}

$previousToolchain = $env:GOTOOLCHAIN
$previousProxy = $env:GOPROXY
try {
    $env:GOTOOLCHAIN = 'go1.27.4'
    $env:GOPROXY = 'off'
    $goRoot = go.exe env GOROOT
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve pinned Go toolchain' }
    $cache = go.exe env GOMODCACHE
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve the local Go module cache' }
    $stock = Get-BinaryInfo $StockBinary 'stock'
    $protected = Get-BinaryInfo $ProtectedBinary 'protected'
    $stockGraph = ConvertTo-Json -InputObject @($stock.info.Deps | Sort-Object Path) -Depth 8 -Compress
    $protectedGraph = ConvertTo-Json -InputObject @($protected.info.Deps | Sort-Object Path) -Depth 8 -Compress
    if ($stockGraph -cne $protectedGraph) { throw 'Stock and protected module lists differ' }
    $modules = foreach ($entry in ($stock.info.Deps | Sort-Object Path)) {
        $source = if ($entry.Replace) { $entry.Replace } else { $entry }
        if (!$source.Sum) { throw "Missing effective Go checksum for $($entry.Path)" }
        $escaped = [regex]::Replace($source.Path, '[A-Z]', { param($match) '!' + $match.Value.ToLowerInvariant() })
        $directory = Join-Path $cache "$escaped@$($source.Version)"
        [ordered]@{
            path = $entry.Path; version = $entry.Version; sum = $entry.Sum
            replacement = $entry.Replace
            license_files = @(Get-LicenseFiles $directory)
        }
    }
    [ordered]@{
        upstream_revision = $revision
        upstream_license_files = @(Get-LicenseFiles $livekit)
        go_toolchain_license_files = @(Get-LicenseFiles $goRoot)
        stock_binary_sha256 = $stock.binary_sha256
        protected_binary_sha256 = $protected.binary_sha256
        modules = @($modules)
    } | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $evidence 'go-components.json')
} finally {
    $env:GOTOOLCHAIN = $previousToolchain
    $env:GOPROXY = $previousProxy
}

$sdkRoot = Join-Path $repo 'syncwave-web'
Push-Location $sdkRoot
try {
    $catalog = @'
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { createRequire } = require('node:module');
const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const packages = new Map();
function collect(name, resolver) {
  let entry;
  try { entry = resolver.resolve(`${name}/package.json`); }
  catch { entry = resolver.resolve(name); }
  let directory = path.dirname(entry);
  while (true) {
    const manifest = path.join(directory, 'package.json');
    if (fs.existsSync(manifest)) {
      const info = JSON.parse(fs.readFileSync(manifest, 'utf8'));
      if (info.name === name) {
        const key = `${name}@${info.version}`;
        if (packages.has(key)) return key;
        const artifact = { name, version: info.version, license: info.license,
          licenseFiles: fs.readdirSync(directory).filter(file => /^(license|licence|copying|notice)([.\-_].*)?$/i.test(file))
            .sort().filter(file => fs.statSync(path.join(directory, file)).isFile()).map(file => ({ file, sha256: digest(path.join(directory, file)) })),
          dependencies: [], peerDependencies: [] };
        packages.set(key, artifact);
        const dependencyResolver = createRequire(manifest);
        artifact.dependencies = Object.keys(info.dependencies ?? {}).sort().map(dependency => collect(dependency, dependencyResolver));
        artifact.peerDependencies = Object.keys(info.peerDependencies ?? {}).sort()
          .filter(dependency => !info.peerDependenciesMeta?.[dependency]?.optional)
          .map(dependency => collect(dependency, dependencyResolver));
        return key;
      }
    }
    const parent = path.dirname(directory);
    if (parent === directory) throw Error(`package root unavailable for ${name}`);
    directory = parent;
  }
}
const root = collect('livekit-client', require);
if (root !== 'livekit-client@2.26.3') throw Error(`unexpected SDK ${root}`);
process.stdout.write(JSON.stringify({ root, node: process.version, lock_sha256: digest('pnpm-lock.yaml'),
  components: [...packages.values()].sort((left, right) => left.name.localeCompare(right.name) || left.version.localeCompare(right.version)) }, null, 2));
'@ | node.exe
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve installed SDK dependency components' }
    $catalog | Set-Content -LiteralPath (Join-Path $evidence 'sdk-components.json')
} finally {
    Pop-Location
}

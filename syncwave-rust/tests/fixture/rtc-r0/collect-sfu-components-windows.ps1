param(
    [Parameter(Mandatory)][string]$ToolchainPath,
    [Parameter(Mandatory)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$native = (Resolve-Path -LiteralPath $ToolchainPath).Path
$evidence = (New-Item -ItemType Directory -Path $EvidencePath -Force).FullName
$rust = Join-Path $native 'rustup/toolchains/1.93.0-x86_64-pc-windows-gnu/bin'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../..')).Path
$manifest = Join-Path $repo 'syncwave-rust/Cargo.toml'
$protocol = Join-Path $repo 'syncwave-rust/media/sfu/protocol'
$cargo = Join-Path $rust 'cargo.exe'
$gitRoots = @{}

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-LicenseFiles($Package) {
    $directory = Split-Path -Parent $Package.manifest_path
    $root = $directory
    if ($Package.source -like 'git+*#*') {
        if (!$gitRoots.ContainsKey($Package.source)) {
            $checkout = git -C $directory rev-parse --show-toplevel
            if ($LASTEXITCODE -ne 0) { throw "Cannot locate the git checkout for $($Package.name)" }
            $head = git -C $checkout rev-parse HEAD
            if ($LASTEXITCODE -ne 0 -or $head -ne ($Package.source.Split('#')[-1])) {
                throw "Git checkout revision differs for $($Package.name)"
            }
            $dirty = git -C $checkout status --porcelain --untracked-files=no
            if ($LASTEXITCODE -ne 0 -or $dirty) { throw "Git checkout is not clean for $($Package.name)" }
            $gitRoots[$Package.source] = $checkout
        }
        $root = $gitRoots[$Package.source]
    }
    $locations = @($directory, $root) | Sort-Object -Unique
    $paths = @(Get-ChildItem -LiteralPath $locations -File | Where-Object {
        $_.Name -match '^(LICEN[CS]E|COPYING|NOTICE)([.\-_].*)?$'
    } | Select-Object -ExpandProperty FullName)
    if ($Package.license_file) {
        $relative = $Package.license_file
        $paths += if ([IO.Path]::IsPathRooted($relative)) { $relative } else { Join-Path $directory $relative }
    }
    foreach ($path in $paths | Sort-Object -Unique) {
        [ordered]@{
            name = [IO.Path]::GetRelativePath($root, $path)
            sha256 = Get-Sha256 $path
        }
    }
}

function Write-NativeSpdx($Inventory, [string]$Path) {
    $binary = 'SPDXRef-SfuBinary'
    $descriptor = 'SPDXRef-LivekitDescriptor'
    $packages = [System.Collections.Generic.List[object]]::new()
    $relations = [System.Collections.Generic.List[object]]::new()
    $packages.Add([ordered]@{
        name = 'syncwave-sfu.exe'; SPDXID = $binary
        downloadLocation = 'NOASSERTION'; filesAnalyzed = $false
        licenseDeclared = 'NOASSERTION'; licenseConcluded = 'NOASSERTION'; copyrightText = 'NOASSERTION'
        checksums = @(@{ algorithm = 'SHA256'; checksumValue = $Inventory.build.binary_sha256 })
    })
    $embedded = $Inventory.embedded_protocol | Where-Object name -eq 'livekit.pb'
    $packages.Add([ordered]@{
        name = $embedded.name; SPDXID = $descriptor
        downloadLocation = 'NOASSERTION'; filesAnalyzed = $false
        licenseDeclared = 'NOASSERTION'; licenseConcluded = 'NOASSERTION'; copyrightText = 'NOASSERTION'
        checksums = @(@{ algorithm = 'SHA256'; checksumValue = $embedded.sha256 })
        sourceInfo = 'Embedded LiveKit FileDescriptorSet. See the companion native inventory for the protocol license hashes.'
    })
    $relations.Add(@{ spdxElementId = 'SPDXRef-DOCUMENT'; relationshipType = 'DESCRIBES'; relatedSpdxElement = $binary })
    $relations.Add(@{ spdxElementId = $binary; relationshipType = 'CONTAINS'; relatedSpdxElement = $descriptor })
    $index = 0
    foreach ($component in $Inventory.components) {
        $index += 1
        $id = "SPDXRef-Crate-$index"
        $declared = if ($component.license_declared -and $component.license_declared -notmatch '/') {
            $component.license_declared
        } else { 'NOASSERTION' }
        $packages.Add([ordered]@{
            name = $component.name; versionInfo = $component.version; SPDXID = $id
            downloadLocation = 'NOASSERTION'; filesAnalyzed = $false
            licenseDeclared = $declared; licenseConcluded = 'NOASSERTION'; copyrightText = 'NOASSERTION'
            sourceInfo = "Cargo compiler package ID: $($component.id)"
        })
        $relations.Add(@{ spdxElementId = $id; relationshipType = 'BUILD_DEPENDENCY_OF'; relatedSpdxElement = $binary })
    }
    [ordered]@{
        spdxVersion = 'SPDX-2.3'
        dataLicense = 'CC0-1.0'
        SPDXID = 'SPDXRef-DOCUMENT'
        name = 'Syncwave SFU native Windows build inputs'
        documentNamespace = "https://spdx.org/spdxdocs/syncwave-sfu-$($Inventory.build.binary_sha256)"
        creationInfo = [ordered]@{
            created = [DateTimeOffset]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
            creators = @('Tool: syncwave-native-sfu-component-collector')
        }
        packages = @($packages.ToArray())
        relationships = @($relations.ToArray())
    } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Path
}

$temp = (New-Item -ItemType Directory -Path (Join-Path $native 'sfu-component-collection-tmp') -Force).FullName
$settings = @{
    CARGO_HOME = Join-Path $native 'cargo'
    CARGO_TARGET_DIR = Join-Path $native 'check-target'
    RUSTC = Join-Path $rust 'rustc.exe'
    TEMP = $temp
    TMP = $temp
    Path = "C:\msys64\ucrt64\bin;$rust;$env:Path"
}
$previous = @{}
foreach ($key in $settings.Keys) {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
    [Environment]::SetEnvironmentVariable($key, $settings[$key], 'Process')
}
try {
    $version = & $env:RUSTC -vV
    if ($LASTEXITCODE -ne 0 -or $version -notcontains 'host: x86_64-pc-windows-gnu') {
        throw 'Unexpected native SFU Rust target'
    }
    $version | Set-Content -LiteralPath (Join-Path $evidence 'rustc.txt')
    $cargoVersion = & $cargo --version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the Cargo version' }
    $build = @('build', '--locked', '--offline', '--manifest-path', $manifest, '-p', 'syncwave-sfu',
        '--bin', 'syncwave-sfu', '--message-format=json')
    $events = Join-Path $evidence 'cargo-build-events.jsonl'
    & $cargo @build > $events 2> (Join-Path $evidence 'cargo-build.log')
    if ($LASTEXITCODE -ne 0) { throw 'Native SFU build failed' }
    $messages = @(Get-Content -LiteralPath $events | ForEach-Object { $_ | ConvertFrom-Json })
    $artifacts = @($messages | Where-Object reason -eq 'compiler-artifact')
    $binary = @($artifacts | Where-Object { $_.target.name -eq 'syncwave-sfu' -and $_.executable })
    if ($binary.Count -ne 1 -or !($messages | Where-Object { $_.reason -eq 'build-finished' -and $_.success })) {
        throw 'Missing final compiler artifact'
    }
    $sha256 = Get-Sha256 $binary[0].executable
    $metadata = & $cargo metadata --locked --offline --manifest-path $manifest --format-version 1 --filter-platform x86_64-pc-windows-gnu 2> (Join-Path $evidence 'cargo-metadata.log')
    if ($LASTEXITCODE -ne 0) { throw 'Could not obtain pinned Cargo manifests' }
    $packages = @{}
    foreach ($package in (($metadata -join "`n") | ConvertFrom-Json).packages) { $packages[$package.id] = $package }
    $components = foreach ($group in ($artifacts | Group-Object package_id | Sort-Object Name)) {
        $package = $packages[$group.Name]
        if (!$package) { throw "Missing manifest for compiler artifact $($group.Name)" }
        [ordered]@{
            id = $package.id
            name = $package.name
            version = $package.version
            source = $package.source
            local_manifest = if (!$package.source) { [IO.Path]::GetRelativePath($repo, $package.manifest_path) }
            manifest_sha256 = Get-Sha256 $package.manifest_path
            license_declared = $package.license
            license_files = @(Get-LicenseFiles $package)
            compiler_units = @($group.Group | ForEach-Object {
                [ordered]@{ target = $_.target.name; kind = @($_.target.kind); features = @($_.features) }
            })
        }
    }
    $objdump = Get-Command objdump.exe -CommandType Application
    $objdumpVersion = & $objdump.Source --version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the PE inspection tool version' }
    $pe = & $objdump.Source -p $binary[0].executable 2> (Join-Path $evidence 'pe-imports.log')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read native SFU imports' }
    $imports = @($pe | Select-String 'DLL Name:\s+(\S+)' | ForEach-Object { $_.Matches[0].Groups[1].Value } | Sort-Object -Unique)
    if (!$imports.Count) { throw 'Missing native SFU DLL imports' }
    $localSources = @($manifest)
    foreach ($component in ($components | Where-Object { $_.local_manifest })) {
        $localManifest = Join-Path $repo $component.local_manifest
        $directory = Split-Path -Parent $localManifest
        $localSources += $localManifest
        $buildScript = Join-Path $directory 'build.rs'
        if (Test-Path -LiteralPath $buildScript -PathType Leaf) { $localSources += $buildScript }
        $localSources += @(Get-ChildItem -LiteralPath (Join-Path $directory 'src') -Recurse -File |
            Select-Object -ExpandProperty FullName)
    }
    $git = git -C $repo rev-parse HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the source revision' }
    $inventory = [ordered]@{
        build = [ordered]@{
            component = 'syncwave-sfu'
            collected_utc = [DateTimeOffset]::UtcNow.ToString('o')
            scope = 'native compiler artifacts, including build tools'
            target = 'x86_64-pc-windows-gnu'
            revision = $git
            cargo_version = $cargoVersion
            pe_tool_version = $objdumpVersion[0]
            binary_sha256 = $sha256
            cargo_lock_sha256 = Get-Sha256 (Join-Path $repo 'syncwave-rust/Cargo.lock')
            compiler_events_sha256 = Get-Sha256 $events
            command = @('cargo') + $build
        }
        components = @($components)
        embedded_protocol = @(foreach ($name in 'livekit.pb','LICENSE','NOTICE','README.md') {
            [ordered]@{ name = $name; sha256 = Get-Sha256 (Join-Path $protocol $name) }
        })
        local_source_files = @(foreach ($path in ($localSources | Sort-Object -Unique)) {
            [ordered]@{ path = [IO.Path]::GetRelativePath($repo, $path); sha256 = Get-Sha256 $path }
        })
        pe_import_names = $imports
    }
    $inventory | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $evidence 'sfu-components.json')
    Write-NativeSpdx $inventory (Join-Path $evidence 'sfu.spdx.json')
    git -C $repo status --short -- syncwave-rust/Cargo.lock syncwave-rust/Cargo.toml syncwave-rust/crates/platform syncwave-rust/media/sfu |
        Set-Content -LiteralPath (Join-Path $evidence 'workspace-status.txt')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot record the workspace status' }
    "collected $($components.Count) compiler package identities and $($imports.Count) DLL imports"
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
    }
}

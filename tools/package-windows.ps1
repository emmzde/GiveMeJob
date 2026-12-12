#requires -Version 7.2
<#
Build and inspect an unsigned Windows x64 candidate. Never installs or launches it.
Offline mode requires pre-populated Cargo, npm and project-local NSIS caches.
#>
[CmdletBinding()]
param(
    [switch] $Offline,
    [switch] $Rc,
    [switch] $CheckOnly,
    [string] $SevenZip = '7z.exe'
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'The public Windows package requires an x64 Windows build host.'
}
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$desktop = Join-Path $root 'apps/desktop'
$native = Join-Path $desktop 'src-tauri'
$target = Join-Path $native 'target'
$version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
$product = if ($Rc) { 'GiveMeJob! RC' } else { 'GiveMeJob!' }
$application = if ($Rc) { 'GiveMeJob-RC.exe' } else { 'givemejob-desktop.exe' }
$portableName = if ($Rc) { 'GiveMeJob-RC.exe' } else { 'GiveMeJob.exe' }
$channel = if ($Rc) { 'rc' } else { 'public' }
$isCandidate = $version -match '-rc\.'
if ($isCandidate -and $Rc) {
    throw 'A prerelease is the standard package, not an upgrade of the separate local RC profile.'
}
$versionLabel = if ($isCandidate) { "v$version" } else { $version }
$label = "$([IO.Path]::GetFileNameWithoutExtension($portableName))-$versionLabel-windows-x64"
$output = Join-Path $root ".artifacts/windows-$channel-v$version"
$noticeName = 'resources/THIRD-PARTY-NOTICES.txt'
$notice = Join-Path $native $noticeName
$seven = (Get-Command $SevenZip -CommandType Application -ErrorAction Stop).Source

function Get-Sha256([string] $Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-UnsignedPe([string] $Path) {
    # No trust-store or revocation lookups. Reject an unexpected Authenticode
    # certificate table in either the 32-bit NSIS stub or the 64-bit payload.
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $reader.BaseStream.Position = 60
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550) { throw "Not a Windows PE: $Path" }
        $reader.BaseStream.Position += 20
        $optional = $reader.BaseStream.Position
        $directory = switch ($reader.ReadUInt16()) {
            0x10b { 96 }
            0x20b { 112 }
            default { throw "Unknown Windows header: $Path" }
        }
        $reader.BaseStream.Position = $optional + $directory + (4 * 8)
        if ($reader.ReadUInt64() -ne 0) { throw "Unexpected embedded signature in unsigned build: $Path" }
    } finally { $reader.Dispose() }
}

function Assert-Package([string] $Archive, [string] $ExeName, [string] $ExpectedHash, [switch] $Nsis) {
    # Inspect the archive, never run its SFX stub. Accept only the app and its
    # notices, plus the uninstaller and Tauri's NSIS installer plug-ins.
    $listing = & $seven l -ba -slt $Archive
    if ($LASTEXITCODE) { throw "7-Zip could not list $Archive" }
    $paths = @($listing | Where-Object { $_.StartsWith('Path = ') } | ForEach-Object {
        $_.Substring(7).Replace('\', '/')
    })
    foreach ($name in @($ExeName, $noticeName)) {
        if (@($paths | Where-Object { $_ -ceq $name }).Count -ne 1) {
            throw "Expected exactly one $name in $Archive. Found: $($paths -join ', ')"
        }
    }
    foreach ($name in $paths) {
        if ($name -cin @($ExeName, $noticeName, 'resources', 'resources/')) { continue }
        if ($Nsis -and $name -ceq '$PLUGINSDIR/modern-wizard.bmp') { continue }
        if ($Nsis -and ($name -eq 'uninstall.exe' -or $name -match '^\$PLUGINSDIR/(?:System|StartMenu|nsDialogs|NSISdl|nsis_tauri_utils|WinShell)\.dll$')) { continue }
        throw "Unexpected archive entry in $Archive : $name"
    }
    $proof = Join-Path $target ("package-check/" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $proof | Out-Null
    & $seven x $Archive "-o$proof" $ExeName $noticeName | Out-Null
    if ($LASTEXITCODE) { throw "Could not extract $Archive" }
    if ($Nsis) {
        # NSIS 3.11 Modern UI embeds the stock Contrib/Graphics/Wizard/win.bmp.
        $wizard = '$PLUGINSDIR/modern-wizard.bmp'
        & $seven x $Archive "-o$proof" $wizard | Out-Null
        if ($LASTEXITCODE -or (Get-Sha256 "$proof/$wizard") -ne
            '3ad2dc318056d0a2024af1804ea741146cfc18cc404649a44610cbf8b2056cf2') {
            throw 'The stock NSIS wizard image differs from the reviewed packaging tool.'
        }
    }
    if ((Get-Sha256 "$proof/$ExeName") -ne $ExpectedHash -or
        (Get-Sha256 "$proof/$noticeName") -ne (Get-Sha256 $notice)) {
        throw "Executable or third-party notice differs from the build inputs: $Archive"
    }
    Write-Host "Verified $Archive : $($paths -join ', ')"
}

$originalEnvironment = @{}
foreach ($name in @('CARGO_TARGET_DIR','CARGO_NET_OFFLINE','npm_config_offline','TAURI_CONFIG')) {
    $originalEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}
Push-Location -LiteralPath $root
try {
    & node tools/check-project-metadata.mjs
    if ($LASTEXITCODE) { throw 'Metadata verification failed' }
    $declared = (Get-Content "$desktop/package.json" -Raw | ConvertFrom-Json).dependencies.'@tauri-apps/api'
    $installed = (Get-Content "$desktop/node_modules/@tauri-apps/api/package.json" -Raw | ConvertFrom-Json).version
    if ($installed -ne $declared) { throw "Tauri JS API: installed $installed, expected $declared. Use pnpm install --frozen-lockfile." }
    if ((Get-Item -LiteralPath $notice).Length -eq 0) { throw 'Missing third-party notices' }
    if (Get-ChildItem "$desktop/public" -Recurse -File -Force | Where-Object {
        $_.Extension -notin @('.png', '.webp', '.svg', '.ico', '.woff2')
    }) { throw 'Unexpected public asset. Review the package allowlist.' }
    if ((Test-Path 'Env:VITE_*') -or (Test-Path 'Env:TAURI_ENV_DEBUG') -or
        ($env:NODE_ENV -and $env:NODE_ENV -ne 'production') -or
        (Get-ChildItem "$desktop/.env*" -Force -File | Where-Object { $_.Name -ne '.env.example' })) {
        throw 'Package from a clean checkout without frontend environment overrides.'
    }
    if ($Offline) {
        $env:CARGO_NET_OFFLINE = 'true'
        $env:npm_config_offline = 'true'
        $nsis = "$target/.tauri/NSIS"
        foreach ($file in @('makensis.exe','Bin/makensis.exe','Stubs/lzma-x86-unicode','Stubs/lzma_solid-x86-unicode',
            'Stubs/zlib-x86-unicode','Stubs/zlib_solid-x86-unicode',
            'Include/MUI2.nsh','Include/FileFunc.nsh','Include/x64.nsh','Include/nsDialogs.nsh','Include/WinMessages.nsh',
            'Include/Win/COM.nsh','Include/Win/Propkey.nsh','Include/Win/RestartManager.nsh')) {
            if (-not (Test-Path -LiteralPath "$nsis/$file" -PathType Leaf)) { throw "Offline NSIS tool missing: $file" }
        }
        if ((Get-Sha256 "$nsis/Plugins/x86-unicode/additional/nsis_tauri_utils.dll") -ne
            '5ba143b5db4a87d32d6e7802e033330aae56cbceabe0d1e3ba41948385ad4709') {
            throw 'Unexpected NSIS plug-in version. Recheck the Tauri CLI and its pinned tools.'
        }
    }
    if ($Rc) {
        & node tools/windows-rc.mjs check
        if ($LASTEXITCODE) { throw 'RC staging prerequisites failed' }
    }
    if ($CheckOnly) { Write-Host 'Windows packaging preflight passed. No build requested.'; return }
    if (Test-Path -LiteralPath $output) { throw "Refusing to overwrite $output. Preserve the earlier candidate first." }
    $frontend = 'node ./node_modules/typescript/bin/tsc -b --pretty false && node ./node_modules/vite/bin/vite.js build'
    if ($Rc) {
        & node tools/windows-rc.mjs stage
        if ($LASTEXITCODE) { throw 'RC staging failed' }
        $desktop = Join-Path $root ".tmp/rc-$version/apps/desktop"
        $native = Join-Path $desktop 'src-tauri'
        $target = Join-Path $native 'target'
        $frontend = 'node ../../tools/windows-rc.mjs verify'
    }
    $env:CARGO_TARGET_DIR = $target
    $env:TAURI_CONFIG = $null
    $started = [DateTime]::UtcNow
    $config = Join-Path $target 'public-windows.json'
    New-Item -ItemType Directory -Path $target -Force | Out-Null
    # The equivalent of web:build, without a package manager auto-install on a build host.
    @{ build = @{ beforeBuildCommand = $frontend } } |
        ConvertTo-Json | Set-Content -LiteralPath $config -Encoding utf8NoBOM
    $cargoArgs = @('--locked')
    if ($Offline) { $cargoArgs += '--offline' }
    Push-Location -LiteralPath $desktop
    try {
        & node ./node_modules/@tauri-apps/cli/tauri.js build --no-sign --bundles nsis --config $config -- @cargoArgs
        if ($LASTEXITCODE) { throw 'Tauri Windows build failed' }
    } finally { Pop-Location }

    $exe = Get-Item -LiteralPath "$target/release/$application"
    $installers = @(Get-ChildItem "$target/release/bundle/nsis" -Filter '*-setup.exe' -File |
        Where-Object { $_.LastWriteTimeUtc -ge $started })
    if ($installers.Count -ne 1) { throw 'Expected exactly one new NSIS installer' }
    $setup = $installers[0]
    foreach ($item in @($exe, $setup)) {
        $meta = $item.VersionInfo
        Assert-UnsignedPe $item.FullName
        $expectedVersions = if ($isCandidate) { @($version) } else { @($version, "$version.0") }
        if ($meta.ProductName -cne $product -or $meta.ProductVersion -cnotin $expectedVersions) {
            throw "Wrong product identity for $($item.Name): $($meta.ProductName), $($meta.ProductVersion)"
        }
        if ($isCandidate) {
            $fixed = "$($meta.ProductMajorPart).$($meta.ProductMinorPart).$($meta.ProductBuildPart)"
            if ($fixed -cne $version.Split('-')[0]) { throw "Wrong numeric Windows version: $fixed" }
        }
    }
    if ($isCandidate) {
        $installer = Get-Content -LiteralPath "$target/release/nsis/x64/installer.nsi" -Raw
        foreach ($field in @(('!define VERSION "' + $version + '"'), '!define ALLOWDOWNGRADES "false"',
            '!define INSTALLMODE "currentUser"', '!define PRODUCTNAME "GiveMeJob!"',
            '!define MAINBINARYNAME "givemejob-desktop"', '!define BUNDLEID "com.emmzde.givemejob"')) {
            if (-not $installer.Contains($field)) { throw "Missing NSIS prerelease identity: $field" }
        }
    }
    # The NSIS launcher may be x86. Verify the actual installed payload instead.
    $bytes = [IO.File]::ReadAllBytes($exe.FullName)
    $pe = [BitConverter]::ToInt32($bytes, 60)
    if ([BitConverter]::ToUInt32($bytes, $pe) -ne 0x4550 -or
        [BitConverter]::ToUInt16($bytes, $pe + 4) -ne 0x8664 -or
        [BitConverter]::ToUInt16($bytes, $pe + 92) -ne 2) { throw 'Expected Windows GUI x64 application' }
    $binaryText = [Text.Encoding]::ASCII.GetString($bytes)
    if ($Rc -and (-not $binaryText.Contains('com.emmzde.givemejob.rc200') -or
        -not $binaryText.Contains('GiveMeJob! RC/Emmy/') -or $binaryText.Contains('GiveMeJob!/Emmy/') -or
        $binaryText.Contains('GIVEMEJOB_USER_DATA_PATH') -or $binaryText.Contains('GIVEMEJOB_DEV_LIBRARY_DIR'))) {
        throw 'RC data and credentials must not share the standard namespace.'
    }
    $assets = @(Get-ChildItem "$desktop/dist/assets" -File -Recurse)
    if (-not $assets -or ($assets | Where-Object { -not $binaryText.Contains($_.Name) }) -or
        (Get-ChildItem "$desktop/dist" -File -Recurse -Force | Where-Object {
            $_.Extension -notin @('.html','.css','.js','.svg','.ico','.png','.webp','.woff2')
        })) {
        throw 'Embedded frontend does not match the current production assets.'
    }
    $exeHash = Get-Sha256 $exe.FullName
    # Tauri marks only the installed executable as NSIS ("NSS"), then
    # restores the unbundled "UNK" binary. Hash the precise documented
    # variant in memory. Neither file is modified; no other byte can differ.
    $marker = '__TAURI_BUNDLE_TYPE_VAR_UNK'
    $index = $binaryText.IndexOf($marker, [StringComparison]::Ordinal)
    if ($index -lt 0 -or $index -ne $binaryText.LastIndexOf($marker, [StringComparison]::Ordinal)) {
        throw 'Expected a single Tauri bundle-type marker in the portable binary.'
    }
    $after = $index + $marker.Length
    $hasher = [Security.Cryptography.IncrementalHash]::CreateHash([Security.Cryptography.HashAlgorithmName]::SHA256)
    try {
        $hasher.AppendData($bytes, 0, $after - 3)
        $hasher.AppendData([Text.Encoding]::ASCII.GetBytes('NSS'))
        $hasher.AppendData($bytes, $after, $bytes.Length - $after)
        $nsisHash = [Convert]::ToHexString($hasher.GetHashAndReset()).ToLowerInvariant()
    } finally { $hasher.Dispose() }
    Assert-Package $setup.FullName $exe.Name $nsisHash -Nsis
    $nsisHash | Set-Content -LiteralPath "$target/verified-nsis-sha256.txt" -Encoding ascii

    # Do not put the whole target directory, a developer profile or a frozen
    # catalog in either artifact. Publish nothing from this script.
    $stage = Join-Path $target ("package-check/" + [guid]::NewGuid())
    $portable = Join-Path $stage 'portable'
    New-Item -ItemType Directory -Path "$portable/resources" -Force | Out-Null
    Copy-Item -LiteralPath $exe.FullName -Destination "$portable/$portableName"
    Copy-Item -LiteralPath $notice -Destination "$portable/$noticeName"
    $zip = Join-Path $stage "$label-portable.zip"
    Compress-Archive -LiteralPath "$portable/$portableName","$portable/resources" -DestinationPath $zip
    Assert-Package $zip $portableName $exeHash
    if ($Rc) { & node "$desktop/../../tools/windows-rc.mjs" verify }
    else { & node tools/windows-rc.mjs record }
    if ($LASTEXITCODE) { throw 'Frozen frontend verification failed' }

    New-Item -ItemType Directory -Path $output | Out-Null
    $finalSetup = Join-Path $output "$label-setup.exe"
    $finalZip = Join-Path $output "$label-portable.zip"
    Copy-Item -LiteralPath $setup.FullName -Destination $finalSetup
    Copy-Item -LiteralPath $zip -Destination $finalZip
    Copy-Item -LiteralPath $portable -Destination "$output/portable" -Recurse
    if ((Get-Sha256 $finalSetup) -ne (Get-Sha256 $setup.FullName) -or
        (Get-Sha256 $finalZip) -ne (Get-Sha256 $zip) -or
        (Get-Sha256 "$output/portable/$portableName") -ne $exeHash -or
        (Get-Sha256 "$output/portable/$noticeName") -ne (Get-Sha256 $notice)) {
        throw 'Output copy failed verification'
    }
    $sums = @(
        "$(Get-Sha256 $finalSetup)  $label-setup.exe"
        "$(Get-Sha256 $finalZip)  $label-portable.zip"
        "$exeHash  portable/$portableName"
        "$(Get-Sha256 $notice)  portable/$noticeName"
    )
    $sums | Set-Content -LiteralPath "$output/SHA256SUMS.txt" -Encoding ascii
    Write-Host "Unsigned local candidate: $output"
    Write-Host "Verified NSIS x64 application SHA-256: $nsisHash"
    Write-Host "Verified portable x64 application SHA-256: $exeHash"
    $sums
} finally {
    Pop-Location
    foreach ($name in $originalEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $originalEnvironment[$name])
    }
}

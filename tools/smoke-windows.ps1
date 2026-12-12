#requires -Version 7.2
# This script is solely for the manually opted-in, disposable GitHub-hosted job.
# There is deliberately no local override.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or
    $env:ALLOW_HOSTED_SMOKE -ne 'true') {
    throw 'Refusing to install outside the opted-in hosted Windows smoke job.'
}

$root = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
$assets = Join-Path $root ".artifacts/windows-public-v$version"
$versionLabel = if ($version -match '-rc\.') { "v$version" } else { $version }
$setup = Get-Item -LiteralPath "$assets/GiveMeJob-$versionLabel-windows-x64-setup.exe"
$sum = (Get-FileHash -LiteralPath $setup.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath "$assets/SHA256SUMS.txt") -cnotcontains "$sum  $($setup.Name)") {
    throw 'Installer checksum mismatch'
}
$directory = Join-Path $env:RUNNER_TEMP ('GiveMeJob-' + [guid]::NewGuid())
$data = Join-Path $env:LOCALAPPDATA 'GiveMeJob!\data'
if ((Test-Path -LiteralPath $data) -or (Test-Path -LiteralPath $directory)) {
    throw 'A new hosted machine and an empty profile are required.'
}
$python = (Get-Command python.exe -CommandType Application | Select-Object -First 1).Source
# The actual app must work without Rust/Node or data from the checkout.
$env:Path = "$env:SystemRoot\System32;$env:SystemRoot"
$install = Start-Process -FilePath $setup.FullName -ArgumentList '/S',"/D=$directory" -WindowStyle Hidden -PassThru -Wait
if ($install.ExitCode) { throw "NSIS failed: $($install.ExitCode)" }
$binary = Join-Path $directory 'givemejob-desktop.exe'
if ($version -match '-rc\.') {
    $registered = Get-ItemPropertyValue -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GiveMeJob!' -Name DisplayVersion
    if ($registered -cne $version -or (Get-Item -LiteralPath $binary).VersionInfo.ProductVersion -cne $version) {
        throw 'The installed application and registration must retain the prerelease version.'
    }
}
foreach ($path in @('givemejob-desktop.exe','resources/THIRD-PARTY-NOTICES.txt')) {
    $expected = if ($path -eq 'givemejob-desktop.exe') {
        (Get-Content -LiteralPath "$root/apps/desktop/src-tauri/target/verified-nsis-sha256.txt" -Raw).Trim()
    } else {
        (Get-FileHash -LiteralPath "$root/apps/desktop/src-tauri/$path").Hash
    }
    if ((Get-FileHash -LiteralPath "$directory/$path").Hash -ne $expected) {
        throw "Installed payload mismatch: $path"
    }
}
if (Get-ChildItem -LiteralPath $directory -File -Recurse | Where-Object { $_.Name -match '\.(sqlite|zst|db)$' }) {
    throw 'Unexpected data in installed files'
}
$check = Start-Process -FilePath $binary -ArgumentList '--check-installation' -WorkingDirectory $directory -WindowStyle Hidden -PassThru -Wait
if ($check.ExitCode -ne 0) { throw "Installation check failed: $($check.ExitCode)" }
if (Test-Path -LiteralPath $data) { throw 'The installation self-check must not touch the user profile.' }

foreach ($launch in 1..2) {
    $app = Start-Process -FilePath $binary -WorkingDirectory $directory -WindowStyle Hidden -PassThru
    try {
        $deadline = (Get-Date).AddMinutes(2)
        do {
            Start-Sleep -Seconds 2
            if ($app.HasExited) { throw "Application exited: $($app.ExitCode)" }
            if ((Get-Date) -gt $deadline) { throw "Timed out on launch $launch" }
        } until ((Test-Path -LiteralPath "$data/library.sqlite") -and (Test-Path -LiteralPath "$data/user.sqlite"))

        # Read only this fresh VM's test profile. The application's first run
        # must initialize an empty, usable library before networking consent.
        @'
from pathlib import Path
import sqlite3
import sys

data = Path(sys.argv[1])
for name in ("library", "user"):
    path = data / (name + ".sqlite")
    with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True, timeout=15) as db:
        assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
        if name == "library":
            meta = dict(db.execute("SELECT key, value FROM library_meta"))
            assert meta["build_complete"] == "1" and meta["library_origin"] == "empty"
            assert db.execute("SELECT count(*) FROM jobs").fetchone() == (0,)
        else:
            assert db.execute("SELECT count(*) FROM applications").fetchone() == (0,)
'@ | & $python -B - $data
        if ($LASTEXITCODE -ne 0 -or $app.HasExited) { throw "Profile verification failed on launch $launch" }
    } finally {
        if (-not $app.HasExited) {
            [void]$app.CloseMainWindow()
            if (-not $app.WaitForExit(5000)) { Stop-Process -InputObject $app -ErrorAction Stop }
        }
    }
}
Write-Host 'Verified installation, empty offline library, and restart in a clean hosted profile.'

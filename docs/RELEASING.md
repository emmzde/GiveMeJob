# Releasing GiveMeJob

Windows builds are made locally with `tools/package-windows.ps1` and uploaded to a GitHub Release by hand. CI never publishes, signs or uploads anything.

## Toolchain

Windows x64 with PowerShell 7.2+, Node.js 24, pnpm as pinned in `packageManager`, stable Rust for `x86_64-pc-windows-msvc` with rustfmt and Clippy, Visual Studio C++ Build Tools with the Windows SDK, and full 7-Zip (`7z.exe`). The quality gate also needs uv and Python 3.13.

## Checklist

1. Set the same version in `package.json`, `apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/src-tauri/tauri.conf.json` and `pyproject.toml` (PEP 440 form, e.g. `2.1.0rc1` for `2.1.0-rc.1`). Refresh `Cargo.lock` and `uv.lock`.
2. After changing runtime crates, npm packages, fonts or NSIS tooling, review `apps/desktop/src-tauri/resources/THIRD-PARTY-NOTICES.txt` and commit it.
3. Update `CHANGELOG.md`. Merge to `main` and wait for the **Quality** workflow.
4. Optionally run **Actions → Windows package validation** with `installed_smoke` on. It builds the package on a clean hosted runner, installs it, runs `--check-installation` and opens the app twice with no developer tools on `PATH`.
5. Build from a clean checkout of the release commit:

   ```powershell
   pnpm install --frozen-lockfile
   uv sync --locked --all-groups
   pnpm quality
   pwsh -NoProfile -File tools/package-windows.ps1 -CheckOnly
   pnpm desktop:package:windows
   ```

   If 7-Zip is not on `PATH`, pass `-SevenZip 'C:\Program Files\7-Zip\7z.exe'`.

6. Run the self-test on the unpacked build: `portable\GiveMeJob.exe --check-installation` must exit with `0`.
7. Tag and publish:

   ```powershell
   $v = (Get-Content package.json -Raw | ConvertFrom-Json).version
   $out = ".artifacts/windows-public-v$v"
   gh release create "v$v" "$out/GiveMeJob-$v-windows-x64-setup.exe" "$out/GiveMeJob-$v-windows-x64-portable.zip" "$out/SHA256SUMS.txt" --target main --title "GiveMeJob $v" --notes-file notes.md
   ```

   Add `--prerelease` for `-rc.N` versions. The in-app update check ignores prereleases.

## What the packaging script checks

- Product name, version and bundle identifier in the generated NSIS script and in the executables' version resources.
- x64 GUI header on the application, no embedded signature, no updater artifacts.
- The installer and ZIP contain only the app and `THIRD-PARTY-NOTICES.txt`. No job catalog, keys or profiles.
- The executable extracted from the installer differs from the portable one only by Tauri's three-byte bundle marker.
- `SHA256SUMS.txt` covers the installer, the ZIP and the unpacked portable files.

The script refuses to overwrite an existing `.artifacts/windows-public-v<version>/` folder. Rebuilds of the same commit can differ in hash because of timestamps and toolchain updates.

For a disconnected builder, pre-fetch crates with `cargo fetch --locked`, keep the verified `apps/desktop/src-tauri/target/.tauri/NSIS` cache and pass `-Offline`.

## Side-by-side test channel

`pnpm desktop:package:rc` builds the same frontend under a separate identity (`GiveMeJob! RC`, `com.emmzde.givemejob.rc200`, its own data folder and credential prefix), so a test build can run next to an installed release. It only works for stable version numbers. Never install it over a user's profile.

## Manual acceptance

On a disposable Windows VM:

- **Fresh install.** Verify the hash, install, start offline, then sync a few feeds and restart. The library and profile must persist.
- **Upgrade.** Install 1.1.0, create a profile, save a few jobs, close the app and install the new version. Check the **Saved** column and `user.pre-v2-backup.sqlite` in the data folder.
- **Files and network.** Résumé import, `.ics` export, backup and restore, update check, saved-search alerts and Windows notifications.
- **Portable.** Extract the ZIP and repeat the fresh-install check.

## Update checks

Settings can check for a new version manually, and periodic checks are opt-in. The app reads the project's [latest stable GitHub release](https://docs.github.com/en/rest/releases/releases#get-the-latest-release), skips drafts and prereleases, and only opens the release page. It never downloads or installs anything itself.

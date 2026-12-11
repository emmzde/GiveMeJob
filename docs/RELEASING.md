# Releasing GiveMeJob!

The GitHub workflow builds Windows artifacts from the default branch. It can
stop after uploading a private Actions artifact or publish a GitHub Release.

## One-time repository setup

1. Create a protected GitHub Actions environment named `release`.
2. Restrict deployments to the default branch and add required reviewers if
   the repository plan supports them.
3. Optionally add these environment secrets for a public demo experience:
   `GIVEMEJOB_GROQ_DEMO_KEY`, `GIVEMEJOB_GEMINI_DEMO_KEY`,
   `GIVEMEJOB_OPENROUTER_DEMO_KEY`, `GIVEMEJOB_CEREBRAS_DEMO_KEY`.
4. Use only rate-limited, free-tier and billing-disabled credentials. The
   desktop binary cannot keep embedded values secret.

The app builds without demo credentials and users can configure BYOK providers
locally. Code signing is not configured yet; add a Windows signing certificate
before presenting the installer as a trusted commercial distribution.

## Release checklist

1. Update the version in `package.json`, `apps/desktop/package.json`,
   `apps/desktop/src-tauri/tauri.conf.json`,
   `apps/desktop/src-tauri/Cargo.toml` and `pyproject.toml`. Refresh Cargo.lock and uv.lock.
2. Run `pnpm quality:metadata` and `pnpm quality`.
3. Confirm `config/catalog-manifest.json` describes the intended frozen
   catalog. Host its `.sqlite.zst` archive at an HTTPS URL accessible to GitHub
   Actions.
4. Run the [desktop checks](V2_VERIFICATION.md), update the changelog and review
   the screenshots for private information. Merge the release commit into `main`
   and wait for the `Quality` workflow.
5. Run **Actions → Windows release → Run workflow** from `main`.
6. Enter the catalog URL and leave `publish_release` disabled for validation.
   The installed-smoke job checks the installer checksum, installs it on a fresh
   runner and launches it with development tools removed from PATH. It waits
   for both user and library databases.
7. Download the artifacts and complete the acceptance checks below. For publication,
   run again from the verified commit with `publish_release` enabled. Keep
   `prerelease` enabled for preview versions.

The workflow derives the tag from project metadata (for example, `v2.0.0`),
creates it at the selected `main` commit and publishes the NSIS installer,
portable ZIP and `SHA256SUMS.txt`. It refuses to overwrite an existing release.

The following command runs a validation build.

```powershell
gh workflow run windows-build.yml --ref main `
  -f catalog_url=https://example.invalid/catalog-v1.sqlite.zst `
  -f publish_release=false `
  -f prerelease=true
```

Replace the example URL with the real immutable catalog asset URL.

## Local NSIS build

In a clean PowerShell session with no demo keys, verify the frozen archive
and place it where Tauri can bundle it. Run from the repository root.

```powershell
$archive = '.artifacts/catalog/catalog-v1.sqlite.zst'
$manifest = Get-Content -Raw config/catalog-manifest.json | ConvertFrom-Json
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $manifest.archive_sha256) {
    throw 'Unexpected catalog checksum'
}
Copy-Item -LiteralPath $archive -Destination apps/desktop/src-tauri/resources/
pnpm -C apps/desktop tauri build --bundles nsis
Get-FileHash -Algorithm SHA256 apps/desktop/src-tauri/target/release/bundle/nsis/*-setup.exe
```

## Windows acceptance

- **New installation.** On a clean Windows x64 VM with WebView2 and no Rust or Node,
  verify SHA-256 and install the NSIS package. Disconnect networking and start the
  app with both permissions off. Wait for the library to open. Test search, filters,
  matching and reports, then restart and check that the profile persists.
- **Upgrade.** In a second VM snapshot install v1.1, create a test profile and save
  jobs. Close it before installing v2. Check the short onboarding flow, the migrated
  Saved column and `%LOCALAPPDATA%\GiveMeJob!\data\user.pre-v2-backup.sqlite`.
- **Online and file operations.** Reconnect networking, sync selected boards and
  verify that a saved search receives new matches. Check Windows reminder banners,
  the update link, résumé import, .ics export, backup and restore. Test the portable
  ZIP separately with its resources folder. Record the installer hash, Windows build,
  test date and any provider limitations.

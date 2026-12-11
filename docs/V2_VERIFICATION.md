# GiveMeJob! 2.0.0 verification

Local checks on Windows x64, 12 December 2026, branch `V2-GPT`. The [original plan](V2_PLAN.md) records the state at the start of work. The [desktop tour](screenshots/v2/tour.mp4) and [screenshots](screenshots/v2/) come from WebView2 running against the Rust backend.

## Checks performed

| Area | Evidence |
| --- | --- |
| Project quality | `pnpm quality` passed metadata, TypeScript, ESLint, web build, Rust formatting, check and Clippy, Ruff and mypy. Vitest passed 115 tests in 31 files, Rust passed 186 with 10 opt-in tests skipped, and pytest passed 35. |
| Frontend | An injectable desktop adapter exercises consent, search, company filtering, saved searches, comparison, board transitions, reminders, résumé import, document history, market reports, theme and language changes, and backup confirmation. Axe checks use jsdom with contrast disabled. The CSS tests separately measure secondary and placeholder text against theme backgrounds. |
| Live library | The July seed contains 78,719 jobs. A first launch showed 76,092 after deduplication. The release-mode real-world test built a separate library in 11.1 seconds. |
| Live API sync | Both ignored `real_world` tests passed. The eight selected feeds completed in 103.7 seconds with 10,250 additions, 68,177 closures and 19,023 visible listings. This subset included Arbeitnow and Lever Palantir. Counts vary by run. |
| Desktop sync | A separate development profile synced Jobicy, Linear and Stripe manually, adding 862 jobs with no reported failures. The settings view listed 179 sources. A manual GitHub version check returned v1.1.0. |
| Desktop UI | Opened all nine sections and seven settings pages with both UI languages and both themes. Checked the five Insights tabs, compared two jobs, dragged cards, added a note, a reminder and a technical interview, and viewed statistics. A saved search took about 0.40 seconds to display its first row in a development run. |
| Local files | Used Windows file dialogs for both sample résumés, an interview export, JSON and CSV exports and a backup round trip. Verified the iCalendar event, location, start and end. Restore retained seven applications and the previous database. |
| Migration | An isolated user database made from the v1.1 schema at `f7c109d` retained the SQL and Tableau profile, converted two saved jobs to board cards and produced `user.pre-v2-backup.sqlite`. The Rust migration test passed separately. |
| Emmy | A live chat returned an answer. Gemini completed résumé review, tailoring, a cover letter, interview questions, answer feedback and career outlook with sample data. Reopened the stored outlook with its local report. OpenRouter and Groq returned transport errors during these Studio runs. The recorded provider outcomes contain no prompts or keys. |
| Reminders | The background scheduler marked the test reminder notified six seconds after its due time. This confirms the scheduler ran. Delivery of a banner in Windows Notification Center still needs visual confirmation. |
| Packaging | Built NSIS x64 and a portable ZIP. Extracted the NSIS payload, matched its catalog against the manifest and compared the executable with the portable binary. The ZIP integrity check passed. Both workflow files parsed as YAML and the new Windows smoke script passed PowerShell syntax validation. |

The local builds are in `.artifacts/release-2.0.0` with `SHA256SUMS.txt`. These files are excluded from Git. The installer SHA-256 is `86805a104fe51d917740faa98ffd7f1cb6b6d06451184b746bfaa2ff2c6d2127`. This identifies the locally tested package, and a rebuilt installer may differ.

## Product choices

- Keep the configured company board list. Include potentially stale listings in the initial open view with a warning. Keep closed listings searchable through **Freshness → All jobs**. Explain the first-sync reduction before consent.
- Use publication dates for the market chart. Its final week contains the newest posting in the current filter scope. This keeps older offline snapshots meaningful. The application trend uses the current week and the preceding eleven weeks.
- Job sync and release checks start disabled. Enabling one leaves the other unchanged.
- The four Studio attempts prioritize distinct configured providers before retrying another model on an endpoint.

## Reproduce without touching a normal user profile

After [restoring the snapshot](../CONTRIBUTING.md#restore-the-offline-catalog), run the following in a new PowerShell session at the repository root. These data path overrides apply to debug builds. Windows Credential Manager is shared, so leave existing keys unchanged. Use synthetic data for any live AI test.

```powershell
$qa = New-Item -ItemType Directory -Path (Join-Path $PWD ('.tmp/qa-' + [guid]::NewGuid()))
$env:GIVEMEJOB_USER_DATA_PATH = Join-Path $qa.FullName 'user.sqlite'
$env:GIVEMEJOB_DEV_LIBRARY_DIR = $qa.FullName
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $qa.FullName 'webview'
pnpm desktop:dev
```

Run the offline gate from the root with `pnpm quality`. For the additional tests below, supply the unpacked catalog and an internet connection. The tests allocate temporary libraries.

```powershell
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --release --lib -- --ignored real_world --nocapture
```

## Remaining release checks

- The hosted workflow and a clean Windows installation were not run locally. Use the [release checklist](RELEASING.md) to test the unsigned installer, first launch with no development tools, and an upgrade from an installed v1.1.
- Confirm Windows toast visibility and a full scheduled sync interval. The live sync tests used a subset of the available sources.
- Anthropic had no configured key during verification. Its transport still needs a successful live test. The other providers can change model availability independently.
- Document parsing was tested with the repository’s generated PDF and DOCX. Scans and real multi-column documents still require manual checking. Inspect generated materials for unsupported claims.
- A cold full-market report took about 16 seconds in a debug run during local builds. The separate optimized real-world test measured 2.4 seconds for a smaller post-sync library. These are different datasets and build modes.

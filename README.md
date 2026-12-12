<p align="right"><strong>English</strong> · <a href="README.ru.md">Русский</a></p>

<p align="center">
  <img src="apps/desktop/public/brand/mark-160.png" width="80" height="80" alt="">
</p>

<h1 align="center">GiveMeJob</h1>

<p align="center">
  Local-first job discovery and career workspace for Windows.<br>
  <a href="https://github.com/emmzde/GiveMeJob/releases/latest"><strong>Download for Windows</strong></a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/search-light.png">
  <img src="docs/screenshots/search-dark.png" alt="Job search with a selected backend role, its salary, work mode and a 75% profile match broken down by skill">
</picture>

GiveMeJob pulls postings from public job feeds into a local SQLite library, scores each one against your résumé and tracks every application from the first save to an offer. Search, matching, reports and the board work offline. Nothing leaves your PC unless you sync a feed or ask the optional AI assistant for help.

- **One library, six feeds.** Remote roles from Jobicy, Himalayas, Remote OK and Remotive, plus Platsbanken (Sweden) and Работа России (Russia). Add Greenhouse, Lever or Ashby boards for specific employers.
- **Explainable matching.** Every score shows which skills matched, which are missing and which constraints apply. Not enough data means no score, not 0%.
- **Your data stays yours.** Profile, résumés, notes and history live in a local database. Backups and exports are plain files you control.
- **Bring your own AI, or none.** Emmy works with your own Groq, Gemini, OpenRouter, Cerebras, Anthropic or OpenAI-compatible key. The app is fully usable without it.

## Features

| | |
| --- | --- |
| ![Application board with five stages, interview dates and reminders](docs/screenshots/board.png) | ![Salary percentiles, sample size, sources and currencies](docs/screenshots/insights.png) |
| **Applications.** Board and table with Saved, Applied, Interview, Offer and Rejected. Notes, history, reminders, interviews and `.ics` export. | **Insights.** Posting volume, salary percentiles with sample size and currency, breakdowns by role, region and source. |
| ![Profile filled from an imported résumé next to an offline résumé review](docs/screenshots/profile.png) | ![Six public feeds with last batch size, confirmed jobs and next allowed refresh](docs/screenshots/sources.png) |
| **Profile and résumé.** Import PDF, DOCX, TXT or Markdown, review what was extracted, run an offline résumé check. | **Sources and sync.** Per-feed status, partial-response handling and provider rate limits. Scheduled sync is off by default. |

![Emmy answering a job search request with matching roles, salaries and follow-up suggestions, model picker in the composer](docs/screenshots/emmy.png)

**Emmy.** Ask for remote senior backend roles and Emmy searches your local library, returns job cards and suggests follow-up questions. With a custom OpenAI-compatible endpoint, you can switch models below the message box without entering your key again. If the server does not provide a list at `/models`, enter the model ID in Settings.

Also included: saved searches with an inbox for new matches, side-by-side comparison of up to four jobs, a learning plan built from skill gaps, Emmy Studio for résumé tailoring, cover letters and interview practice, English and Russian UI, light and dark themes, and `Ctrl+K` for search and commands.

## Install

Download `GiveMeJob-2.0.1-windows-x64-setup.exe` or the portable ZIP from the [latest release](https://github.com/emmzde/GiveMeJob/releases/latest) and compare its hash with `SHA256SUMS.txt`.

- Windows 10 or 11 x64 (tested on 11) with the WebView2 runtime. The installer fetches WebView2 if it is missing.
- The installer is per-user and needs no admin rights. The portable ZIP must be extracted as a whole, `resources` folder included.
- Both use `%LOCALAPPDATA%\GiveMeJob!\data`. Upgrading from 1.x backs up the old database first and moves your shortlist to **Saved**.
- A new library is empty. Open **Settings → Sources & sync**, pick feeds and press **Sync now**. A full first sync of all six feeds takes about a minute.

The binaries are not code-signed yet, so SmartScreen will warn on first launch.

## How it works

```
apps/desktop/src         React 19, TypeScript, TanStack Query, Zustand, Tailwind CSS 4
apps/desktop/src-tauri   Rust, Tauri 2
  sync/                  feed adapters, rate limits, retries, partial-response rules
  library/               SQLite job library with FTS5 search, dedup, freshness lifecycle
  search/                query builder, facets, cursors, role and skill aliases
  match_score.rs         profile-to-job scoring with per-factor evidence
  resume.rs              PDF, DOCX and text parsing
  emmy/                  AI provider router, credentials, source policy, Studio tasks
  user.rs, backup.rs     user database, schema migrations, backup and restore
tools/, tests/           Python catalog tooling and contract tests
```

The UI never touches the network or the database directly. It calls typed Tauri commands whose responses are validated with Zod. There are two SQLite files: `library.sqlite` holds jobs and can be rebuilt from feeds at any time, `user.sqlite` holds everything personal. API keys go to Windows Credential Manager and never touch either file. Emmy only sends a job's text to an AI provider when the source's terms allow it.

Feed adapters treat provider data defensively. A truncated page, a malformed total or an HTTP 429 never mass-closes jobs. Each source keeps its own cooldown, from 15 minutes for Platsbanken to 6 hours for Remotive and Работа России. Details are in [docs/job-sources.md](docs/job-sources.md).

## Tests

Results for 2.0.1 on Windows 11 x64, 12 December 2026.

| Suite | Result |
| --- | --- |
| Rust (`pnpm quality:rust`) | 273 passed, 0 failed, 18 opt-in tests skipped |
| Frontend (Vitest) | 183 passed in 42 files |
| Python tooling (pytest) | 35 passed |
| Static checks | rustfmt, Clippy with `-D warnings`, `tsc`, ESLint with zero warnings, Ruff, mypy |
| Live sync, all six feeds (2.0.0) | 5,046 jobs in an empty profile, no source errors |
| Packaged app | See the [release notes](https://github.com/emmzde/GiveMeJob/releases/tag/v2.0.1) for Windows installation and portable checks |

The skipped Rust tests hit live APIs, the Windows credential store or a historical catalog, and run only when explicitly enabled. `pnpm quality` runs the whole offline gate.

## Build from source

Requirements: Windows x64, WebView2, Visual Studio C++ Build Tools with the Windows SDK, stable Rust (MSVC), Node.js 24+, pnpm 11.9, Python 3.13 and [uv](https://docs.astral.sh/uv/).

```powershell
pnpm install --frozen-lockfile
uv sync --locked --all-groups
pnpm quality
```

Run the app against a throwaway profile:

```powershell
$dir = Join-Path $env:TEMP "gmj-dev-$([guid]::NewGuid())"
New-Item -ItemType Directory $dir | Out-Null
$env:GIVEMEJOB_USER_DATA_PATH = Join-Path $dir 'user.sqlite'
$env:GIVEMEJOB_DEV_LIBRARY_DIR = $dir
pnpm desktop:dev
```

Build the installer and portable ZIP (needs PowerShell 7 and 7-Zip):

```powershell
pnpm desktop:package:windows
```

See [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/RELEASING.md](docs/RELEASING.md).

## Known limitations

- Windows only. The core is portable Rust, but packaging, notifications and credential storage are Windows-specific for now.
- Unsigned binaries. Expect a SmartScreen prompt until code signing is set up.
- Feeds are samples, not full markets. Remote OK returns about 100 jobs per request, Remotive a few dozen, Работа России only recent changes.
- Scheduled sync and reminders run only while the app is open. There is no background service.
- Scanned PDFs need a text layer. There is no OCR.
- Emmy's live provider calls are covered by local transport tests, not by automated runs against real accounts. Model availability and quotas depend on your provider.
- Insights describe your local library, not the labour market. A fresh library is skewed toward recent postings.

## License

[MIT](LICENSE). Job postings belong to their publishers. Keep source attribution when you share them.

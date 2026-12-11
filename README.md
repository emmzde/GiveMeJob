<p align="right"><strong>English</strong> · <a href="README.ru.md">Русский</a></p>

# GiveMeJob! 2.0

Search jobs on Windows, check how a role fits your résumé, and track each application through interviews and offers. Search, matching, reports and the application board work offline.

![Market overview with weekly postings and salary coverage](docs/screenshots/v2/market.png)

[Watch the 25-second desktop tour](docs/screenshots/v2/tour.mp4) · [Windows releases](https://github.com/emmzde/GiveMeJob/releases) · [Build and test notes](docs/V2_VERIFICATION.md)

## From search to interview

1. **Find an opening.** Filter by company, skill, location, pay, work mode, seniority, employment type, posting date and source. Save a search to receive new matches in your inbox after a sync.
2. **Check fit.** Import a PDF, DOCX, TXT or Markdown résumé. Review the extracted roles, dates, education and skills before copying them into your profile. Compare up to four jobs and inspect each score, missing skills and eligibility constraints.
3. **Track progress.** Drag applications between stages, add notes, set reminders and export interviews to an iCalendar file. The statistics tab shows response rates, median response time and results by source.
4. **Plan your next step.** Explore weekly posting volumes, salary percentiles, sample sizes and the skills requested for your target roles. The learning plan estimates how many jobs would match at least 60% of their listed skills after the first phase.

| Search and match details | Application board |
| --- | --- |
| ![Local search and match factors](docs/screenshots/v2/search.png) | ![Five stages with reminders and interviews](docs/screenshots/v2/board.png) |
| **Résumé and offline review** | **Personal learning plan** |
| ![Imported skills, roles and dates from a sample document](docs/screenshots/v2/resume.png) | ![Gaps and salary comparisons by skill](docs/screenshots/v2/plan.png) |
| **Emmy Studio** | **Sources and sync** |
| ![Résumé review from a configured provider](docs/screenshots/v2/studio.png) | ![Source selection and sync history](docs/screenshots/v2/sources.png) |

The screenshots show the Windows app with a local test profile, sample applications and a real catalog. The interface supports English, Russian and [light mode](docs/screenshots/v2/light.png).

## First launch and privacy

The bundled July 2026 snapshot contains 78,719 listings. The initial library hides duplicates and labels older jobs that may have expired. A sync can reduce the visible count as boards remove listings. For example, Himalayas jobs close after 60 days without confirmation. Select **Freshness → All jobs** to include closed listings.

Automatic job sync and GitHub release checks are separate opt-ins. Manual sync contacts enabled boards and refreshes exchange rates. Supported sources include Greenhouse, Lever, Ashby, Himalayas, Arbeitnow, Remote OK and Jobicy. Add a company board in **Settings → Sources & sync**. Keep the app open to receive reminders and run scheduled syncs.

Emmy is optional. Configure Groq, Gemini, OpenRouter, Cerebras, Anthropic or a compatible custom endpoint under **Settings → Emmy AI**. Windows Credential Manager stores personal keys. AI tasks send the necessary inputs to configured providers, which may include the résumé text, profile, job description and your messages. The router can try another configured provider if a request fails. Check generated text and any unsupported claims before using it.

**Settings → Data** creates and restores local `.gmjbackup` files. Automatic backups retain the seven most recent copies. JSON exports include résumé text and saved documents. CSV exports list applications. Keep these files private. On upgrade from v1, the app backs up the old user database and moves the shortlist to **Saved**.

## Windows installation

Use the NSIS installer or unpack the entire portable ZIP from the [releases page](https://github.com/emmzde/GiveMeJob/releases). Check the version and SHA-256 against the published checksums. The portable executable needs the adjacent `resources` folder. Both formats use `%LOCALAPPDATA%\GiveMeJob!\data`. This branch targets 2.0.0, which may be newer than the published release. Local builds are unsigned.

Press **Ctrl+K** for search and commands, **Ctrl+1…8** for sections, **Ctrl+,** for settings, **Ctrl+E** for Emmy or **?** for the shortcut list.

## Development

Use Windows with WebView2, the Visual Studio C++ build tools, stable Rust, Node.js 24+, pnpm 11.9 and Python 3.13 with uv. React and TypeScript call a Tauri 2 core that owns SQLite, FTS5 search, sync and local persistence. PostgreSQL is only used to create new catalog snapshots.

```powershell
corepack enable
pnpm install --frozen-lockfile
uv sync --locked --all-groups
```

[Restore the offline catalog](CONTRIBUTING.md#restore-the-offline-catalog) before running the app. For an isolated development profile, follow [the verification guide](docs/V2_VERIFICATION.md).

```powershell
pnpm desktop:dev
pnpm quality
```

See [Contributing](CONTRIBUTING.md), [release instructions](docs/RELEASING.md) and the [MIT license](LICENSE).

# Changelog

All notable changes to GiveMeJob! are documented in this file.

## [2.0.0] - 2026-12-12

See the [desktop tour](docs/screenshots/v2/tour.mp4) and
[verification notes](docs/V2_VERIFICATION.md) for this build.

### Added

- English and Russian onboarding, separate network permissions, a command palette,
  keyboard shortcuts, light and dark themes, and seven settings sections.
- A searchable application board with keyboard and drag-and-drop controls,
  a calendar, interactive reporting and local document history.

- Live job library built from the frozen catalog on first launch, with de-duplication,
  `active` / `stale` / `closed` lifecycle and per-posting freshness data.
- Opt-in background sync from public job APIs (Himalayas, Greenhouse, Lever, Ashby,
  Arbeitnow, Remote OK, Jobicy), user-added company boards and daily ECB exchange rates.
- Saved searches with new-match alerts and Windows notifications.
- Application tracking: stages, history, notes, reminders, interviews with .ics export,
  and job-search statistics.
- Resume import from PDF, DOCX and text with skills, experience and education extraction.
- Match v2 with hard/soft skills, constraints and confidence; skill gap analysis with a
  learning plan; market, salary and career reports; recommendations; job comparison.
- Emmy Studio tasks: resume review, tailoring that flags unsupported claims, cover letters,
  interview practice with feedback and career outlook. Anthropic provider support.
- Backups (`.gmjbackup`), restore, automatic daily backups, JSON and CSV export.
- Update check against GitHub releases (opt-in, no automatic install).

### Changed

- User data schema v2 with an automatic migration from v1 and a backup taken first.
- New design tokens (graphite surfaces, one accent, Emmy amber) replace the v1 OLED theme.

### Fixed

- Archived applications appear in the archive, and changing language updates salary formatting.
- Weekly market charts use publication dates, including on an offline snapshot.
- Source counts are grouped in one database pass. Batch changes use one transaction.
- Studio tries alternative configured providers before retrying the same service.
- Restoring a backup refreshes workspace data and respects the saved onboarding state.

## [1.1.0] - 2026-11-26

### Changed

- New OLED-black interface: true-black canvas, grouped cards with notch corners, pill controls, thin display headings and sort tabs.
- UI text uses Segoe UI Variable on Windows; mid-size headings and icon strokes are tuned for 100% display scaling.
- Emmy is now an animated 3D Shiba: breathing, blinking, tail wag, pointer tracking, state animations and petting with hearts.
- New app icon and brand mark built from the Emmy render.
- Job details show the match score as a gauge with a per-factor breakdown.
- Settings regrouped into Emmy & AI, Appearance and Local catalog; quick-setup presets for OpenRouter, Groq, Gemini, Ollama and LM Studio.
- Emmy shows an animated thinking indicator and a round avatar in the titlebar and chat.

### Fixed

- Persistent blur filters and composited layers from entrance animations no longer soften text.
- Detail panel floats over the list on windows narrower than 1180 px instead of squeezing it.

## [1.0.0] - 2026-08-08

### Added

- Offline Windows search across a frozen catalog of 78,719 vacancies.
- Filters, deterministic pagination, shortlist persistence and bilingual UI.
- Candidate profiles with explainable local match scoring.
- Emmy AI assistant with local tool calls, confirmation-gated writes, BYOK credentials and provider fallback.
- NSIS and portable Windows release packaging with SHA-256 checksums.

### Security and privacy

- Search, profiles and saved jobs persist locally.
- AI credentials are stored through Windows Credential Manager.
- External links are validated before opening and provider errors are redacted.

### Known limitations

- Windows binaries are not code-signed and may trigger SmartScreen.
- The bundled catalog is a frozen snapshot and does not update in-app yet.

[1.1.0]: https://github.com/emmzde/GiveMeJob/releases/tag/v1.1.0
[1.0.0]: https://github.com/emmzde/GiveMeJob/releases/tag/v1.0.0

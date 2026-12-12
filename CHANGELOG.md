# Changelog

Notable changes to GiveMeJob. Versions follow [SemVer](https://semver.org/).

## [Unreleased]

### Added

- Model picker in the Emmy composer for a custom OpenAI-compatible endpoint.
  The list is read from the endpoint's `/models`; switching keeps the stored key.

### Fixed

- Chat turns on a custom endpoint timed out after 15 seconds even when the
  model was still answering. A custom connection now gets 45 seconds per
  request and 90 seconds per turn; built-in providers keep the old limits.

- Emmy reported a wrong model id on a custom endpoint as a connection error.
  HTTP 404 from a provider now asks you to check the model and key in settings.
- Emmy dropped valid replies when a model set the mascot to a transient state
  such as `listening` while asking a clarifying question. The state is now
  settled to `idle` and the reply is shown.

## [2.0.0] - 2026-12-12

GiveMeJob 2.0 turns the offline catalog viewer into a career workspace. The
bundled July 2026 snapshot is gone: the app now builds a local library from
job feeds you choose and keeps everything else on your PC.

### Added

- Six public job feeds: Jobicy, Himalayas, Remote OK, Remotive, Platsbanken
  and Работа России. Greenhouse, Lever and Ashby boards can be added one
  employer at a time.
- Per-source sync status: last attempt, last success, received and active
  counts, partial responses and the next allowed refresh. Optional scheduled
  sync runs while the app is open and respects provider limits.
- Saved searches with an inbox for new matches and optional Windows
  notifications.
- Application board and table with five stages, notes, history, reminders,
  interviews, `.ics` export and response statistics.
- Résumé import from text-based PDF, DOCX, TXT and Markdown. Compare up to
  four jobs, inspect each match factor and build a learning plan from the
  skills a target role asks for.
- Insights: posting volume by week, salary samples with currency and sample
  size, breakdowns by role, region and source.
- Emmy Studio: résumé review, tailoring that flags unsupported claims, cover
  letters, interview practice and a career outlook. Anthropic joins Groq,
  Gemini, OpenRouter, Cerebras and OpenAI-compatible endpoints.
- `.gmjbackup` backups with restore, daily automatic backups, JSON and CSV
  export, and an opt-in check for new stable releases.
- English and Russian onboarding, command palette (`Ctrl+K`), keyboard
  navigation, light and dark themes, reduced-motion support.
- `--check-installation` self-test for the packaged executable.

### Changed

- New installs start with an empty library and Jobicy preselected. No job
  archive, employer list or shared AI key ships with the installer, which
  drops from about 350 MB to 14 MB.
- Posting, import and verification times are tracked separately. A job
  missing from a partial response is no longer treated as closed.
- User data moves to schema v2. The migration backs up the v1 database first
  and keeps the profile and shortlist, which become cards in **Saved**.
- Emmy only sends job text to an AI provider for sources whose terms allow it
  (Jobicy and Platsbanken).

### Fixed

- Работа России sync no longer fails when a time window has no changes. The API
  returns `"results":{}` for empty windows, which was treated as a broken response.
- Missing evidence no longer shows up as a measured 0% match.
- Restore refuses a newer, unsupported schema and keeps earlier
  pre-restore copies instead of overwriting them.
- Truncated or filtered AI responses are rejected instead of shown as
  finished drafts.
- Deduplication no longer merges postings for different locations or roles.
- Archived applications stay reachable, weekly charts use publication dates
  and salary formatting follows the UI language.
- Tailwind only scans frontend sources, so the CSS build no longer depends on
  unrelated files in the checkout.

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

[2.0.0]: https://github.com/emmzde/GiveMeJob/releases/tag/v2.0.0
[1.1.0]: https://github.com/emmzde/GiveMeJob/releases/tag/v1.1.0
[1.0.0]: https://github.com/emmzde/GiveMeJob/releases/tag/v1.0.0

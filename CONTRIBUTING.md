# Contributing

Thanks for taking an interest in GiveMeJob! Keep changes focused and explain
the user-visible outcome in the pull request.

## Setup

Use Node.js 24+, pnpm 11.9, stable Rust, Python 3.13 and `uv`.

```powershell
pnpm install --frozen-lockfile
uv sync --locked --all-groups
pnpm quality
```

For local work, launch with [isolated debug databases](README.md#build-from-source).
A fresh library is valid and needs no PostgreSQL or archive. Only historical
catalog-export tasks need a developer PostgreSQL database in an untracked
`.env`. Never mix personal credentials with test profiles.

## Clean generated files

Close the desktop app and stop any running build or dev server. From the
repository root, clear Rust build output with Cargo.

```powershell
cargo clean --manifest-path apps/desktop/src-tauri/Cargo.toml
```

You can also remove both `node_modules` directories, `.venv`, `apps/desktop/dist`,
`apps/desktop/src-tauri/gen`, and old test output or installers under `.artifacts/`.
Reinstall dependencies with `pnpm install --frozen-lockfile` and
`uv sync --locked --all-groups`. Vite and Tauri regenerate their build outputs.
Keep `.env`, local work, and the verified archive under `.artifacts/catalog/`.
You can remove the unpacked `catalog-v1.sqlite` and the copy of the archive
staged in `apps/desktop/src-tauri/resources/` until you need them again.

## Restore the offline catalog

This section is optional and only for historical performance tests. Use an
authorized retained archive in `.artifacts/catalog/`. Current installers and
portable builds do not include it. If the unpacked database is missing, the
following commands verify both inputs against `config/catalog-manifest.json`.
Do not redistribute the archive or substitute live rows for this fixed corpus.

```powershell
$directory = '.artifacts/catalog'
$manifest = Get-Content -Raw -LiteralPath 'config/catalog-manifest.json' | ConvertFrom-Json
$archive = Join-Path $directory $manifest.archive_file
$catalog = Join-Path $directory $manifest.sqlite_file
$temporary = "$catalog.tmp"

if ((Get-FileHash -LiteralPath $archive -ErrorAction Stop).Hash -ne $manifest.archive_sha256) {
    throw 'Catalog archive checksum mismatch.'
}

@'
import sys
import zstandard

with open(sys.argv[1], "rb") as source, open(sys.argv[2], "wb") as target:
    zstandard.ZstdDecompressor().copy_stream(source, target)
'@ | uv run --locked python - $archive $temporary

if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $temporary -ErrorAction Stop).Hash -ne $manifest.sqlite_sha256) {
    throw 'Catalog extraction failed or the SQLite checksum did not match.'
}
Move-Item -LiteralPath $temporary -Destination $catalog -ErrorAction Stop
```

To use this database only in a debug run, set
`$env:GIVEMEJOB_CATALOG_PATH = (Resolve-Path -LiteralPath $catalog).Path`.
Use a fresh, isolated profile. Never stage the snapshot in public builds.
See [release requirements](docs/RELEASING.md) for packaging.

## Pull requests

- Add or update tests for behavior changes.
- Keep all five project versions aligned; `pnpm quality:metadata` checks them.
- Follow `docs/design-tokens.css` for visual work. Do not introduce new visual values
  or generic framework accents outside the documented tokens.
- Do not commit generated installers, catalog archives, temporary screenshots,
  credentials or local databases.
- Run `pnpm quality` before requesting review.

Never place provider keys in source, fixtures, logs, issue reports or pull
requests. Use obvious placeholders in tests.

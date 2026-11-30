# GiveMeJob redesign QA

Date: 2026-09-05

## Scope and visual target

Restyle the existing Windows application using the supplied Syntrix reference while preserving GiveMeJob's workflows. This is a visual adaptation, not a replacement with the reference's chat product.

- Source visual truth: `.artifacts/redesign/reference.png` (1200 × 900). Original: `C:/Users/Emil/AppData/Local/Temp/codex-clipboard-399545b1-0ade-4310-8c5a-9630fd7e089c.png`.
- Implementation: `http://127.0.0.1:5173`, existing React/Tauri application in the Codex in-app browser.
- Main evidence: `.artifacts/redesign/dashboard-1440.png` (1440 × 900 CSS-pixel screenshot).
- State: Russian, dark theme, initial search dashboard, filters and details closed, first result selected for keyboard actions.
- Additional evidence: `profile-1440.png`, `emmy-1440.png`, `compact-720.png`, `text-4k.png`, `welcome-1538.png` in `.artifacts/redesign/`.

The source contains a decorative outer canvas and a roughly 1070 × 770 application frame. Comparison excludes the outer lime/purple canvas and judges the app-owned regions at their relative scale. Native default dimensions remain 1440 × 900. Product-specific copy, window controls, catalogue results, existing brand and Emmy mascot are intentional differences. The hero is shorter than the reference to keep search results visible.

## Comparison and fixes

The source and final dashboard capture were opened together in one image comparison input. Main composition, sidebar, hero, search surface, action cards and result rows were inspected. The focused `text-4k.png` capture additionally verifies the rendered type treatment at a 3840 × 2160 viewport. No rasterized text is used in controls, headings, forms or results.

1. **P1, initial state:** existing first-result selection automatically opened details and hid the dashboard. First selection now keeps details closed while retaining keyboard selection. Explicit row activation opens details; an already open Emmy panel is preserved. Regression tests cover both cases.
2. **P2, narrow filter drawer:** the old screen animation retained a transform/filter containing block and doubled the drawer offset. Removed these effects. At 960 × 620 the drawer was rechecked at x=232, y=72, width=300, with no document overflow.
3. **P2, inherited visual rules:** old global overrides disabled all shadows and forced 8px radii. Removed these rules so shared tokens, subtle card depth and rounded controls apply consistently.
4. **P2, typography:** removed blur/scale animations from text-bearing panels, headings, results, command palette and Emmy text. Removed forced variable-weight overrides from page titles; normal browser glyph rendering and local Cyrillic/Latin fonts remain enabled.
5. **P2, increased scale:** the fixed minimum app height could clip controls in a small CSS viewport. The shell now follows the viewport; the workspace gains vertical scrolling on short screens. Checked 720 × 450 and 480 × 310, representing reduced CSS space under magnification. The document stays within viewport width and bottom navigation remains accessible.
6. **P2, image integration:** the initial generated orb had a visible surrounding disk. Clipped the supplied raster to its sphere boundary and reduced the atmospheric background intensity. The final recapture has no surrounding disk.

All these fixes were followed by fresh browser observations. The final source/dashboard comparison found no remaining actionable P0/P1/P2 issues.

## Required fidelity surfaces

- **Typography:** local Inter Variable for Cyrillic and Latin, Manrope for the existing wordmark. Font loading was confirmed through `document.fonts.ready` and both script checks. No CSS blur or scale remains on the inspected text. Heading wrapping, form labels and supporting copy were reviewed in both themes.
- **Spacing:** narrow left navigation, rounded inset content area, centered hero, large search control and three functional cards follow the reference. Catalogue rows use the remaining space. Filter/detail panels preserve their working layouts.
- **Color:** charcoal `#181b22`, slate `#21242d` / `#24272f`, turquoise `#95e5df`, subtle outlines and generated ambient light. Light theme has coordinated pale surfaces and dark text. Existing token contrast checks pass.
- **Images:** generated high-resolution sphere and atmosphere share the reference's cyan/glass direction. Existing product branding, icon library and Emmy mascot are retained. Text and interface icons remain independently rendered.
- **Content:** all new application copy is translated into Russian and English. Reference-only chat, subscriptions and generator controls were not introduced into the job-search application.

## Functional verification

- Browser: filter toggle, checkbox and active chip, search submission, opening/closing job detail, saving a job and opening shortlist, creating/cancelling a profile form, retaining its draft across navigation, theme switching, Emmy opening and mock message/comparison, command palette navigation, welcome RU/EN and entering the workspace.
- `pnpm quality:frontend`: typecheck, lint, **42 test files / 183 tests passed**, production web build passed.
- `git diff --check`: passed.
- Fresh browser console: no warnings or errors.

Browser preview uses the existing development fixture. Its catalogue, profile, shortlist and Emmy data are simulated; search payload semantics and native integration contracts are covered by the existing tests. Native window action bindings and backend code were preserved. Actual monitor-to-monitor Windows DPI switching was not exercised.

## Resolution and density notes

- Default desktop: 1440 × 900; native minimum: 960 × 620.
- Small CSS viewports: 720 × 450 and 480 × 310. The 720 capture is 719 × 450 due to browser capture rounding.
- High-resolution layout: 3840 × 2160; focused text capture 444 × 119. Inspected computed text style: local Inter, `filter: none`, `transform: none`, `zoom: 1`.
- Welcome: 1538 × 698 CSS viewport, devicePixelRatio 1.25; saved screenshot is 1538 × 697 after browser normalization.
- Screenshots are normalized by the browser tool to CSS pixels. Small viewport checks validate reflow rather than claiming a direct browser zoom or every possible hardware DPI configuration.

## Follow-up polish

No blocking design findings remain. Native monitor DPI changes can be checked on the user's actual display setup if further tuning is needed.

final result: passed

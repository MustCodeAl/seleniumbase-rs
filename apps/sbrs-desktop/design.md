# SeleniumBase Commander Desktop Design Spec

## Design Read & Dials

Reading this as: desktop browser-automation workbench for QA and Rust automation engineers running `seleniumbase-rs`, in a calm utilitarian system-native style, dial `ENERGY 1 / RHYTHM 2 / MOTION 1`.

- **ENERGY 1 (Calm):** Engineers read test names, CSS/XPath selectors, TypeScript code, and live stderr streams. Quiet neutral surfaces keep attention on the active script and run output instead of chrome.
- **RHYTHM 2 (Consistent shell, task-specific pane layouts):** The top header, workspace selector, and primary tab bar stay uniform across all five tabs, while each tab arranges panes for its specific job (Commander 38%/62% target list + options; Behave single column; Case Plans and Recorder 42%/58% split; Script Studio 60%/40% editor + live console in TypeScript mode, and full-width editable step table + paired export/console in Step Replay mode).
- **MOTION 1 (Hover and disclosure feedback only):** Interactive controls provide crisp hover, active, and focus changes without ambient loops or pulsing dots. Disclosure chevron rotation runs only under `@media (prefers-reduced-motion: no-preference)`.
- **Identity motif:** Crisp 1px framed work panes on a subtly recessed canvas, paired with a single deep-teal primary accent (`#0f766e` light / `#2dd4bf` dark) reserved for the active tab underline, brand square (`SB`), primary run buttons, and focus outlines.

## Measured `:root` CSS Tokens

Extracted from `apps/sbrs-desktop/src/styles.css` with two WCAG contrast upgrades (`--pass-light` tightened from `#15803d` to `#146c35` so green badges pass 4.5:1 on `--surface-alt`, plus `--border-strong` for >= 3:1 WCAG 1.4.11 interactive control boundaries and `--info` for console info lines).

```css
:root {
  color-scheme: light dark;

  /* Core neutral surfaces & ink */
  --bg-light: #f6f8fa;
  --bg-dark: #0e1318;
  --surface-light: #ffffff;
  --surface-dark: #161d24;
  --surface-alt-light: #eef2f6;
  --surface-alt-dark: #1e2731;
  --text-light: #161b22;
  --text-dark: #ecf2f8;
  --muted-light: #4b5563;
  --muted-dark: #9ba7b4;

  /* Borders: hairline dividers + WCAG 1.4.11 control edges */
  --border-light: #d0d7de;
  --border-dark: #2c3744;
  --border-strong-light: #6e7781;
  --border-strong-dark: #637487;

  /* Single brand accent */
  --accent-light: #0f766e;
  --accent-dark: #2dd4bf;
  --accent-hover-light: #0c5d57;
  --accent-hover-dark: #5eead4;
  --accent-fg-light: #ffffff;
  --accent-fg-dark: #07221f;

  /* Semantic status tones */
  --pass-light: #146c35;
  --pass-dark: #4ade80;
  --fail-light: #b91c1c;
  --fail-dark: #f87171;
  --warn-light: #92400e;
  --warn-dark: #fbbf24;
  --info-light: #1d4ed8;
  --info-dark: #60a5fa;

  /* Console surface (dark in both themes for log legibility) */
  --console-bg: #0d1117;
  --console-text: #e6edf3;
  --console-info: #93c5fd;
  --console-warn: #fbbf24;
  --console-error: #f87171;
  --console-meta: #2dd4bf;
}
```

## Verified Contrast Ratios (WCAG 2.1 AA)

Computed with `antislop-human/contrast-check.py` (normal text requires >= 4.5:1; interactive boundaries require >= 3.0:1).

| Pairing | Mode | Ratio | Standard | Result |
|---|---|---|---|---|
| `--text` (`#161b22`) on `--surface` (`#ffffff`) | Light | 17.30:1 | 4.5:1 | PASS |
| `--text` (`#161b22`) on `--bg` (`#f6f8fa`) | Light | 16.25:1 | 4.5:1 | PASS |
| `--muted` (`#4b5563`) on `--surface-alt` (`#eef2f6`) | Light | 6.72:1 | 4.5:1 | PASS |
| `--accent` (`#0f766e`) on `--surface` (`#ffffff`) | Light | 5.47:1 | 4.5:1 | PASS |
| `--accent-fg` (`#ffffff`) on `--accent` (`#0f766e`) | Light | 5.47:1 | 4.5:1 | PASS |
| `--accent-fg` (`#ffffff`) on `--accent-hover` (`#0c5d57`) | Light | 7.72:1 | 4.5:1 | PASS |
| `--pass` (`#146c35`) on `--surface-alt` (`#eef2f6`) | Light | 5.79:1 | 4.5:1 | PASS |
| `--fail` (`#b91c1c`) on `--surface-alt` (`#eef2f6`) | Light | 5.75:1 | 4.5:1 | PASS |
| `--warn` (`#92400e`) on `--surface-alt` (`#eef2f6`) | Light | 6.30:1 | 4.5:1 | PASS |
| `--info` (`#1d4ed8`) on `--surface` (`#ffffff`) | Light | 6.70:1 | 4.5:1 | PASS |
| `--border-strong` (`#6e7781`) on `--surface` (`#ffffff`) | Light | 4.55:1 | 3.0:1 | PASS |
| `--text` (`#ecf2f8`) on `--surface` (`#161d24`) | Dark | 15.08:1 | 4.5:1 | PASS |
| `--text` (`#ecf2f8`) on `--bg` (`#0e1318`) | Dark | 16.55:1 | 4.5:1 | PASS |
| `--muted` (`#9ba7b4`) on `--surface-alt` (`#1e2731`) | Dark | 6.17:1 | 4.5:1 | PASS |
| `--accent` (`#2dd4bf`) on `--surface` (`#161d24`) | Dark | 9.13:1 | 4.5:1 | PASS |
| `--accent-fg` (`#07221f`) on `--accent` (`#2dd4bf`) | Dark | 8.97:1 | 4.5:1 | PASS |
| `--accent-fg` (`#07221f`) on `--accent-hover` (`#5eead4`) | Dark | 11.29:1 | 4.5:1 | PASS |
| `--pass` (`#4ade80`) on `--surface-alt` (`#1e2731`) | Dark | 8.67:1 | 4.5:1 | PASS |
| `--fail` (`#f87171`) on `--surface-alt` (`#1e2731`) | Dark | 5.46:1 | 4.5:1 | PASS |
| `--warn` (`#fbbf24`) on `--surface-alt` (`#1e2731`) | Dark | 9.05:1 | 4.5:1 | PASS |
| `--info` (`#60a5fa`) on `--surface` (`#161d24`) | Dark | 6.69:1 | 4.5:1 | PASS |
| `--border-strong` (`#637487`) on `--surface` (`#161d24`) | Dark | 3.54:1 | 3.0:1 | PASS |
| `--console-text` (`#e6edf3`) on `--console-bg` (`#0d1117`) | Both | 16.02:1 | 4.5:1 | PASS |
| `--console-info` (`#93c5fd`) on `--console-bg` (`#0d1117`) | Both | 10.49:1 | 4.5:1 | PASS |
| `--console-warn` (`#fbbf24`) on `--console-bg` (`#0d1117`) | Both | 11.34:1 | 4.5:1 | PASS |
| `--console-error` (`#f87171`) on `--console-bg` (`#0d1117`) | Both | 6.84:1 | 4.5:1 | PASS |

## Surface Elevation, Typography, Spacing, and Radii

- **Surface elevation:** Three flat steps (`--bg` canvas -> `--surface` framed panes -> `--surface-alt` recessed pills, secondary buttons, and sticky table headers). Zero drop shadows and zero glassmorphism; 1px borders carry separation so dense developer panels stay crisp on retina and non-retina displays.
- **Typography:**
  - UI sans: `-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif` at `14px` (`line-height: 1.45`). Chosen so the Tauri desktop app matches host OS legibility without shipping webfont payload.
  - Code & selectors: `ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, monospace` at `12.5px` to `13px` (`line-height: 1.5`). Used strictly for paths, code editors, selectors, and console output, never for display headings.
  - Headings: `h1` `clamp(16px, 2vw, 18px)` weight `650`; `h2` `15px` weight `600`; `h3` `13px` weight `600` (`--muted`).
- **Spacing scale:** `4px` (tight badge/field gap), `6px` (list items, compact controls), `8px` (button groups, filter bars), `10px` (header rows, option grids), `12px` (pane internal stack, console padding), `14px` (pane padding), `16px` (grid gutters, main vertical padding), `20px` (horizontal page gutter; tightens to `12px` below `640px`).
- **Border radii:** `4px` (compact status/kind badges), `6px` (buttons, inputs, selects, textareas, console, cards), `8px` (top-level panes, brand badge, dialogs). No pill-shaped buttons or inputs.

## Responsive Breakpoints & Reflow States

Three explicit width bands prevent stretched stacks or crammed columns:

1. **Wide desktop (`> 960px`):** Two-column workspaces (`commander-grid`, `split-grid`, Script Studio TS mode `minmax(0, 1.35fr) minmax(300px, 0.9fr)`, Script Studio Step Replay bottom pair for Export + Live Console). Full-width editable Step Table with sticky headers.
2. **Medium / small desktop (`640px` to `960px`):** Primary split grids collapse to 1 column while multi-field option bars and Script Studio toolbar stay horizontal with `flex-wrap`.
3. **Narrow / compact (`<= 640px`):** Horizontal gutters reduce from `20px` to `12px`, workspace bar and toolbar stack cleanly, all interactive controls enforce `min-block-size: 44px` touch targets, and the Step Replay table uses a CSS container query (`@container (width < 600px)`) to reflow each step row into a vertical labeled card with zero horizontal overflow.

## Keyboard, Focus, and Accessibility Rules

- **Pointer affordance:** Base CSS sets `cursor: pointer` once across native controls (`a[href]`, `button`, `summary`, `select`, `label[for]`, checkbox/radio labels, `[role="tab"]`) and `cursor: not-allowed` on `:disabled` / `[aria-disabled="true"]`.
- **Focus indicator:** `:focus-visible` renders `outline: 3px solid var(--accent); outline-offset: 2px;` on every interactive control and scrollable region (`tabindex="0"`). Never stripped without a higher-contrast replacement.
- **ARIA tabs:** Both the top-level navigation (`#app-tablist`) and Script Studio's mode switcher (`#studio-mode-tablist`) use native `<button role="tab">`, `aria-selected`, roving `tabindex`, `ArrowLeft`/`ArrowRight`/`Home`/`End`, `hidden="until-found"`, and `beforematch`. Active tabs show both color and a 3px border underline (`::after`) so selection survives forced-colors mode.
- **Code editor keyboard exit:** Pressing `Tab` inside the Script Studio code editor inserts two spaces (`Shift+Tab` outdents), while pressing `Escape` arms focus release so the next `Tab` exits cleanly without trapping keyboard users (WCAG 2.1.2). `Ctrl+Enter` / `Cmd+Enter` starts the script.
- **Status signaling:** Every step status (`pending`, `running`, `passed`, `skipped`, `failed`) and console severity (`INFO`, `WARN`, `ERROR`) prints an explicit text label alongside its border/ink token, never color alone.

## Script Studio Layout Direction

Script Studio lives as the fifth top-level tab (`Script Studio`) beside Commander, Behave, Case Plans, and Recorder & Logs.

- **Shared toolbar:** Houses the mode tablist (`TypeScript / JS` vs. `Step Replay`) on the left and shared browser execution options (`Headless` checkbox, optional `Browser` select, optional `Timeout (s)` input) on the right so both modes run against identical browser settings without duplicating controls.
- **TypeScript / JS mode:**
  - Left column: Monospace `<textarea>` code editor preloaded with an editable `sbrs.open("https://example.com")` starter script, `Run Script` and `Stop` controls in the pane header, keyboard hint, and a collapsible native `<details>` quick reference covering the `SbrsApi` methods in `src/sbrs.d.ts`.
  - Right column: Shared Live Console Output pane with severity-coded lines (`info`, `warn`, `error`), explicit status badge (`Idle`, `Running`, `Passed`, `Cancelled`, `Error`), descriptive empty state, inline error banner, and `Clear` button.
- **Step Replay mode:**
  - Source import pane: Format selector (`Auto`, `Recorder JSON`, `Selenium IDE (.side)`, `Playwright`, `Python SeleniumBase`), multiline source input, `Parse & Preview Steps` button with loading feedback, detected-format readout, and parser warnings list.
  - Editable Step Table pane: Full-width semantic table (`#`, `Action`, `Target / Selector`, `Value`, `Status`) with inline inputs that edit the live `Step` IR (`selector`/`url` and `value`/`text`/`key`/`durationMs`), `Run Steps` and `Stop` buttons, live status badges (`pending`, `running`, `passed`, `skipped`, `failed`) with elapsed milliseconds and error/skip notes, and explicit empty/loading/error states.
  - Bottom pair: Rust Export pane (`Export BaseCase`, `Export sb_cdp`, generated code block, `Copy Rust` button with live confirmation) paired side-by-side with the Live Console Output pane so step logs stay visible during replay.

## Architectural Decision Reasons (R-31)

- **Deep teal accent (`#0f766e` / `#2dd4bf`):** Carries the existing Commander brand identity while clearing 5.4:1 contrast in light mode and 8.9:1 in dark mode.
- **Dark console in both themes (`#0d1117`):** Matches developer terminal expectations and keeps `info`, `warn`, and `error` log levels above 6.8:1 contrast without separate light-console color math.
- **Two-column TS mode vs. full-width Step Table:** TypeScript code and streaming logs benefit from side-by-side viewing, whereas a five-column editable step table needs horizontal width to keep selector and value inputs legible.
- **Native `<details>` for `sbrs` API reference:** Keeps the editor primary while giving one-click keyboard-accessible method documentation with zero custom modal overhead.
- **Separate `src/script_studio.js` module:** Isolates Script Studio state, IPC handlers, and DOM rendering from Commander/Behave logic so every production file in `apps/sbrs-desktop/src/` stays within the 450-line budget.

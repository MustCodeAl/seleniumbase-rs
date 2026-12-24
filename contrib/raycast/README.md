# SeleniumBase Rust Raycast Extension

Raycast extension for controlling local `sbrs` and `sbrs-mcp` binaries from macOS or Windows without shell interpolation.

## Commands

| Command | Entrypoint | Description |
| --- | --- | --- |
| Open Browser DevTools | `src/open-devtools.tsx` | Launch `sbrs devtools` with browser selector (Chrome, Chromium, Brave, Edge, Opera, Vivaldi, Firefox, Safari via `sbrs open`), proxy preset (None, Burp, ZAP, mitmproxy, Custom), start URL, port, and visible or headless mode. |
| Run Tests & Scenarios | `src/run-tests.tsx` | Discover Cargo tests (`sbrs test --list`) and JSON scenario files in the configured workspace, run them with live toast feedback, and inspect stdout/stderr in a detail view. |
| Inspect Latest Failure Logs | `src/inspect-logs.tsx` | Browse screenshots, HTML page source, console logs, and HAR captures under `<workspace>/latest_logs` with Quick Look, Reveal in Finder, and Copy Path actions. |
| Manage Plugins | `src/manage-plugins.tsx` | List built-in, installed, and community catalog plugins (`sbrs plugin list`, `search`, `audit --all --json`), inspect declared capabilities and risk tiers, and enable, disable, install, or uninstall user plugins. |
| MCP Server Status & Config | `src/mcp-status.tsx` | Probe and start the local `sbrs-mcp` HTTP endpoint, list all detected MCP clients (`sbrs-mcp clients`), run `sbrs-mcp install`, and copy `mcpServers` JSON snippets for Raycast, Cursor, Claude Desktop, Claude Code, and Antigravity. |

## Prerequisites

1. Install `sbrs` and `sbrs-mcp` (for example via Homebrew, `cargo install`, or a release archive) so they are available on `PATH`, or note their absolute paths.
2. Install Node.js 20+ and the Raycast desktop app.

## Setup & Development

```bash
cd contrib/raycast
npm install
npm run dev
```

After `npm run dev` registers the extension in Raycast:

1. Open Raycast Settings -> Extensions -> **SeleniumBase Rust**.
2. Optionally set:
   - **sbrs Binary Path** (`sbrsPath`) if `sbrs` is not on your default PATH.
   - **sbrs-mcp Binary Path** (`sbrsMcpPath`) if `sbrs-mcp` lives in a different directory.
   - **Default Workspace Directory** (`defaultWorkspace`) pointing at your SeleniumBase Rust project containing Cargo tests, scenario files, and `latest_logs/`.
   - **Default Proxy Preset** (`defaultProxyPreset`) for DevTools and test runs.

## Verification Scripts

```bash
npm run typecheck   # TypeScript strict check (tsc --noEmit)
npm run lint        # Raycast manifest and ESLint checks (ray lint)
npm run build       # Production Raycast bundle (ray build -e dist)
npm test            # Node unit tests for argument builders and CLI parsers
```

## Security Model

All child processes use `node:child_process` `execFile` or `spawn(..., { shell: false })` with explicit argument arrays and timeouts. User inputs (URLs, ports, proxy addresses, plugin names, and test filters) are validated before invocation and never interpolated into a shell string.

## Registering `sbrs-mcp` in Raycast AI

You can also register `sbrs-mcp` directly from the CLI:

```bash
sbrs-mcp install raycast --print
sbrs-mcp install raycast
```

Then open **Manage MCP Servers** in Raycast and run **Import MCP Servers** on `~/.config/raycast/mcp-config.json` (or paste the `--print` snippet after choosing **Show Config File in Finder**).

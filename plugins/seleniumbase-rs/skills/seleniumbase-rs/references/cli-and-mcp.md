# `sbrs` CLI and `sbrs-mcp` Reference (`v0.18.0`)

## Installing the Binaries

```bash
# Homebrew (macOS / Linux)
brew install MustCodeAl/tap/sbrs

# mise
mise use -g sbrs@0.18.0

# Cargo (Rust 1.100+)
cargo install --git https://github.com/MustCodeAl/seleniumbase-rs --tag v0.18.0 seleniumbase-rs-cli --locked
```

Binaries installed: `sbrs`, `sbrs-mcp`, and `sbrs-dev`.

## Key `sbrs` Commands

| Group | Commands |
| --- | --- |
| Page commands | `sbrs open <url>`, `sbrs smoke <url> --assert-text "..."`, `sbrs run-scenario --file scenario.json`, `sbrs devtools` |
| Tests | `sbrs test`, `sbrs test --watch`, `sbrs test --nextest --rerun-failures 2`, `sbrs test --html report.html --junit report.xml` |
| Record & replay | `sbrs mkrec` (`--sb-cdp`, `--gherkin`, `--rec-script`), `sbrs replay <file>`, `sbrs trace show <trace.zip>` |
| Importers & generators | `sbrs import-playwright`, `sbrs import-puppeteer`, `sbrs import-python`, `sbrs mkfile`, `sbrs mkdir`, `sbrs mkchart`, `sbrs mkpres` |
| Plugins | `sbrs plugin list`, `sbrs plugin info <name>`, `sbrs --plugin shield open <url>`, `sbrs plugin run <task> --input in.json` |
| Drivers, Grid & UC | `sbrs install chromedriver`, `sbrs grid-hub`, `sbrs grid-node`, `sbrs patch-chromedriver`, `sbrs patch-chrome` |
| Diagnostics & TUI | `sbrs doctor`, `sbrs info`, `sbrs commander`, `sbrs behave-gui`, `sbrs caseplans` |

## `sbrs-mcp` Server Modes

| Mode (`--server`) | Purpose |
| --- | --- |
| `cdp` (recommended) | Driverless Pure CDP browser control (navigate, click, type, screenshots, accessibility, network, console, storage) |
| `driver` | WebDriver `Driver` MCP toolset |
| `sb` | WebDriver `BaseCase` MCP toolset |
| `dev` | Offline developer tools (13 default): `find_api`, `parity_lookup`, `python_to_rust`, `scaffold`, `scaffold_plugin`, `cli_help`, `list_plugins`, `plugin_info`, `install_driver`, `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check` |

## Registering `sbrs-mcp` Across 46 AI Clients

```bash
# List all 46 supported clients, detected config paths, and audit installations
sbrs-mcp clients
sbrs-mcp audit

# Register both browser (cdp) and dev MCP servers
sbrs-mcp install antigravity
sbrs-mcp install claude
sbrs-mcp install codex
sbrs-mcp install gemini cursor vscode zed

# Project-scoped install where supported (writes .agents/mcp_config.json for Antigravity, .mcp.json for Claude Code)
sbrs-mcp install antigravity --scope project

# Verify binaries and client configs
sbrs-mcp doctor
```

### Antigravity MCP Config Paths

- Global (App, IDE, `agy` CLI, IDE extensions): `~/.gemini/config/mcp_config.json`
- Workspace (App, IDE, `agy` CLI, Antigravity SDK): `.agents/mcp_config.json`

## Vibe-Coding Loop with `sbrs-mcp`

1. Start your local web server.
2. Drive the live page with the `cdp` MCP server to inspect DOM state, console errors, network responses, screenshots, and accessibility violations.
3. Call `find_api` or `parity_lookup` on the `dev` MCP server to confirm exact Rust method signatures.
4. Write the Rust test using `sb_cdp: SbCdp` or `sb: Sb` with retrying assertions.
5. Run `sbrs test` (or `cargo test`) and verify green without blind sleeps.

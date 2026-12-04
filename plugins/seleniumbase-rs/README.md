# SeleniumBaseRust Agent Plugin

Official agent plugin and skill bundle for [SeleniumBaseRust](https://github.com/MustCodeAl/seleniumbase-rs) (`v0.16.0`).

It packages:

- **Skill (`seleniumbase-rs`)**: Idiomatic Rust browser automation with Pure CDP (`seleniumbase-rs-cdp`), WebDriver (`BaseCase`), `testing`/`bdd` fixtures, `sbrs` CLI, `sbrs-mcp`, `seleniumbase-rs-stealth`, `seleniumbase-rs-plugins`, and `seleniumbase-rs-playwright`.
- **MCP servers (`sbrs-mcp`)**: Live driverless Chrome control (`--server cdp`) and offline Rust API/parity/failure diagnostics (`--server dev`).
- **Guardrail rule**: Prevents common hallucinations such as `get_*` getters, extra `tokio`/`thirtyfour` dependencies, and blind sleeps.

## Prerequisites

Install the `sbrs` and `sbrs-mcp` binaries (macOS, Linux, or Windows):

```bash
# Homebrew (macOS / Linux)
brew install MustCodeAl/tap/sbrs

# mise
mise use -g sbrs@0.16.0

# Cargo (Rust 1.100+)
cargo install --git https://github.com/MustCodeAl/seleniumbase-rs --tag v0.16.0 seleniumbase-rs-cli --locked
```

## Install

### Google Antigravity (App, IDE, CLI)

```bash
agy plugin install https://github.com/MustCodeAl/seleniumbase-rs/tree/main/plugins/seleniumbase-rs
```

### Claude Code

```bash
claude plugin marketplace add MustCodeAl/seleniumbase-rs
claude plugin install seleniumbase-rs@seleniumbase-rs
```

### OpenAI Codex

Import the repository marketplace (`.agents/plugins/marketplace.json`) or install from a local clone:

```bash
git clone https://github.com/MustCodeAl/seleniumbase-rs.git
```

Codex discovers `.agents/plugins/marketplace.json` and `plugins/seleniumbase-rs/.codex-plugin/plugin.json` automatically when added as a marketplace or workspace plugin.

### Skill only (all Agent Skills clients)

```bash
npx skills add MustCodeAl/seleniumbase-rs
```

## Documentation

- Docs site: https://mustcodeal-seleniumbase-rs.docs7.io
- Agent index: https://mustcodeal-seleniumbase-rs.docs7.io/llms.txt
- MCP setup (all 27 clients): https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/mcp/server

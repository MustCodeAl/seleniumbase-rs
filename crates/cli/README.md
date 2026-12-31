# seleniumbase-rs-cli

Command-line tools (`sbrs`, `sbrs-mcp`, and `sbrs-dev`) for [seleniumbase-rs](https://github.com/MustCodeAl/seleniumbase-rs).

Keeping the CLI in its own workspace crate keeps parser, completion, and installer dependencies out of projects that depend only on the `seleniumbase-rs` library.

## Binaries

| Binary | Purpose |
| --- | --- |
| `sbrs` | 112 browser, testing, recorder, importer, driver-management, trace, and diagnostic commands |
| `sbrs-mcp` | Model Context Protocol server (`cdp`, `driver`, `sb`, `dev`), CLI client (`tools`, `call`, `batch`), and 46-client installer (`install`, `uninstall`, `clients`, `repair`, `upgrade`, `audit`) powered by `mcp-dock-lib-rs` |
| `sbrs-dev` | Developer scaffolding tool, including `sbrs-dev plugin new` |

## Installation

Homebrew (macOS and Linux, includes completions and Warp Workflows):

```bash
brew install mustcodeal/tap/sbrs
```

From GitHub with Cargo:

```bash
cargo install --git https://github.com/MustCodeAl/seleniumbase-rs --tag v0.19.1 seleniumbase-rs-cli --locked
```

Prebuilt archives for macOS, Linux, and Windows are attached to every [GitHub release](https://github.com/MustCodeAl/seleniumbase-rs/releases).

## Common commands

```bash
# Check local browser and driver setup
sbrs doctor

# Run a headless smoke check
sbrs --headless smoke https://seleniumbase.io --title-contains SeleniumBase

# Record browser actions to a Rust test or import existing suites
sbrs mkrec login_test.rs --url https://seleniumbase.io/demo_page
sbrs import-python tests/login_test.py --output tests/login_test.rs
sbrs import-playwright tests/login.spec.ts --output tests/login.rs
sbrs import-puppeteer tests/login.js --output tests/login.rs

# Register MCP servers across installed AI clients
sbrs-mcp install antigravity claude codex cursor
sbrs-mcp clients
```

## Security note

Connect only trusted clients to `sbrs-mcp`. The server drives a real browser with the current user's privileges, can read cookies, and can execute JavaScript in active tabs. Non-loopback HTTP listeners require a bearer token via `SB_MCP_TOKEN` or `--token-file`. See [SECURITY.md](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/SECURITY.md).

## Documentation

- [CLI usage guide](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/cli/usage)
- [Full CLI reference](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/cli/reference)
- [MCP servers guide](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/mcp/server)

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

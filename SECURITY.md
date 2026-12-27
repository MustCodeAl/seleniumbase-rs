# Security Policy

## Supported versions

Security fixes are applied to the latest `0.x` minor release on `main`:

| Version | Supported |
| --- | --- |
| `0.18.x` | Yes |
| `< 0.18.0` | No (upgrade to the latest release) |

## Reporting a vulnerability

Do not open a public GitHub or GitLab issue for a suspected security vulnerability.

Report it privately through [GitHub Security Advisories](https://github.com/MustCodeAl/seleniumbase-rs/security/advisories/new) on `MustCodeAl/seleniumbase-rs`. Include:

- The affected crate (`seleniumbase-rs`, `seleniumbase-rs-cdp`, `seleniumbase-rs-cli`, or `seleniumbase-rs-playwright`) and version or commit SHA.
- Steps to reproduce, a minimal test case, or a proof of concept.
- Impact assessment (for example: path traversal, credential leak, command injection, or auth bypass).

Reports are acknowledged as soon as possible. Once a fix is verified, a new patch release is tagged and published alongside an advisory describing the impact and mitigation.

## Built-in protections

Browser automation drives a real browser engine that fetches remote pages and executes JavaScript. `seleniumbase-rs` hardens the Rust harness around that browser:

- **Zero `unsafe` in production code**: `src/` and `crates/` contain no `unsafe` blocks outside unit tests (`src/api/master_qa/wrapper_tests.rs` for Rust 2024 `std::env` test helpers).
- **Authenticated encryption with memory-hard KDF**: `sbrs encrypt`, `sbrs decrypt`, and `common::encryption` use AES-256-GCM with Argon2id (`sbenc2:` format) and read passphrases from `SB_ENCRYPTION_KEY` rather than CLI arguments. Legacy `sbenc1:` PBKDF2 tokens remain readable with bounded iteration counts (`1..=10_000_000`).
- **Secret redaction and zeroization**: MCP bearer tokens, CLI passphrases, and hidden inputs use `secrecy::SecretString`, and derived keys and vault buffers use `zeroize::Zeroizing`. Proxy URLs and extra headers redact passwords in `Debug` and `Display`.
- **Constant-time MCP HTTP authentication and DNS-rebinding guards**: `sbrs-mcp --transport http` validates `Host` and `Origin` headers, requires a bearer token (`SB_MCP_TOKEN` or `--token-file`) on any non-loopback listener, and compares SHA-256 token digests with `subtle::ConstantTimeEq`.
- **Confined file outputs**: screenshots, recordings, downloads, and MCP output files (`SB_MCP_OUTPUT_DIR`, default `./mcp_output`) reject absolute paths, directory traversal (`..`), and path separators in file names.
- **Bounded selector parsing**: XPath root-anchor analysis bounds group nesting (`MAX_GROUP_DEPTH = 64`) and alternatives (`MAX_XPATH_ALTERNATIVES = 16`) so adversarial selectors execute in linear time and bounded stack space.
- **Launch switch filtering**: untrusted fingerprint payloads and browser plugins cannot inject switches that execute processes, load code, expose remote debugging, or redirect traffic (such as `--renderer-cmd-prefix`, `--load-extension`, `--remote-debugging-port`, or `--proxy-server`).
- **Clean browser shutdown**: `sbrs` and `sbrs-mcp` terminate managed browsers on `SIGINT` and `SIGTERM` within `SB_SHUTDOWN_TIMEOUT_SECS`.

## Operational security guidance

- Connect only trusted clients to `sbrs-mcp`. Any MCP client with access to a browser server can navigate pages, read cookies, and run JavaScript in the active tab.
- Review code emitted by `sbrs import-python`, `sbrs import-playwright`, `sbrs import-puppeteer`, `sbrs mkrec`, and the Selenium IDE importer before compiling or running it against real accounts.
- Keep test credentials in environment variables or a secret manager rather than source files, and run untrusted URLs in disposable containers.
- Treat UC mode and stealth layers as anti-detection techniques, not security isolation boundaries.

## Automated security checks

This repository gates pull requests and releases with:

- `cargo deny --workspace check` (`deny.toml` enforces advisories, licenses, bans, and allowed sources)
- `cargo audit` (RustSec advisory database scan over `Cargo.lock`)
- GitLab Advanced SAST, Secret Detection, and Dependency Scanning (see [Security](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/security) and [SAST triage](https://mustcodeal-seleniumbase-rs.docs7.io/design/security_triage))

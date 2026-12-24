# SeleniumBaseRust Ecosystem Reference

## 1. `seleniumbase-rs-stealth`

Repository: `https://github.com/MustCodeAl/seleniumbase-rs-stealth`

Single layered crate for authorized testing, QA against bot defenses, and fingerprint consistency checks:

- **Identity & personas:** `Fingerprint`, `Spoof<T>`, `StealthPolicy`, `StealthLayer` (native CDP overrides + ordered JS evasion providers).
- **Network wire layer:** JA3/JA4 TLS signatures, HTTP/2 SETTINGS/WINDOW_UPDATE/HEADERS frame ordering, HTTP/3 QUIC transport parameters, MITM proxy with per-host leaf certs.
- **Sessions:** `CdpSession` (browser), `HttpSession` (pure HTTP with wire persona + cookie jar + challenge assessment), and `HybridSession` (promotes from HTTP to CDP on challenge and carries clearance cookies back).

```toml
[dependencies]
seleniumbase-rs-stealth = { git = "https://github.com/MustCodeAl/seleniumbase-rs-stealth" }
```

## 2. `seleniumbase-rs-plugins` (`v0.15.0`)

Repository: `https://github.com/MustCodeAl/seleniumbase-rs-plugins`

Enable built-in plugins in `seleniumbase-rs` via `features = ["plugins"]` + per-plugin features (`plugin-shield`, `plugin-crx`, `plugin-browser`, `plugin-fetcher`, `plugin-extractor`, `plugin-batcher`, `plugin-crawler`, or `plugins-builtin` for all).

- **Built-in plugins:** `shield` (privacy hardening + opt-in Tor routing via `shield.tor`), `block-resources`, `crx` (`.crx`, `.zip`, and unpacked MV3 Chromium extensions), `browser` (persistent containerized browser profiles with cookies, storage, TTL, AES-256-GCM encryption, IP rotation), `fetcher`, `extractor`, `batcher`, `crawler` (cross-run `LinkGraphStore`, robots.txt), `json-capture`, `proxy-health`, `response-cache`, `imap`.
- **Standalone community plugins:** `checkout`, `antibot-detector`, `behavior-dataset`, `burp`, `cloud-logging`, `langchain`, `ocr`, `owasp`, `visual-cloud`, `zap` (with `LaunchSettings::trusted_ca_spkis` / `Capability::LaunchCertTrust` for explicit proxy CA SPKI trust).
- **CLI usage:** `sbrs --plugin shield open https://example.com` or `sbrs plugin run crawler --input crawl.json --out pages.jsonl`.

## 3. `seleniumbase-rs-playwright` (`crates/playwright`)

Attach a Playwright sidecar directly over an existing `seleniumbase-rs` Pure CDP browser WebSocket via `PlaywrightSidecar::attach` when migrating Playwright test suites incrementally.

## 4. `tauri-plugin-sbrs-automation`

Repository: `https://github.com/MustCodeAl/tauri-plugin-sbrs-automation`

Automate Tauri desktop WebViews over a local automation bridge using familiar `seleniumbase-rs` selectors, waits, screenshots, and assertions.

## 5. `seleniumbase-rs-browser-extension`

Repository: `https://github.com/MustCodeAl/seleniumbase-rs-browser-extension`

Chromium companion extension for recording and interactive inspection workflows alongside `sbrs`.

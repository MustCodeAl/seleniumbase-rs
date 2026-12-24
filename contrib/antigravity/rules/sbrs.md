---
trigger: model_decision
description: Apply when driving browsers with sbrs-mcp or writing Rust browser tests with seleniumbase-rs.
---

# seleniumbase-rs Antigravity Rules

- Prefer `cdp` (`--server cdp`) for lightweight browser inspection and driving, and `dev` (`--server dev`) for plugin scaffolding and diagnostics.
- For Rust browser tests, use the `sb: Sb` or `sb_cdp: SbCdp` fixtures and `seleniumbase_rs::tokio` instead of bare `tokio`.
- Use app-owned selectors and retrying assertions instead of fixed sleeps.
- Register the installed absolute path automatically via `sbrs-mcp install antigravity` (powered by `mcp-dock`).

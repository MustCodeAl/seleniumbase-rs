---
name: sbrs-testing
description: Drive browsers and write idiomatic Rust tests with seleniumbase-rs and sbrs-mcp.
---

# seleniumbase-rs Testing Skill

1. Use `sbrs-mcp install antigravity` so Antigravity App, IDE, and CLI receive the exact binary path in `~/.gemini/config/mcp_config.json` (or `.agents/mcp_config.json` with `--scope project`).
2. Drive live browser flows through the `seleniumbase` (`--server cdp`) MCP tools before authoring selectors.
3. Verify offline tests with `cargo nextest run --features "mcp-server test-util testing bdd"` and run real-Chrome checks with `-- --ignored`.

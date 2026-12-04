---
trigger: model_decision
description: Non-negotiable API, Cargo dependency, and browser-test guardrails when writing or debugging code that uses seleniumbase-rs, seleniumbase-rs-cdp, sbrs, sbrs-mcp, seleniumbase-rs-stealth, or seleniumbase-rs-plugins.
---

# SeleniumBaseRust Guardrails

- **Import re-exports instead of extra crates:** Never add `tokio`, `thirtyfour`, `serde_json`, or `rstest` to `Cargo.toml` just to use `seleniumbase-rs`. Use `seleniumbase_rs::tokio`, `seleniumbase_rs::json`, `seleniumbase_rs::testing::rstest`, and `use seleniumbase_rs::prelude::*;` (or `use seleniumbase_rs_cdp::prelude::*;` for driverless Pure CDP).
- **Zero `get_*` getters:** Never invent `get_text()`, `get_title()`, `get_current_url()`, `get_attribute()`, `get_cookies()`, or `get_page_source()`. Use idiomatic Rust getters: `text()`, `title()`, `current_url()`, `attribute()`, `cookies()`, `page_source()`, `html()`, and `window_size()`.
- **No blind sleeps:** Use retrying assertions (`assert_text`, `assert_element`, `page.locator(...).expect().to_be_visible()`, `page.expect().to_have_title(...)`, `wait_for_*`) instead of `sleep`.
- **Clean shutdown:** Always call `sb.quit().await` or `browser.close().await`, or use the `sb: Sb` / `sb_cdp: SbCdp` `testing` fixtures for automatic teardown.
- **Verify API names:** Use the `dev` MCP server (`find_api`, `parity_lookup`, `python_to_rust`, `explain_error`, `diagnose_environment`) or `https://mustcodeal-seleniumbase-rs.docs7.io/llms.txt` instead of guessing method names.

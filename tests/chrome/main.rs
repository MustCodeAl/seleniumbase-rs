//! Real-Chrome integration tests, one binary.
//!
//! Each module is a former `tests/<name>.rs` test binary. The tests stay
//! `#[ignore]`d and keep their names and `cfg` attributes. Run them with
//! `cargo test -p seleniumbase-rs --test chrome -- --ignored --test-threads=1`.
//! One module: `cargo test -p seleniumbase-rs --test chrome <module>::`.

// One load of each shared file. Clippy rejects the same `#[path]` from two modules.
#[path = "../support/captcha_site.rs"]
mod captcha_site;
#[cfg(feature = "cli")]
#[path = "../support/import_fixtures.rs"]
mod import_fixtures;

#[path = "cdp/accessibility_chrome.rs"]
mod accessibility_chrome;
#[path = "browser/ad_block_chrome.rs"]
mod ad_block_chrome;
#[path = "cdp/basecase_cdp_chrome.rs"]
mod basecase_cdp_chrome;
#[path = "media/basecase_logs_chrome.rs"]
mod basecase_logs_chrome;
#[path = "bdd_parity/bdd_builtin_chrome.rs"]
mod bdd_builtin_chrome;
#[path = "bdd_parity/bdd_chrome.rs"]
mod bdd_chrome;
#[path = "browser/browser_options_chrome.rs"]
mod browser_options_chrome;
#[path = "recorder_captcha/captcha_basecase_chrome.rs"]
mod captcha_basecase_chrome;
#[path = "recorder_captcha/captcha_live_chrome.rs"]
mod captcha_live_chrome;
#[path = "cdp/cdp_page_chrome.rs"]
mod cdp_page_chrome;
#[path = "dom/check_window_chrome.rs"]
mod check_window_chrome;
#[path = "browser/crumbs_chrome.rs"]
mod crumbs_chrome;
#[path = "mcp_debug/debug_prompt_chrome.rs"]
mod debug_prompt_chrome;
#[path = "mcp_debug/debug_prompt_terminal_chrome.rs"]
mod debug_prompt_terminal_chrome;
#[path = "media/demo_mode_chrome.rs"]
mod demo_mode_chrome;
#[path = "browser/downloads_folder_chrome.rs"]
mod downloads_folder_chrome;
#[path = "dom/element_chrome.rs"]
mod element_chrome;

#[path = "mcp_debug/esc_end_chrome.rs"]
mod esc_end_chrome;
#[path = "bdd_parity/examples_parity_chrome.rs"]
mod examples_parity_chrome;

#[path = "dom/form_fields_chrome.rs"]
mod form_fields_chrome;
#[path = "dom/frames_windows_alerts_chrome.rs"]
mod frames_windows_alerts_chrome;
#[path = "dom/generate_referral_chrome.rs"]
mod generate_referral_chrome;
#[path = "mcp_debug/jqc_dialogs_chrome.rs"]
mod jqc_dialogs_chrome;
#[path = "mcp_debug/masterqa_chrome.rs"]
mod masterqa_chrome;
#[path = "mcp_debug/mcp_cdp_chrome.rs"]
mod mcp_cdp_chrome;
#[path = "mcp_debug/mcp_devtools_chrome.rs"]
mod mcp_devtools_chrome;
#[path = "mcp_debug/mcp_pagetools_chrome.rs"]
mod mcp_pagetools_chrome;
#[path = "mcp_debug/mcp_webdriver_chrome.rs"]
mod mcp_webdriver_chrome;
#[path = "media/messenger_chrome.rs"]
mod messenger_chrome;
#[path = "dom/offset_click_chrome.rs"]
mod offset_click_chrome;
#[path = "bdd_parity/parity_honesty_chrome.rs"]
mod parity_honesty_chrome;
#[path = "bdd_parity/parity_signatures_chrome.rs"]
mod parity_signatures_chrome;
#[path = "mcp_debug/password_prompt_chrome.rs"]
mod password_prompt_chrome;
#[cfg(feature = "cli")]
#[path = "bdd_parity/playwright_import_chrome.rs"]
mod playwright_import_chrome;
#[path = "browser/plugin_tasks_chrome.rs"]
mod plugin_tasks_chrome;
#[path = "media/presentation_chart_chrome.rs"]
mod presentation_chart_chrome;
#[path = "browser/proxy_auth_chrome.rs"]
mod proxy_auth_chrome;
#[cfg(feature = "cli")]
#[path = "bdd_parity/puppeteer_import_chrome.rs"]
mod puppeteer_import_chrome;
#[path = "recorder_captcha/recorder_chrome.rs"]
mod recorder_chrome;
#[path = "recorder_captcha/recorder_frames_chrome.rs"]
mod recorder_frames_chrome;
#[path = "recorder_captcha/recorder_replay_chrome.rs"]
mod recorder_replay_chrome;
#[path = "recorder_captcha/recorder_script_chrome.rs"]
mod recorder_script_chrome;
#[path = "mcp_debug/reporting_chrome.rs"]
mod reporting_chrome;
#[path = "browser/reuse_session_chrome.rs"]
mod reuse_session_chrome;
#[path = "browser/run_settings_chrome.rs"]
mod run_settings_chrome;
#[path = "cdp/sb_cdp_captcha_chrome.rs"]
mod sb_cdp_captcha_chrome;
mod sb_cdp_chrome;
#[path = "cdp/sb_cdp_download_chrome.rs"]
mod sb_cdp_download_chrome;
#[path = "cdp/sb_cdp_frames_chrome.rs"]
mod sb_cdp_frames_chrome;
#[path = "cdp/sb_cdp_har_chrome.rs"]
mod sb_cdp_har_chrome;
#[path = "cdp/sb_cdp_options_chrome.rs"]
mod sb_cdp_options_chrome;
#[path = "cdp/sb_cdp_page_inject_chrome.rs"]
mod sb_cdp_page_inject_chrome;
#[path = "cdp/sb_cdp_parity_chrome.rs"]
mod sb_cdp_parity_chrome;
#[path = "cdp/sb_cdp_plugin_hooks_chrome.rs"]
mod sb_cdp_plugin_hooks_chrome;
#[path = "cdp/sb_cdp_plugin_network_chrome.rs"]
mod sb_cdp_plugin_network_chrome;
#[path = "cdp/sb_cdp_proxy_chrome.rs"]
mod sb_cdp_proxy_chrome;
#[path = "bdd_parity/sb_fixture_chrome.rs"]
mod sb_fixture_chrome;
#[path = "mcp_debug/sb_reports_chrome.rs"]
mod sb_reports_chrome;
#[path = "dom/set_content_to_frame_chrome.rs"]
mod set_content_to_frame_chrome;
#[path = "dom/shadow_dom_chrome.rs"]
mod shadow_dom_chrome;
#[path = "media/tours_chrome.rs"]
mod tours_chrome;
#[path = "media/visual_chrome.rs"]
mod visual_chrome;
#[path = "browser/webdriver_plugins_chrome.rs"]
mod webdriver_plugins_chrome;

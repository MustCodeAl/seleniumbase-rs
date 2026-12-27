//! Mock and offline integration tests, one binary.
//!
//! Each module is a former `tests/<name>.rs` test binary. The test functions
//! keep their names, `#[ignore]` and `cfg` attributes. Run one module with
//! `cargo test -p seleniumbase-rs --test offline <module>::`.

// One load of each shared file. Clippy rejects the same `#[path]` from two modules.
#[cfg(feature = "cli")]
#[path = "../support/import_fixtures.rs"]
mod import_fixtures;

#[path = "reporting_plugins/allure_results.rs"]
mod allure_results;
#[path = "config_policy/base_case_limits.rs"]
mod base_case_limits;
#[path = "bdd_import/bdd_builtin_link.rs"]
mod bdd_builtin_link;
#[path = "bdd_import/bdd_builtin_steps.rs"]
mod bdd_builtin_steps;
#[path = "bdd_import/bdd_scenarios.rs"]
mod bdd_scenarios;
#[path = "config_policy/confined_file_names.rs"]
mod confined_file_names;
#[path = "config_policy/dockerfile_skeleton.rs"]
mod dockerfile_skeleton;
mod docs_current;
#[path = "config_policy/driver_repair_macos.rs"]
mod driver_repair_macos;
#[path = "reporting_plugins/grid_server_ended.rs"]
mod grid_server_ended;
#[path = "config_policy/human_timing.rs"]
mod human_timing;
#[path = "config_policy/install_addon_firefox.rs"]
mod install_addon_firefox;
#[path = "config_policy/library_manifest.rs"]
mod library_manifest;
#[path = "mcp/mcp_cdp.rs"]
mod mcp_cdp;
#[path = "mcp/mcp_client.rs"]
mod mcp_client;
#[path = "mcp/mcp_devtools.rs"]
mod mcp_devtools;
#[path = "mcp/mcp_email.rs"]
mod mcp_email;
#[path = "mcp/mcp_host.rs"]
mod mcp_host;
#[path = "mcp/mcp_http.rs"]
mod mcp_http;
#[path = "mcp/mcp_pagetools.rs"]
mod mcp_pagetools;
mod mcp_tool_lists;
mod mcp_webdriver;
mod multi_browser_verification;
#[path = "config_policy/no_deprecated.rs"]
mod no_deprecated;
#[path = "config_policy/parity.rs"]
mod parity;
#[cfg(feature = "cli")]
#[path = "bdd_import/playwright_import.rs"]
mod playwright_import;
#[path = "reporting_plugins/plugin_features.rs"]
mod plugin_features;
#[path = "reporting_plugins/plugin_tasks.rs"]
mod plugin_tasks;
#[path = "reporting_plugins/plugins.rs"]
mod plugins;
#[cfg(feature = "cli")]
#[path = "bdd_import/puppeteer_import.rs"]
mod puppeteer_import;
#[path = "bdd_import/recorder_cdp_compiles.rs"]
mod recorder_cdp_compiles;
#[path = "bdd_import/recorder_pipeline.rs"]
mod recorder_pipeline;
#[path = "bdd_import/recorder_rstest_compiles.rs"]
mod recorder_rstest_compiles;
#[path = "reporting_plugins/reporting_renderers.rs"]
mod reporting_renderers;
#[path = "reporting_plugins/reporting_run.rs"]
mod reporting_run;
#[path = "sb_cdp/sb_cdp_accessibility.rs"]
mod sb_cdp_accessibility;
#[path = "sb_cdp/core/sb_cdp_attach.rs"]
mod sb_cdp_attach;
#[path = "sb_cdp/sb_cdp_captcha_mock.rs"]
mod sb_cdp_captcha_mock;
#[path = "sb_cdp/core/sb_cdp_channel.rs"]
mod sb_cdp_channel;
#[path = "sb_cdp/runtime/sb_cdp_clock.rs"]
mod sb_cdp_clock;
#[path = "sb_cdp/runtime/sb_cdp_coverage.rs"]
mod sb_cdp_coverage;
#[path = "sb_cdp/core/sb_cdp_domain_hygiene.rs"]
mod sb_cdp_domain_hygiene;
#[path = "sb_cdp/sb_cdp_download.rs"]
mod sb_cdp_download;
#[path = "sb_cdp/sb_cdp_extension_ids.rs"]
mod sb_cdp_extension_ids;
#[path = "sb_cdp/sb_cdp_frames.rs"]
mod sb_cdp_frames;
#[path = "sb_cdp/sb_cdp_har.rs"]
mod sb_cdp_har;
#[path = "sb_cdp/runtime/sb_cdp_har_replay.rs"]
mod sb_cdp_har_replay;
#[path = "sb_cdp/core/sb_cdp_human.rs"]
mod sb_cdp_human;
#[path = "sb_cdp/sb_cdp_intercept.rs"]
mod sb_cdp_intercept;
#[path = "sb_cdp/core/sb_cdp_launch_layers.rs"]
mod sb_cdp_launch_layers;
#[path = "sb_cdp/core/sb_cdp_mobile.rs"]
mod sb_cdp_mobile;
#[path = "sb_cdp/core/sb_cdp_mock.rs"]
mod sb_cdp_mock;
#[path = "sb_cdp/sb_cdp_page_inject.rs"]
mod sb_cdp_page_inject;
#[path = "sb_cdp/sb_cdp_parity_mock.rs"]
mod sb_cdp_parity_mock;
#[path = "sb_cdp/sb_cdp_plugin_hooks.rs"]
mod sb_cdp_plugin_hooks;
#[path = "sb_cdp/core/sb_cdp_plugins.rs"]
mod sb_cdp_plugins;
#[path = "sb_cdp/core/sb_cdp_pool.rs"]
mod sb_cdp_pool;

#[path = "sb_cdp/sb_cdp_proxy.rs"]
mod sb_cdp_proxy;
#[path = "sb_cdp/runtime/sb_cdp_video.rs"]
mod sb_cdp_video;
#[path = "sb_cdp/runtime/sb_cdp_webauthn.rs"]
mod sb_cdp_webauthn;
#[path = "reporting_plugins/sb_fixture.rs"]
mod sb_fixture;
#[path = "reporting_plugins/sb_fixture_plugins.rs"]
mod sb_fixture_plugins;
#[path = "reporting_plugins/sb_reports.rs"]
mod sb_reports;
#[path = "reporting_plugins/sb_reports_env.rs"]
mod sb_reports_env;
mod send_sync;

mod settings_layers;
#[path = "config_policy/settings_pins.rs"]
mod settings_pins;

#[path = "sb_cdp/shutdown_pool.rs"]
mod shutdown_pool;
#[path = "config_policy/test_options_table.rs"]
mod test_options_table;
#[path = "bdd_import/translate_vocabulary.rs"]
mod translate_vocabulary;

//! Mock and offline command-line tests, one binary.
//!
//! Each module is a former `crates/cli/tests/<name>.rs` test binary. The test
//! functions keep their names, `#[ignore]` and `cfg` attributes. Run one module
//! with `cargo test -p seleniumbase-rs-cli --test offline <module>::`.

// One load of each shared file. Clippy rejects the same `#[path]` from two modules.
#[path = "../support/fake_chrome.rs"]
mod fake_chrome;
#[path = "../support/fake_webdriver.rs"]
mod fake_webdriver;
#[path = "../support/mcp_http.rs"]
mod mcp_http_support;
#[path = "../support/sbrs.rs"]
mod sbrs;

#[path = "cli_flags/cli_aliases.rs"]
mod cli_aliases;
#[path = "cli_flags/cli_browser_options.rs"]
mod cli_browser_options;
#[path = "cli_commands/cli_commander.rs"]
mod cli_commander;
#[path = "cli_commands/cli_crypto.rs"]
mod cli_crypto;
#[path = "cli_commands/cli_doctor.rs"]
mod cli_doctor;
#[path = "cli_commands/cli_download.rs"]
mod cli_download;
#[path = "cli_commands/cli_drivers.rs"]
mod cli_drivers;
#[path = "cli_runner/cli_e2e.rs"]
mod cli_e2e;
#[path = "cli_flags/cli_env.rs"]
mod cli_env;
#[path = "cli_flags/cli_env_vars.rs"]
mod cli_env_vars;
#[path = "cli_runner/cli_failure_pages.rs"]
mod cli_failure_pages;
#[path = "cli_codegen/cli_generators.rs"]
mod cli_generators;
#[path = "cli_runner/cli_grid.rs"]
mod cli_grid;
#[path = "cli_commands/cli_info.rs"]
mod cli_info;
#[path = "cli_commands/cli_install.rs"]
mod cli_install;
#[path = "cli_flags/cli_logging.rs"]
mod cli_logging;
#[path = "cli_codegen/cli_mkrec.rs"]
mod cli_mkrec;
#[path = "cli_codegen/cli_objects.rs"]
mod cli_objects;
#[path = "cli_commands/cli_pdf_feature.rs"]
mod cli_pdf_feature;
#[path = "cli_runner/cli_plugins.rs"]
mod cli_plugins;
#[path = "cli_commands/cli_prompt.rs"]
mod cli_prompt;
#[path = "cli_flags/cli_proxy.rs"]
mod cli_proxy;
#[path = "cli_codegen/cli_recording.rs"]
mod cli_recording;
#[path = "cli_runner/cli_report.rs"]
mod cli_report;
#[path = "cli_runner/cli_report_finish.rs"]
mod cli_report_finish;
#[path = "cli_codegen/cli_scaffold.rs"]
mod cli_scaffold;
#[path = "cli_codegen/cli_scripts.rs"]
mod cli_scripts;
#[path = "cli_commands/cli_session.rs"]
mod cli_session;
#[path = "cli_flags/cli_strict.rs"]
mod cli_strict;
#[path = "cli_codegen/cli_terminal_apps.rs"]
mod cli_terminal_apps;
#[path = "cli_runner/cli_test_cmd.rs"]
mod cli_test_cmd;
#[path = "cli_runner/cli_test_session.rs"]
mod cli_test_session;
#[path = "cli_codegen/cli_translate.rs"]
mod cli_translate;
#[path = "cli_commands/cli_upgrade.rs"]
mod cli_upgrade;
#[path = "cli_flags/completion_shells.rs"]
mod completion_shells;
#[path = "cli_flags/completion_values.rs"]
mod completion_values;
#[path = "mcp/mcp_client.rs"]
mod mcp_client;
#[path = "mcp/mcp_env.rs"]
mod mcp_env;
#[path = "mcp/mcp_http.rs"]
mod mcp_http;
#[path = "mcp/mcp_imap.rs"]
mod mcp_imap;
#[path = "mcp/mcp_install.rs"]
mod mcp_install;
#[path = "mcp/mcp_plugins.rs"]
mod mcp_plugins;
#[path = "mcp/mcp_shutdown.rs"]
mod mcp_shutdown;
#[path = "mcp/mcp_version.rs"]
mod mcp_version;

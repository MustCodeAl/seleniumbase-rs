mod browser_run;
mod commands_misc;
mod completions;
mod offline;
mod page_actions;
mod plugins;

pub(crate) use browser_run::{
    PreparedRun, prepare_browser_run, run_deferred_cmd, run_download_file_cmd, run_mkrec_cmd,
    run_replay_cmd, run_scenario_cmd,
};
#[cfg(feature = "pdf")]
pub(crate) use commands_misc::run_pdf_text_cmd;
#[cfg(feature = "tui")]
pub(crate) use commands_misc::run_tui_or_exit;
pub(crate) use commands_misc::{
    run_choose_file_cmd, run_patch_chrome_cmd, run_patch_chromedriver_cmd, run_print_pdf_cmd,
    run_test_cmd,
};
pub(crate) use completions::{CompletionFormat, MAN_PAGE, USAGE_SPEC};
pub(crate) use offline::{
    give, give_switch, load_settings, push_common_browser_options, try_run_offline_command,
};
pub(crate) use page_actions::run_page_action;
pub(crate) use plugins::{plugin_choice, run_plugin};

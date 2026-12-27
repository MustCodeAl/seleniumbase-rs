//! Turning plugin names and options into a [`PluginSet`](seleniumbase_rs_plugin::PluginSet) (feature `plugins`).
//!
//! See also `task` and `test_hooks` for plugin task execution and per-test hooks.

mod task;
mod test_hooks;

#[doc(inline)]
pub use crate::base::plugin_host_runtime::{build, build_with, builtin_registry};
pub use task::{check_task, run_task, run_task_on, run_task_until};
pub use test_hooks::{test_end, test_start};

#[cfg(all(feature = "plugins", feature = "webdriver"))]
pub(crate) use crate::base::plugin_convert as convert;
#[cfg(all(feature = "plugins", feature = "webdriver"))]
pub(crate) use crate::base::plugin_guard as guard;
#[cfg(all(feature = "mcp-server", feature = "plugin-imap"))]
pub(crate) use crate::base::plugin_timer::TokioTimer;
#[cfg(all(test, feature = "plugin-imap"))]
pub(crate) use crate::base::test_variable;

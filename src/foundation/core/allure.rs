//! Allure results for a run (`SB_ALLURE_DIR`, feature `allure`).
//!
//! [`AllureSink`] is a [`RunSink`](crate::core::test_run::RunSink): it hears about every test of a [`TestRun`]
//! and writes the [Allure 2 results format] into one folder, so that
//! `allure serve <folder>` shows the run with its statuses, durations, failure
//! messages and traces, labels, and the screenshot and page source of a failure
//! as attachments. A run adds the sink by itself when `SB_ALLURE_DIR` (or
//! `--alluredir`, or `allure_dir` in the `[report]` table) is set and the
//! feature is on; see [`attach`].
//!
//! [Allure 2 results format]: https://allurereport.org/docs/how-it-works-test-result-file/

pub use super::allure_sink::{
    AllureSink, AllureStatus, Clock, ENVIRONMENT_FILE, FRAMEWORK, IdSource,
};
use crate::core::test_run::TestRun;

/// Adds an [`AllureSink`] to `run` when `SB_ALLURE_DIR` is set, and returns it.
///
/// A relative folder is resolved under the run's root. A folder that cannot be
/// created is logged and the run continues without Allure.
///
/// [`TestRun::open`] calls this, so a run needs no other set-up.
#[must_use]
pub fn attach(run: &TestRun) -> Option<AllureSink> {
    let sink = super::allure_sink::attach_dir(run.settings().allure_dir.as_deref(), run.root())?;
    run.add_sink(sink.clone());
    Some(sink)
}

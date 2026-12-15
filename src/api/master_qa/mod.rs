//! `MasterQA`: a person verifies pages by eye while an automated test drives
//! the browser.
//!
//! [`MasterQA`] wraps a [`BaseCase`](crate::api::base_case::BaseCase).
//! [`MasterQA::verify`] pops up a jquery-confirm box with a question, the
//! person answers YES / PASS or NO / FAIL, and the answer goes into a results
//! table. A failed check keeps a screenshot of the page and does not fail the
//! test. When the test is over, [`MasterQA::finish`] writes
//! `results_table.csv` and `report.html` and moves the run to
//! `archived_reports/log_<epoch>`:
//!
//! ```no_run
//! # use seleniumbase_rs::{BaseCase, BrowserConfig, SeleniumBaseError};
//! # use seleniumbase_rs::api::master_qa::MasterQA;
//! # async fn demo() -> Result<(), SeleniumBaseError> {
//! let sb = BaseCase::new(BrowserConfig::builder().headless(false).build()?).await?;
//! let mut qa = MasterQA::try_new(sb)?;
//! qa.case_mut().open("https://example.com").await?;
//! qa.verify("Is the heading visible?").await?;
//! qa.verify_default().await?; // asks "Does the page look good?"
//! let (mut sb, report) = qa.finish(None).await?;
//! println!("{} of {} checks passed", report.passed, report.checks);
//! sb.quit().await?;
//! # Ok(()) }
//! ```
//!
//! Where nobody watches (a headless browser or a virtual display) no box
//! opens: [`MasterQA::verify`] prints a warning once and returns `Ok(None)`.
//! The delay before each box is the run settings'
//! [`verify_delay`](crate::api::run_settings::RunSettings::verify_delay)
//! (`--verify-delay`).
//!
//! Without a browser, [`MasterQaSession`] asks the same kind of question in the
//! terminal and writes a Markdown report.

mod report;
mod wrapper;
#[cfg(test)]
mod wrapper_tests;

pub use crate::api::master_qa_model::{
    DEFAULT_VALIDATION_MESSAGE, DEFAULT_VALIDATION_TITLE, MAX_IDLE_TIME_BEFORE_QUIT,
    MasterQaSession, QaStep,
};
pub use wrapper::{MasterQA, MasterQaReport};

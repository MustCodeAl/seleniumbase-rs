//! The `MasterQA` wrapper around `BaseCase`.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::report::{self, Counts, RESULTS_PAGE, RESULTS_TABLE, Row, Verdict};
use crate::api::base_case::BaseCase;
use crate::api::master_qa_model::DEFAULT_VALIDATION_MESSAGE;
#[cfg(doc)]
use crate::api::master_qa_model::MAX_IDLE_TIME_BEFORE_QUIT;
use crate::artifacts::{
    archive_latest_report, ensure_latest_report_dir, ensure_latest_report_dir_async,
};
use crate::error::SeleniumBaseError;

/// How long the results page stays open when it closes itself.
const RESULTS_PAGE_SHOWN: Duration = Duration::from_secs(1);

/// How often the open results page is asked whether its window is still there.
const RESULTS_PAGE_POLL: Duration = Duration::from_millis(100);

/// A [`BaseCase`] with a person who verifies what the test shows: Python's
/// `MasterQA` class, as a wrapper instead of a subclass.
///
/// It dereferences to the case, so every `BaseCase` method is called on it
/// directly. See the `master_qa` module documentation for an example.
pub struct MasterQA {
    pub(super) sb: BaseCase,
    /// One row per answered check, and one for an error, in order.
    pub(super) rows: Vec<Row>,
    pub(super) counts: Counts,
    pub(super) auto_close_results: bool,
}

/// What a finished [`MasterQA`] run came to, and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterQaReport {
    /// Checks a person answered (the report's TOTAL VERIFICATIONS).
    pub checks: usize,
    /// Checks answered YES / PASS.
    pub passed: usize,
    /// Checks answered NO / FAIL.
    pub failed: usize,
    /// Checks skipped because nobody watched the browser.
    pub skipped: usize,
    /// Errors that ended the test early (0 or 1).
    pub incomplete_runs: usize,
    /// `report.html` in `latest_report`, which stays there. The archive
    /// folder holds a copy.
    pub results_page: PathBuf,
    /// `results_table.csv`, in the archive folder.
    pub results_table: PathBuf,
    /// `archived_reports/log_<epoch>`, where the run's files were moved: the
    /// table, the page and the screenshots of the failures.
    pub archive_dir: PathBuf,
}

impl MasterQA {
    /// Starts a `MasterQA` run on `sb`, as Python's `setUp` does: the old results
    /// in `latest_report` (the screenshots of failed checks, `report.html` and
    /// `results_table.csv`) are deleted. Where nobody watches the browser, the
    /// results page closes itself.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the `latest_report` folder cannot be
    /// made or cleaned.
    pub fn try_new(sb: BaseCase) -> Result<Self, SeleniumBaseError> {
        let latest = ensure_latest_report_dir()?;
        clear_old_results(&latest)?;
        let auto_close_results = sb.nobody_watches();
        Ok(Self {
            sb,
            rows: Vec::new(),
            counts: Counts::default(),
            auto_close_results,
        })
    }

    /// Asks the person `instructions` and records the answer, as Python's
    /// `verify("...")` does.
    ///
    /// A text with a `?` is the question as it stands; one without becomes
    /// `TEXT <> Approve?`; the empty text asks `Approve?`. The call waits for
    /// the run settings' [`verify_delay`](crate::api::run_settings::RunSettings::verify_delay)
    /// (500 ms unless `--verify-delay` says otherwise) so the person can see
    /// the page, shows the box, and waits for the answer for as long as it
    /// takes. A check answered NO / FAIL saves `failed_check_N.png` in
    /// `latest_report`; it does not fail the test.
    ///
    /// Returns `Some(true)` for YES / PASS and `Some(false)` for NO / FAIL, and
    /// `None` where nobody watches (a headless browser or a virtual display):
    /// there the check is skipped, and the first one prints a warning.
    ///
    /// # Errors
    ///
    /// Returns an error if the page cannot be read or captured, or, when the
    /// browser's own `confirm` box has to be used, if nobody answers it within
    /// [`MAX_IDLE_TIME_BEFORE_QUIT`] (the browser is quit then).
    pub async fn verify(&mut self, instructions: &str) -> Result<Option<bool>, SeleniumBaseError> {
        self.check(Some(instructions)).await
    }

    /// Asks the default question, "Does the page look good?" (Python's
    /// `verify()` with no argument). See [`verify`](Self::verify).
    ///
    /// # Errors
    ///
    /// As for [`verify`](Self::verify).
    pub async fn verify_default(&mut self) -> Result<Option<bool>, SeleniumBaseError> {
        self.check(None).await
    }

    /// Makes the results page close by itself at the end of the run, one
    /// second after it opens, instead of waiting for the person to close it.
    pub fn auto_close_results(&mut self) {
        self.auto_close_results = true;
    }

    /// Ends the run, as Python's `tearDown` does, minus quitting the browser.
    ///
    /// With an `error` (the one that stopped the test) an `ERR` row and
    /// `automation_failure_N.png` are added. The results are printed;
    /// `results_table.csv` is written to `latest_report`, which is then moved
    /// to `archived_reports/log_<epoch>`; `report.html` is written to the new,
    /// empty `latest_report` and copied to the archive; and the archived page
    /// is opened. Unless [`auto_close_results`](Self::auto_close_results) was
    /// called (or nobody watches), the call returns when the person has closed
    /// the browser window.
    ///
    /// Returns the case, so the caller can quit it, and the report.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if a file or folder of the report
    /// cannot be written or moved.
    pub async fn finish(
        mut self,
        error: Option<&SeleniumBaseError>,
    ) -> Result<(BaseCase, MasterQaReport), SeleniumBaseError> {
        if let Some(error) = error {
            self.add_failure(error).await?;
        }
        print!(
            "{}",
            report::results_text(&self.counts, self.sb.nobody_watches())
        );

        let rows = self.rows.clone();
        let counts = self.counts;
        let (archive_dir, results_page, archived_page) =
            tokio::task::spawn_blocking(move || -> Result<_, SeleniumBaseError> {
                let latest = ensure_latest_report_dir()?;
                std::fs::write(latest.join(RESULTS_TABLE), report::results_table(&rows))?;
                let archive_dir = std::path::absolute(archive_latest_report()?)?;

                let page = report::results_page(&counts, &archive_dir, &rows);
                let results_page =
                    std::path::absolute(ensure_latest_report_dir()?)?.join(RESULTS_PAGE);
                std::fs::write(&results_page, &page)?;
                let archived_page = archive_dir.join(RESULTS_PAGE);
                std::fs::copy(&results_page, &archived_page)?;
                Ok((archive_dir, results_page, archived_page))
            })
            .await
            .map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "writing MasterQA report panicked: {error:#}"
                ))
                .with_source(error)
            })??;
        if self.counts.answered > 0 {
            tracing::info!(
                results_page = %results_page.display(),
                "MasterQA manual test report saved"
            );
        }
        self.show_results(&archived_page).await;

        let report = MasterQaReport {
            checks: self.counts.answered,
            passed: self.counts.passed,
            failed: self.counts.failed(),
            skipped: self.counts.skipped,
            incomplete_runs: self.counts.incomplete,
            results_page,
            results_table: archive_dir.join(RESULTS_TABLE),
            archive_dir,
        };
        Ok((self.sb, report))
    }

    /// One call of `verify`.
    async fn check(
        &mut self,
        instructions: Option<&str>,
    ) -> Result<Option<bool>, SeleniumBaseError> {
        if self.sb.nobody_watches() {
            self.counts.skipped += 1;
            if self.counts.skipped == 1 {
                tracing::warn!("MasterQA skips manual checks in headless mode");
            }
            return Ok(None);
        }
        let (instructions, question) =
            report::question_for(instructions, DEFAULT_VALIDATION_MESSAGE);
        // Let the person see the whole page before the box covers it.
        tokio::time::sleep(self.sb.verify_delay()).await;

        let number = self.counts.answered + 1;
        let passed = self.sb.masterqa_ask(number, &question).await?;
        self.counts.answered += 1;
        let mut row = Row {
            number: number.to_string(),
            verdict: Verdict::Success,
            screenshot: "-".to_owned(),
            url: self.sb.masterqa_page_url().await,
            browser: self.sb.masterqa_browser().to_owned(),
            epoch: unix_seconds(),
            instructions,
            info: "*".to_owned(),
        };
        if passed {
            self.counts.passed += 1;
            self.rows.push(row);
        } else {
            let screenshot = format!("failed_check_{number}.png");
            row.verdict = Verdict::Failed;
            row.screenshot.clone_from(&screenshot);
            self.rows.push(row);
            let path = ensure_latest_report_dir_async().await?.join(screenshot);
            self.sb.save_screenshot_to_path(path).await?;
        }
        Ok(Some(passed))
    }

    /// Records that the test ended with `error`: a screenshot and an `ERR` row.
    async fn add_failure(&mut self, error: &SeleniumBaseError) -> Result<(), SeleniumBaseError> {
        self.counts.incomplete += 1;
        let screenshot = format!("automation_failure_{}.png", self.counts.incomplete);
        // The test failed already; a page that cannot be captured is not news.
        match ensure_latest_report_dir_async().await {
            Ok(dir) => {
                if let Err(capture_error) =
                    self.sb.save_screenshot_to_path(dir.join(&screenshot)).await
                {
                    tracing::warn!(%capture_error, "MasterQA could not save failure screenshot");
                }
            }
            Err(dir_error) => {
                tracing::warn!(%dir_error, "MasterQA could not create latest_report directory");
            }
        }
        self.rows.push(Row {
            number: "ERR".to_owned(),
            verdict: Verdict::Error,
            screenshot,
            url: self.sb.masterqa_page_url().await,
            browser: self.sb.masterqa_browser().to_owned(),
            epoch: unix_seconds(),
            instructions: "-".to_owned(),
            info: error.to_string(),
        });
        // Back to the first window if the test opened another.
        self.sb.masterqa_close_extra_window().await;
        Ok(())
    }

    /// Opens the results page, and leaves it open for a second or until the
    /// person has closed the browser window.
    async fn show_results(&mut self, page: &Path) {
        let url = format!("file://{}", page.display());
        if let Err(error) = self.sb.open(&url).await {
            tracing::warn!("MasterQA could not show the results page: {error}");
            return;
        }
        if self.auto_close_results {
            // Long enough to notice the results before closing the page.
            tokio::time::sleep(RESULTS_PAGE_SHOWN).await;
            return;
        }
        tracing::info!("MasterQA report displayed; close the html report window to continue");
        while matches!(self.sb.all_window_handles().await, Ok(handles) if !handles.is_empty()) {
            tokio::time::sleep(RESULTS_PAGE_POLL).await;
        }
    }

    /// The case the checks are made on.
    #[must_use]
    pub fn case(&self) -> &BaseCase {
        &self.sb
    }

    /// The mutable case the checks are made on.
    pub fn case_mut(&mut self) -> &mut BaseCase {
        &mut self.sb
    }
}

impl std::fmt::Debug for MasterQA {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MasterQA")
            .field("answered", &self.counts.answered)
            .field("passed", &self.counts.passed)
            .field("skipped", &self.counts.skipped)
            .field("incomplete_runs", &self.counts.incomplete)
            .field("auto_close_results", &self.auto_close_results)
            .finish_non_exhaustive()
    }
}

/// Seconds since the epoch.
fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Deletes what an earlier run left in `latest`: the screenshots of failed
/// checks and of errors, the results page and the results table.
fn clear_old_results(latest: &Path) -> Result<(), SeleniumBaseError> {
    for entry in std::fs::read_dir(latest)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = name.starts_with("failed_")
            || name.starts_with("automation_failure")
            || name == RESULTS_PAGE
            || name == RESULTS_TABLE;
        if old && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

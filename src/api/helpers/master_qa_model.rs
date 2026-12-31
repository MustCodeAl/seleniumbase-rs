//! Terminal-only `MasterQA` session model and shared verification constants.

use std::fmt::Write as _;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::Duration;

/// The question `verify_default` asks (Python's
/// `MASTERQA_DEFAULT_VALIDATION_MESSAGE`).
pub const DEFAULT_VALIDATION_MESSAGE: &str = "Does the page look good?";

/// The words before the number of a check in the title of its box.
pub const DEFAULT_VALIDATION_TITLE: &str = "Manual Check";

/// How long a `confirm` box (the fallback when jquery-confirm cannot load)
/// waits for a person before the browser is quit.
pub const MAX_IDLE_TIME_BEFORE_QUIT: Duration = Duration::from_secs(600);

/// A single manual verification step.
#[derive(Clone, Debug)]
pub struct QaStep {
    /// 1-based step number within the session.
    pub id: usize,
    /// Prompt or verification question shown to the reviewer.
    pub question: String,
    /// Whether the reviewer marked this step as passed.
    pub passed: bool,
    /// Optional failure notes entered by the reviewer.
    pub notes: Option<String>,
}

/// Stateful manual QA session that records verification steps.
#[derive(Clone, Debug, Default)]
pub struct MasterQaSession {
    /// Title used as the top-level heading of the Markdown report.
    pub title: String,
    /// Recorded verification steps in the order they were run.
    pub steps: Vec<QaStep>,
}

impl MasterQaSession {
    /// Creates an empty manual QA session with the given report `title`.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            steps: Vec::new(),
        }
    }

    /// Prompts the user to verify a step and records the result.
    pub fn verify(&mut self, question: &str) -> bool {
        let passed = Self::prompt(question);
        self.steps.push(QaStep {
            id: self.steps.len() + 1,
            question: question.to_owned(),
            passed,
            notes: None,
        });
        passed
    }

    /// Prompts the user for a verification step with optional notes.
    pub fn verify_with_notes(&mut self, question: &str) -> bool {
        let passed = Self::prompt(question);
        let notes = if passed {
            None
        } else {
            if let Err(error) = writeln!(io::stdout().lock(), "Enter failure notes (optional):") {
                tracing::debug!(%error, "failed to write MasterQA failure-notes prompt");
            }
            Self::read_line(&mut io::stdin().lock()).filter(|notes| !notes.is_empty())
        };
        self.steps.push(QaStep {
            id: self.steps.len() + 1,
            question: question.to_owned(),
            passed,
            notes,
        });
        passed
    }

    /// Returns `true` if at least one step was recorded and every step passed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        !self.steps.is_empty() && self.steps.iter().all(|s| s.passed)
    }

    /// Returns the number of recorded steps that passed.
    #[must_use]
    pub fn passed_count(&self) -> usize {
        self.steps.iter().filter(|s| s.passed).count()
    }

    /// Generates a Markdown test-case management report.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut md = format!("# {}\n\n", self.title);
        md.push_str("| Step | Question | Result | Notes |\n");
        md.push_str("|------|----------|--------|-------|\n");
        for step in &self.steps {
            let result = if step.passed { "PASS" } else { "FAIL" };
            let notes = step.notes.as_deref().unwrap_or("-");
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} |",
                step.id,
                table_cell(&step.question),
                result,
                table_cell(notes)
            );
        }
        let _ = write!(
            md,
            "\n**Summary:** {} / {} steps passed.\n",
            self.passed_count(),
            self.steps.len()
        );
        md
    }

    /// Writes the Markdown report to a file.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating or writing `path` fails.
    pub fn save_markdown<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<std::path::PathBuf, crate::error::SeleniumBaseError> {
        let path = path.as_ref();
        std::fs::write(path, self.to_markdown())?;
        Ok(path.to_owned())
    }

    fn prompt(question: &str) -> bool {
        {
            let mut stdout = io::stdout().lock();
            if let Err(error) = write!(stdout, "Manual QA verification required: {question} [Y/n] ")
                .and_then(|()| stdout.flush())
            {
                tracing::debug!(%error, "failed to write or flush MasterQA prompt");
            }
        }
        let passed = Self::answer(&mut io::stdin().lock());
        if passed.is_none()
            && let Err(error) = writeln!(
                io::stdout().lock(),
                "\nNo answer was given (input is closed); recording the step as failed."
            )
        {
            tracing::debug!(%error, "failed to write MasterQA EOF notice");
        }
        passed.unwrap_or(false)
    }

    /// Reads one answer: Enter or anything but `n` / `no` means yes, as the
    /// `[Y/n]` prompt says. `None` when there was no answer at all, because
    /// input is closed, so an unattended run cannot pass its manual checks.
    fn answer(input: &mut impl BufRead) -> Option<bool> {
        let line = Self::read_line(input)?.to_lowercase();
        Some(!(line == "n" || line == "no"))
    }

    /// One trimmed line, or `None` at end of input or on a read error.
    fn read_line(input: &mut impl BufRead) -> Option<String> {
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim().to_owned()),
        }
    }
}

/// `text` made safe for one cell of a Markdown table.
fn table_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use crate::api::master_qa_model::*;
    use std::io::Cursor;

    fn answer(text: &str) -> Option<bool> {
        MasterQaSession::answer(&mut Cursor::new(text.as_bytes()))
    }

    #[test]
    fn enter_and_yes_pass_and_no_fails() {
        assert_eq!(answer("\n"), Some(true));
        assert_eq!(answer("y\n"), Some(true));
        assert_eq!(answer("yes\n"), Some(true));
        assert_eq!(answer("n\n"), Some(false));
        assert_eq!(answer(" No \n"), Some(false));
    }

    #[test]
    fn closed_input_is_no_answer_and_not_a_pass() {
        assert_eq!(answer(""), None);
    }

    #[test]
    fn a_table_cell_cannot_break_the_table() {
        assert_eq!(table_cell("a | b\nc"), "a \\| b c");
        let mut session = MasterQaSession::new("T");
        session.steps.push(QaStep {
            id: 1,
            question: "is a|b shown?".into(),
            passed: false,
            notes: Some("line 1\nline 2".into()),
        });
        let md = session.to_markdown();
        let row = md
            .lines()
            .find(|l| l.starts_with("| 1 "))
            .expect("matching item should exist");
        assert_eq!(row, "| 1 | is a\\|b shown? | FAIL | line 1 line 2 |");
    }
}

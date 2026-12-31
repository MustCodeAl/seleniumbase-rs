//! `sbrs mkrec` (also `codegen` and `record`): record what you do in a
//! browser, then save it as a test file.
//!
//! This is Python's `sbase mkrec`. [`run_mkrec`] starts a browser in Recorder
//! Mode, waits until the person says they are done (the breakpoint prompt, or
//! SHIFT+ESC in the browser with [`MkrecOptions::esc_end`]), writes the
//! recording under `recordings/` and copies the code file to the name asked
//! for. Unlike Python it runs in this process: no test is compiled first.
//!
//! The pure parts, [`validate_file_name`] and [`MkrecOptions::check`], need no
//! browser, so the command line can refuse a bad name before one starts.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

use crate::api::recorder::SavedRecording;
use crate::common::color::{SyntaxLanguage, banner, format_numbered_code, palette};

use crate::common::shutdown::{Shutdown, Signal};
use crate::{BaseCase, BrowserConfig, SeleniumBaseError};

/// What the breakpoint prompt of `mkrec` tells the person to do.
pub const BREAKPOINT_MESSAGE: &str = "When done recording actions, type \"c\", and press [Enter].";

/// What `mkrec --ee` prints before it waits for SHIFT+ESC.
pub const SHIFT_ESC_MESSAGE: &str = ">>> Use [SHIFT + ESC] in the browser to end recording!";

/// How long `mkrec --ee` waits for SHIFT+ESC (Python waits 600 seconds).
pub const SHIFT_ESC_LIMIT: Duration = Duration::from_secs(600);

/// The name of the Gherkin feature and of the test class in a `mkrec` recording.
const FEATURE: &str = "RecorderTest";

/// The name of the scenario and of the test function in a `mkrec` recording.
const SCENARIO: &str = "test_recording";

/// What `sbrs mkrec FILE` was asked to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MkrecOptions {
    /// The test file to create (`FILE.rs`), relative to the current folder.
    /// A subfolder is allowed (`tests/login.rs`); the recording itself goes
    /// to `recordings/<stem>_rec.rs`.
    pub file: String,
    /// Replace `file` when it exists (`--overwrite`). It is replaced only
    /// after a recording was made, so a failed recording never deletes it.
    pub overwrite: bool,
    /// End the recording with SHIFT+ESC in the browser instead of the
    /// breakpoint prompt (`--ee`).
    pub esc_end: bool,
    /// Also write the Gherkin feature (`--gherkin`, `--rec-gherkin`).
    pub behave: bool,
    /// How long `esc_end` waits for SHIFT+ESC.
    pub limit: Duration,
    /// Colour the banners (`* RECORDING initialized:`, `*** RECORDING
    /// COPIED to:`, ...) with the colours of Python's `sbase mkrec`. Off by
    /// default; the command line turns it on when standard output is a
    /// terminal that allows colour
    /// ([`use_color`](crate::common::color::use_color)).
    pub color: bool,
}

impl MkrecOptions {
    /// The options for creating `file`, with nothing else asked for.
    ///
    /// ```
    /// use seleniumbase_rs::cli::scripts::sb_recorder::MkrecOptions;
    ///
    /// let options = MkrecOptions::new("tests/login.rs");
    /// assert_eq!(options.stem(), "login");
    /// assert!(!options.overwrite && !options.esc_end && !options.behave);
    /// ```
    #[must_use]
    pub fn new(file: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            overwrite: false,
            esc_end: false,
            behave: false,
            limit: SHIFT_ESC_LIMIT,
            color: false,
        }
    }

    /// The first part of the recording's file names: `tests/login.rs` is
    /// recorded as `recordings/login_rec.rs`.
    #[must_use]
    pub fn stem(&self) -> String {
        Path::new(&self.file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("recorded")
            .to_owned()
    }

    /// Checks the file name ([`validate_file_name`]) and that `file` does not
    /// exist yet, unless [`overwrite`](Self::overwrite) is on. Relative to the
    /// current folder.
    ///
    /// # Errors
    ///
    /// Returns a [`RecorderPathError`]. Its text is the message Python prints
    /// after `ERROR: `.
    pub fn check(&self) -> Result<(), RecorderPathError> {
        self.check_in(Path::new("."))
    }

    /// [`check`](Self::check) for a file relative to `dir`.
    ///
    /// # Errors
    ///
    /// Returns a [`RecorderPathError`]. Its text is the message Python prints
    /// after `ERROR: `.
    pub fn check_in(&self, dir: &Path) -> Result<(), RecorderPathError> {
        validate_file_name(&self.file)?;
        if !self.overwrite && dir.join(&self.file).exists() {
            return Err(RecorderPathError::Exists {
                name: self.file.clone(),
            });
        }
        Ok(())
    }
}

/// A file name `mkrec` will not record into.
///
/// [`Display`](std::fmt::Display) is the message Python prints after `ERROR: `.
#[derive(Debug, Error, Eq, PartialEq)]
#[non_exhaustive]
pub enum RecorderPathError {
    /// The name does not end with `.rs`.
    #[error("File name must end with \".rs\"!")]
    Extension,
    /// The name is too short or contains `*`.
    #[error("Invalid file name!")]
    Invalid,
    /// The name starts with `-`.
    #[error("File name cannot start with \"-\"!")]
    LeadingDash,
    /// The path is absolute or leaves the current folder.
    #[error("File must be created in the current directory!")]
    Outside,
    /// `name` is already a file and overwrite is off.
    #[error("File \"{name}\" already exists in this directory!")]
    Exists {
        /// The file name that is already there.
        name: String,
    },
}

/// Python's checks of the file name `mkrec` is given, with `.rs` for `.py`
/// and a subfolder of the current folder allowed.
///
/// # Errors
///
/// Returns a [`RecorderPathError`]. Its text is the message Python prints
/// after `ERROR: `: `File name must end with ".rs"!`, `Invalid file name!`,
/// `File name cannot start with "-"!` or
/// `File must be created in the current directory!` (an absolute path, or one
/// that goes up with `..`).
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::cli::scripts::sb_recorder::validate_file_name;
///
/// assert!(validate_file_name("new_test.rs").is_ok());
/// assert!(validate_file_name("tests/login.rs").is_ok());
/// assert_eq!(
///     validate_file_name("new_test.py").unwrap_err().to_string(),
///     "File name must end with \".rs\"!"
/// );
/// assert_eq!(
///     validate_file_name("../x.rs").unwrap_err().to_string(),
///     "File must be created in the current directory!"
/// );
/// ```
pub fn validate_file_name(file: &str) -> Result<(), RecorderPathError> {
    if !file.ends_with(".rs") {
        return Err(RecorderPathError::Extension);
    }
    if file.contains('*') || file.chars().count() < 4 {
        return Err(RecorderPathError::Invalid);
    }
    if file.starts_with('-') {
        return Err(RecorderPathError::LeadingDash);
    }
    let path = Path::new(file);
    let leaves_the_folder = path.is_absolute()
        || file.starts_with('/')
        || file.contains('\\')
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir));
    if leaves_the_folder {
        return Err(RecorderPathError::Outside);
    }
    Ok(())
}

/// What [`run_mkrec`] did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MkrecOutcome {
    /// The files the recording was written to under `recordings/`; `None`
    /// when nothing was recorded.
    pub saved: Option<SavedRecording>,
    /// The test file the recording was copied to; `None` when nothing was
    /// recorded.
    pub copied_to: Option<PathBuf>,
    /// The recording was ended by Ctrl-C (or SIGTERM) and not by the person
    /// saying they were done. It was saved all the same.
    pub interrupted: bool,
}

/// How the wait for the end of the recording ended.
enum Ended {
    /// The prompt or SHIFT+ESC ended it, or it failed.
    Finished(Result<(), SeleniumBaseError>),
    /// A signal ended it.
    Signal(Signal),
}

/// Waits until the person is done: the breakpoint prompt, or SHIFT+ESC.
async fn wait_for_the_end(
    sb: &mut BaseCase,
    options: &MkrecOptions,
    out: &mut dyn Write,
) -> Result<(), SeleniumBaseError> {
    if options.esc_end {
        writeln!(out, "\n\n{}", shift_esc_banner(options.color))?;
        out.flush()?;
        sb.wait_for_recorder_end(options.limit).await?;
        return Ok(());
    }
    match sb.recorder_breakpoint(BREAKPOINT_MESSAGE).await {
        // `q` at the prompt: stop, and keep what was recorded.
        Ok(()) => Ok(()),
        Err(_) if sb.is_skipped() => Ok(()),
        Err(other) => Err(other),
    }
}

/// Records in a browser and writes the test: Python's `sbase mkrec FILE`.
///
/// `config` is the browser to start; Recorder Mode, printing and the
/// ESC-ends-the-test key are set here. A start page in the configuration
/// (`--url`) is opened before recording starts. In order:
///
/// 1. [`MkrecOptions::check`] and `* RECORDING initialized: FILE`.
/// 2. The browser starts in Recorder Mode and the recording is named after
///    the file.
/// 3. With [`MkrecOptions::esc_end`] it waits for SHIFT+ESC in the browser
///    (and prints how); otherwise the `[RECORDER BREAKPOINT]` prompt waits for
///    `c` and Enter. Ctrl-C ends the wait and saves what was recorded.
/// 4. The recording is written (`>>> RECORDING SAVED as: recordings/x_rec.rs`,
///    then the file with line numbers) and the browser quits.
/// 5. The code file is copied over `file` (`*** RECORDING COPIED to: FILE`),
///    and with [`MkrecOptions::behave`] the feature is shown
///    (`*** BEHAVE RECORDING at: recordings/features/x_rec.feature`).
///
/// An existing `file` is replaced only in step 5, so a recording that fails
/// never deletes it.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a bad file name, a browser
/// that is not Chromium-based, and the driver's error when the browser cannot
/// be started or reached. `Ok` with no files in the outcome means nothing was
/// recorded.
pub async fn run_mkrec(
    config: BrowserConfig,
    options: &MkrecOptions,
    out: &mut dyn Write,
) -> Result<MkrecOutcome, SeleniumBaseError> {
    options.check().map_err(|error| {
        SeleniumBaseError::invalid_config(format!("{error:#}")).with_source(error)
    })?;
    writeln!(
        out,
        "\n{}\n",
        initialized_banner(&options.file, options.color)
    )?;
    out.flush()?;

    // The recording prints the code file, as `sbase print FILE -n` does for
    // Python, and a plain ESC must keep pausing the recorder, not end it.
    let mut builder = config
        .into_builder()
        .recorder_mode(true)
        .recording_print(true)
        .esc_end(false);

    if options.behave {
        builder = builder.recording_gherkin(true);
    }
    let config = builder.build()?;
    let mut shutdown = Shutdown::install()?;
    let mut sb = BaseCase::new(config).await?;
    sb.set_recording_target(&options.stem(), FEATURE, SCENARIO);
    if let Err(error) = sb.activate_recorder().await {
        if let Err(quit_error) = sb.quit().await {
            tracing::warn!(error = %quit_error, "failed to quit browser after recorder setup error");
        }
        return Err(error);
    }

    let ended = tokio::select! {
        result = wait_for_the_end(&mut sb, options, out) => Ended::Finished(result),
        signal = shutdown.recv() => Ended::Signal(signal),
    };
    let interrupted = match ended {
        Ended::Finished(Ok(())) => false,
        Ended::Finished(Err(error)) => {
            if let Err(quit_error) = sb.quit().await {
                tracing::warn!(error = %quit_error, "failed to quit browser after recorder error");
            }
            return Err(error);
        }
        Ended::Signal(signal) => {
            writeln!(out, "\n{signal} received; saving the recording.")?;
            true
        }
    };

    let saved = sb.finish_recording().await;
    let quit = sb.quit().await;
    let saved = saved?;
    quit?;

    let Some(saved) = saved else {
        return Ok(MkrecOutcome {
            saved: None,
            copied_to: None,
            interrupted,
        });
    };
    let code = saved.code.clone();
    let file = options.file.clone();
    let copied_to = tokio::task::spawn_blocking(move || copy_recording(&code, &file))
        .await
        .map_err(|error| {
            SeleniumBaseError::invalid_config(format!("copy recording task failed: {error:#}"))
                .with_source(error)
        })??;
    writeln!(out, "\n{}\n", copied_banner(&options.file, options.color))?;
    if let Some(feature) = &saved.feature {
        let text = tokio::fs::read_to_string(feature).await?;
        print_numbered_str(out, &text, options.color)?;
        writeln!(out, "\n{}\n", behave_banner(feature, options.color))?;
    }
    out.flush()?;
    Ok(MkrecOutcome {
        saved: Some(saved),
        copied_to: Some(copied_to),
        interrupted,
    })
}

/// `ERROR: MESSAGE` in bold red when `color` is set: what `sbrs mkrec`
/// prints for a bad file name or when nothing was recorded.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::cli::scripts::sb_recorder::error_banner;
///
/// assert_eq!(error_banner("Invalid file name!", false), "ERROR: Invalid file name!");
/// ```
#[must_use]
pub fn error_banner(message: &str, color: bool) -> String {
    palette::BANNER_ERROR.paint(format!("ERROR: {message}"), color)
}

/// `* RECORDING initialized: FILE`: the label in bold cyan and the file name in bold green.
fn initialized_banner(file: &str, color: bool) -> String {
    banner(
        "* RECORDING initialized:",
        palette::BANNER_LABEL,
        "",
        file,
        color,
    )
}

/// `*** RECORDING COPIED to: FILE`: the stars in bold yellow and the file name in bold green.
fn copied_banner(file: &str, color: bool) -> String {
    banner(
        "***",
        palette::BANNER_MARK,
        " RECORDING COPIED to:",
        file,
        color,
    )
}

/// `*** BEHAVE RECORDING at: PATH`, coloured like [`copied_banner`].
fn behave_banner(feature: &Path, color: bool) -> String {
    banner(
        "***",
        palette::BANNER_MARK,
        " BEHAVE RECORDING at:",
        &feature.display().to_string(),
        color,
    )
}

/// Copies the recording `code` over `file`, making the folders of `file`.
fn copy_recording(code: &Path, file: &str) -> Result<PathBuf, SeleniumBaseError> {
    let target = PathBuf::from(file);
    if let Some(parent) = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(code, &target)?;
    Ok(target)
}

/// `>>> Use [SHIFT + ESC] in the browser to end recording!`, coloured when `color` is set.
#[must_use]
fn shift_esc_banner(color: bool) -> String {
    let mark = palette::BANNER_MARK.paint(">>>", color);
    let body =
        palette::BANNER_LABEL.paint(" Use [SHIFT + ESC] in the browser to end recording!", color);
    format!("{mark}{body}")
}

/// Prints `text` with 1-based line numbers and syntax highlighting (via `bat` or
/// built-in Gherkin highlighter) when `color` is `true`, or plain lines when
/// `color` is `false`.
fn print_numbered_str(
    out: &mut dyn Write,
    text: &str,
    color: bool,
) -> Result<(), SeleniumBaseError> {
    let rendered = format_numbered_code(
        text,
        SyntaxLanguage::Gherkin,
        Some("recording.feature"),
        color,
    );
    writeln!(out)?;
    out.write_all(rendered.as_bytes())?;
    Ok(())
}

/// The file with a line number before each line, as `sbase print FILE -n` shows it.
#[cfg(test)]
fn print_numbered(out: &mut dyn Write, path: &Path, color: bool) -> Result<(), SeleniumBaseError> {
    let text = std::fs::read_to_string(path)?;
    print_numbered_str(out, &text, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_is_refused_with_the_message_python_prints() {
        for (name, message) in [
            ("new_test.py", "File name must end with \".rs\"!"),
            ("new_test", "File name must end with \".rs\"!"),
            ("*.rs", "Invalid file name!"),
            ("a*b.rs", "Invalid file name!"),
            (".rs", "Invalid file name!"),
            ("-x.rs", "File name cannot start with \"-\"!"),
            (
                "/tmp/x.rs",
                "File must be created in the current directory!",
            ),
            ("../x.rs", "File must be created in the current directory!"),
            (
                "a/../../x.rs",
                "File must be created in the current directory!",
            ),
            ("a\\b.rs", "File must be created in the current directory!"),
        ] {
            assert_eq!(
                validate_file_name(name)
                    .expect_err("validate file name should fail")
                    .to_string(),
                message,
                "{name}"
            );
        }
    }

    #[test]
    fn a_file_in_the_current_folder_or_below_it_is_fine() {
        for name in ["a.rs", "new_test.rs", "tests/login.rs", "tests/a/b.rs"] {
            assert_eq!(validate_file_name(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn the_stem_is_the_file_name_without_folders_and_extension() {
        assert_eq!(MkrecOptions::new("tests/login.rs").stem(), "login");
        assert_eq!(MkrecOptions::new("new_test.rs").stem(), "new_test");
    }

    #[test]
    fn an_existing_file_is_refused_unless_it_may_be_overwritten() {
        let dir = tempfile::tempdir().expect("create temp directory");
        std::fs::write(dir.path().join("taken.rs"), "keep me").expect("write test file");
        let mut options = MkrecOptions::new("taken.rs");

        assert_eq!(
            options
                .check_in(dir.path())
                .expect_err("check in should fail")
                .to_string(),
            "File \"taken.rs\" already exists in this directory!"
        );
        options.overwrite = true;
        assert_eq!(options.check_in(dir.path()), Ok(()));
        assert_eq!(MkrecOptions::new("free.rs").check_in(dir.path()), Ok(()));
    }

    #[test]
    fn the_copy_makes_the_folders_and_replaces_an_old_file() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let code = dir.path().join("x_rec.rs");
        std::fs::write(&code, "new").expect("write test file");
        let file = dir.path().join("tests").join("x.rs");
        std::fs::create_dir_all(file.parent().expect("path should have parent directory"))
            .expect("create directory");
        std::fs::write(&file, "old").expect("write test file");

        let copied = copy_recording(&code, file.to_str().expect("convert to UTF-8 string"))
            .expect("copy recording should succeed");

        assert_eq!(copied, file);
        assert_eq!(
            std::fs::read_to_string(&file).expect("read file to string"),
            "new"
        );
    }

    #[test]
    fn the_banners_are_plain_text_without_colour() {
        assert_eq!(
            initialized_banner("new_test.rs", false),
            "* RECORDING initialized: new_test.rs"
        );
        assert_eq!(
            copied_banner("new_test.rs", false),
            "*** RECORDING COPIED to: new_test.rs"
        );
        assert_eq!(
            behave_banner(Path::new("recordings/features/x_rec.feature"), false),
            "*** BEHAVE RECORDING at: recordings/features/x_rec.feature"
        );
    }

    #[test]
    fn the_banners_use_modern_terminal_colors() {
        assert_eq!(
            initialized_banner("new_test.rs", true),
            "\x1b[36;1m* RECORDING initialized:\x1b[0m \x1b[32;1mnew_test.rs\x1b[0m"
        );
        assert_eq!(
            copied_banner("new_test.rs", true),
            "\x1b[33;1m***\x1b[0m RECORDING COPIED to: \x1b[32;1mnew_test.rs\x1b[0m"
        );
        assert_eq!(
            behave_banner(Path::new("recordings/features/x_rec.feature"), true),
            "\x1b[33;1m***\x1b[0m BEHAVE RECORDING at: \x1b[32;1mrecordings/features/x_rec.feature\x1b[0m"
        );
    }

    #[test]
    fn an_error_is_the_whole_message_in_bold_red() {
        assert_eq!(
            error_banner("File name must end with \".rs\"!", false),
            "ERROR: File name must end with \".rs\"!"
        );
        assert_eq!(
            error_banner("Invalid file name!", true),
            "\x1b[31;1mERROR: Invalid file name!\x1b[0m"
        );
    }

    #[test]

    fn colour_is_off_unless_the_caller_asks_for_it() {
        assert!(!MkrecOptions::new("x.rs").color);
    }

    #[test]

    fn a_feature_is_shown_with_line_numbers() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let feature = dir.path().join("x_rec.feature");
        std::fs::write(
            &feature,
            "Feature: RecorderTest\n  Scenario: test_recording\n",
        )
        .expect("write test file");
        let mut out = Vec::new();

        print_numbered(&mut out, &feature, false).expect("print numbered should succeed");

        let shown = String::from_utf8(out).expect("decode UTF-8");
        assert!(shown.contains("   1  Feature: RecorderTest\n"), "{shown}");
        assert!(
            shown.contains("   2    Scenario: test_recording\n"),
            "{shown}"
        );

        let mut colored = Vec::new();
        print_numbered(&mut colored, &feature, true).expect("print numbered should succeed");
        let colored_shown = String::from_utf8(colored).expect("decode UTF-8");
        assert!(colored_shown.contains('\x1b'), "{colored_shown:?}");
        let stripped = crate::common::color::strip_ansi(&colored_shown);
        assert!(
            stripped.contains("   1 │ Feature: RecorderTest"),
            "{stripped:?}"
        );
        assert!(shift_esc_banner(false).contains(SHIFT_ESC_MESSAGE));
        assert!(shift_esc_banner(true).contains("\x1b[33;1m>>>\x1b[0m"));
    }
}

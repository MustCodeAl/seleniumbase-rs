use crate::SeleniumBaseError;
use crate::api::base_case::BaseCase;

/// Pauses the test with the browser open so a person can record by hand: the
/// function form of [`BaseCase::recorder_breakpoint`](crate::BaseCase::recorder_breakpoint),
/// for a test that reads best with the breakpoint as a plain call.
///
/// ```no_run
/// use seleniumbase_rs::api::recorder::recorder_breakpoint;
/// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// sb.open("https://example.com").await?;
/// recorder_breakpoint(sb, "Click what you want to test").await?;
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// See [`BaseCase::recorder_breakpoint`](crate::BaseCase::recorder_breakpoint).
pub async fn recorder_breakpoint(
    sb: &mut BaseCase,
    message: &str,
) -> Result<(), SeleniumBaseError> {
    sb.recorder_breakpoint(message).await
}

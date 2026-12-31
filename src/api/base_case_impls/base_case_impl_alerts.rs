// Alert helpers.

impl BaseCase {
    /// Waits up to `timeout` for an alert and returns a handle on it, as
    /// [`switch_to_alert`](Self::switch_to_alert) does with its own timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert appears in time.
    pub async fn wait_for_and_switch_to_alert(
        &self,
        timeout: Duration,
    ) -> Result<Alert, SeleniumBaseError> {
        self.run_switch_to_alert(Some(timeout)).await
    }
}

// Runtime parity wrappers delegating `BaseCase` methods to `sb_cdp::Page`
// (and WebDriver BiDi for `apply_policy`). Included in `base_case.rs`.

/// Unified handle returned by [`BaseCase::apply_policy`] across attached Pure CDP
/// and WebDriver BiDi sessions.
#[derive(Debug)]
#[non_exhaustive]
pub enum PolicyHandle {
    /// Policy applied to the attached Pure CDP browser.
    Cdp(Option<crate::sb_cdp::BrowserInterception>),
    /// Policy applied over WebDriver BiDi.
    WebDriverBidi(crate::browser::session::WebDriverBidiPolicyHandle),
}

impl PolicyHandle {
    /// Stops any installed runtime interception rules and removes BiDi preload scripts.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if disabling CDP/BiDi interception or preload scripts fails.
    pub async fn stop(self) -> Result<(), SeleniumBaseError> {
        match self {
            Self::Cdp(Some(interception)) => interception.stop().await,
            Self::Cdp(None) => Ok(()),
            Self::WebDriverBidi(handle) => handle.stop().await,
        }
    }
}

impl BaseCase {
    fn require_pure_cdp_page(
        &self,
        method: &str,
    ) -> Result<crate::sb_cdp::Page, SeleniumBaseError> {
        self.pure_cdp_page().ok_or_else(|| {
            SeleniumBaseError::unsupported(format!(
                "{method} requires an attached Pure CDP page (cdp_url, cdp_discovery, or BrowserSession::attach_page)"
            ))
        })
    }

    /// Starts recording screencast frames using [`VideoOptions::default`](crate::sb_cdp::VideoOptions::default).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached, or
    /// [`ErrorKind::CdpDriver`] if `Page.startScreencast` fails.
    pub async fn start_video(&self) -> Result<crate::sb_cdp::VideoRecorder, SeleniumBaseError> {
        self.require_pure_cdp_page("start_video")?
            .start_video()
            .await
    }

    /// Starts recording screencast frames with custom [`VideoOptions`](crate::sb_cdp::VideoOptions).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached, or
    /// [`ErrorKind::CdpDriver`] if `Page.startScreencast` fails.
    pub async fn start_video_with(
        &self,
        options: crate::sb_cdp::VideoOptions,
    ) -> Result<crate::sb_cdp::VideoRecorder, SeleniumBaseError> {
        self.require_pure_cdp_page("start_video_with")?
            .start_video_with(options)
            .await
    }

    /// Starts precise JavaScript coverage collection with [`CoverageOptions::default`](crate::sb_cdp::CoverageOptions::default).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached, or
    /// [`ErrorKind::CdpDriver`] if CDP `Profiler` commands fail.
    pub async fn start_js_coverage(
        &self,
    ) -> Result<crate::sb_cdp::JsCoverageRecorder, SeleniumBaseError> {
        self.require_pure_cdp_page("start_js_coverage")?
            .start_js_coverage()
            .await
    }

    /// Starts precise JavaScript coverage collection with custom [`CoverageOptions`](crate::sb_cdp::CoverageOptions).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached, or
    /// [`ErrorKind::CdpDriver`] if CDP `Profiler` commands fail.
    pub async fn start_js_coverage_with(
        &self,
        options: crate::sb_cdp::CoverageOptions,
    ) -> Result<crate::sb_cdp::JsCoverageRecorder, SeleniumBaseError> {
        self.require_pure_cdp_page("start_js_coverage_with")?
            .start_js_coverage_with(options)
            .await
    }

    /// Enables the `WebAuthn` domain and attaches a virtual authenticator with `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached, or
    /// [`ErrorKind::CdpDriver`] if the browser rejects the `WebAuthn` commands.
    pub async fn add_virtual_authenticator(
        &self,
        options: crate::sb_cdp::VirtualAuthenticatorOptions,
    ) -> Result<crate::sb_cdp::VirtualAuthenticator, SeleniumBaseError> {
        self.require_pure_cdp_page("add_virtual_authenticator")?
            .add_virtual_authenticator(options)
            .await
    }

    /// Returns a [`VirtualClock`](crate::sb_cdp::VirtualClock) handle to freeze,
    /// set, or fast-forward browser time.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached.
    pub fn clock(&self) -> Result<crate::sb_cdp::VirtualClock, SeleniumBaseError> {
        Ok(self.require_pure_cdp_page("clock")?.clock())
    }

    /// Replays recorded responses from `har` using [`HarReplayOptions::default`](crate::sb_cdp::HarReplayOptions::default).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached,
    /// [`ErrorKind::Parse`] if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`] if enabling request interception fails.
    pub async fn replay_har(
        &self,
        har: &crate::sb_cdp::Har,
    ) -> Result<crate::sb_cdp::HarReplayer, SeleniumBaseError> {
        self.require_pure_cdp_page("replay_har")?
            .replay_har(har)
            .await
    }

    /// Replays recorded responses from `har` with custom [`HarReplayOptions`](crate::sb_cdp::HarReplayOptions).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached,
    /// [`ErrorKind::Parse`] if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`] if enabling request interception fails.
    pub async fn replay_har_with(
        &self,
        har: &crate::sb_cdp::Har,
        options: crate::sb_cdp::HarReplayOptions,
    ) -> Result<crate::sb_cdp::HarReplayer, SeleniumBaseError> {
        self.require_pure_cdp_page("replay_har_with")?
            .replay_har_with(har, options)
            .await
    }

    /// Loads a `.har` file from `path` and replays it with `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when no Pure CDP page is attached,
    /// [`ErrorKind::Io`] / [`ErrorKind::Json`] if reading `path` fails,
    /// [`ErrorKind::Parse`] if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`] if enabling interception fails.
    pub async fn replay_har_file(
        &self,
        path: impl AsRef<Path>,
        options: crate::sb_cdp::HarReplayOptions,
    ) -> Result<crate::sb_cdp::HarReplayer, SeleniumBaseError> {
        self.require_pure_cdp_page("replay_har_file")?
            .replay_har_file(path, options)
            .await
    }

    /// Applies a reusable [`BrowserPolicy`](crate::sb_cdp::BrowserPolicy) via the
    /// attached Pure CDP browser or via WebDriver BiDi (`bidi_apply_policy`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] when neither a Pure CDP page nor a
    /// BiDi-capable WebDriver session is active, or [`ErrorKind::CdpDriver`] /
    /// [`ErrorKind::WebDriver`] if installing scripts or intercepts fails.
    pub async fn apply_policy(
        &self,
        policy: &crate::sb_cdp::BrowserPolicy,
    ) -> Result<PolicyHandle, SeleniumBaseError> {
        if let Some(page) = self.pure_cdp_page() {
            let handle = page.browser().apply_policy(policy).await?;
            return Ok(PolicyHandle::Cdp(handle));
        }
        if let Err(err) = self.session.bidi().await {
            return Err(SeleniumBaseError::unsupported(
                "apply_policy requires an attached Pure CDP page or a BiDi-capable WebDriver session",
            )
            .with_source(err));
        }
        let handle = self.bidi_apply_policy(policy).await?;
        Ok(PolicyHandle::WebDriverBidi(handle))
    }

    #[cfg(all(feature = "plugins", feature = "testing"))]
    pub(crate) fn test_plugin_parts(
        &self,
    ) -> Option<(
        &seleniumbase_rs_plugin::PluginSet,
        Option<Box<dyn seleniumbase_rs_plugin::PageHandle + Send + Sync + '_>>,
    )> {
        if let Some((set, page)) = self.session.test_plugin_parts() {
            return (!set.is_empty()).then_some((set, page));
        }
        if let Some(page) = self.pure_cdp_page() {
            let set = self.config.plugins();
            return (!set.is_empty()).then(|| {
                let handle: Box<dyn seleniumbase_rs_plugin::PageHandle + Send + Sync + '_> =
                    Box::new(page);
                (set, Some(handle))
            });
        }
        let set = self.config.plugins();
        (!set.is_empty()).then_some((set, None))
    }
}

#[cfg(test)]
mod tests_base_case_runtime {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use crate::sb_cdp::{
        Browser, BrowserPolicy, CoverageOptions, Har, HarReplayOptions, Rule, VideoOptions,
        VirtualAuthenticatorOptions,
    };
    use serde_json::json;

    async fn attached_cdp_case() -> (BaseCase, crate::sb_cdp::MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let page = browser
            .default_page()
            .await
            .expect("mocked browser has a default page");
        let session = BrowserSession::attach_page(page);
        (
            BaseCase::with_session(BrowserConfig::default(), session),
            mock,
        )
    }

    #[tokio::test]
    async fn runtime_wrappers_return_unsupported_without_cdp_page() {
        let sb = BaseCase::without_session(BrowserConfig::default());
        let har = Har::from_json(r#"{"log":{"version":"1.2","creator":{"name":"test","version":"1.0"},"entries":[]}}"#).expect("valid empty HAR");
        let policy = BrowserPolicy::new();

        assert!(matches!(
            sb.start_video().await.expect_err("start video should fail").kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.start_video_with(VideoOptions::default())
                .await
                .expect_err("start video with should fail")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.start_js_coverage().await.expect_err("start js coverage should fail").kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.start_js_coverage_with(CoverageOptions::default())
                .await
                .expect_err("start js coverage with should fail")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.add_virtual_authenticator(VirtualAuthenticatorOptions::default())
                .await
                .expect_err("add virtual authenticator should fail")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.clock().expect_err("clock should fail").kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.replay_har(&har).await.expect_err("replay har should fail").kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.replay_har_with(&har, HarReplayOptions::default())
                .await
                .expect_err("replay har with should fail")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.replay_har_file("missing.har", HarReplayOptions::default())
                .await
                .expect_err("replay har file should fail")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb.apply_policy(&policy).await.expect_err("apply policy should fail").kind(),
            ErrorKind::Unsupported(_)
        ));
    }

    #[tokio::test]
    async fn apply_policy_returns_unsupported_on_non_bidi_webdriver() {
        let driver = MockWebDriver::start(json!({ "browserName": "chrome" }), |_| {
            Reply::Value(Value::Null)
        });
        let sb = driver.base_case().await;
        let err = sb.apply_policy(&BrowserPolicy::new()).await.expect_err("apply policy should fail");
        assert!(matches!(err.kind(), ErrorKind::Unsupported(_)), "{err:?}");
    }

    #[tokio::test]
    async fn runtime_wrappers_delegate_to_attached_pure_cdp_page() {
        let (sb, mock) = attached_cdp_case().await;
        mock.reply(
            "WebAuthn.addVirtualAuthenticator",
            json!({ "authenticatorId": "auth-1" }),
        );

        let clock = sb.clock().expect("clock succeeds");
        clock.install(Some(1_700_000_000_000)).await.expect("install item");
        assert!(
            !mock.calls_to("Emulation.setVirtualTimePolicy").is_empty(),
            "clock delegates to Emulation.setVirtualTimePolicy"
        );

        let recorder = sb.start_video().await.expect("start_video succeeds");
        assert!(
            !mock.calls_to("Page.startScreencast").is_empty(),
            "start_video delegates to Page.startScreencast"
        );
        let capture = recorder.stop().await.expect("stop_video succeeds");
        assert_eq!(capture.frames().len(), 0);

        let coverage = sb
            .start_js_coverage_with(CoverageOptions::default())
            .await
            .expect("start_js_coverage_with succeeds");
        assert!(
            !mock.calls_to("Profiler.startPreciseCoverage").is_empty(),
            "start_js_coverage_with delegates to Profiler.startPreciseCoverage"
        );
        let report = coverage.stop().await.expect("stop_js_coverage succeeds");
        assert!(report.scripts.is_empty());

        let auth = sb
            .add_virtual_authenticator(VirtualAuthenticatorOptions::default())
            .await
            .expect("add_virtual_authenticator succeeds");
        assert_eq!(auth.id(), "auth-1");

        let har = Har::from_json(r#"{"log":{"version":"1.2","creator":{"name":"test","version":"1.0"},"entries":[]}}"#).expect("valid HAR");
        let replayer = sb.replay_har(&har).await.expect("replay_har succeeds");
        replayer.stop().await.expect("stop session or service");

        let policy = BrowserPolicy::new().intercept_rule(Rule::block().site("ads.example.com"));
        let handle = sb
            .apply_policy(&policy)
            .await
            .expect("apply_policy succeeds");
        handle.stop().await.expect("policy handle stops cleanly");
    }
}

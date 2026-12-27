//! The contract with `seleniumbase-rs-stealth`, the experimental stealth layer (identity,
//! client, network, and session modules) that builds on this crate's public API.
//!
//! Fingerprint, evasion, and randomization modules moved to `seleniumbase-rs-stealth` in v0.10.0;
//! this file pins only the core crate API that `seleniumbase-rs-stealth` imports and calls (zero
//! `evasion`/`fingerprint` imports from `seleniumbase-rs`).
//!
//! The stealth repository depends on this crate by git, so it takes whatever its lockfile holds
//! and meets a change here the day it updates. This file is what makes that day a planned one. It
//! has two parts:
//!
//! * `imports`: the `use` lines of the stealth repository that name a `seleniumbase_rs::` item,
//!   verbatim, one block each (so the same name can be imported twice), plus the paths it writes
//!   in code and in rustdoc links. If a change here removes or renames one, this file stops
//!   compiling, and the error names the item.
//! * `calls`: the signatures the stealth crates depend on, as they call them. A function here
//!   mirrors a call site (the file is named above it) and is compiled, never run. A changed
//!   argument or return type breaks it.
//!
//! When this fails to compile, change this file in the same commit as the change that broke it,
//! and list what the stealth repository has to change in the commit message. Do not add a shim:
//! the crate has no users yet, and the stealth repository follows.
//!
//! `scripts/check-consumers.sh stealth` (`mise run contracts`) reads the stealth checkout and fails
//! when it imports a `seleniumbase_rs::` path that is not in this file, so the list cannot lag.
//!
//! `seleniumbase-rs-stealth` enables the `plugins` feature on `seleniumbase-rs` (and `test-util` in
//! dev-dependencies for `Browser::new_mocked` and `MockCtrl`), so `plugin_api` items are behind
//! `#[cfg(feature = "plugins")]` and mocked browser items are behind `#[cfg(feature = "test-util")]`.

#[allow(
    dead_code,
    unused_imports,
    clippy::unused_async,
    clippy::items_after_statements,
    reason = "compile-time API surface verification for stealth crates"
)]
mod imports {
    //! The imports of the stealth repository, as written there.

    // `BaseCase`, `BrowserConfig`, `BrowserSession`, `WebRtcPolicy`, BiDi auth/intercept, and `browser::*`.
    const _: () = {
        use seleniumbase_rs::{
            AuthAction, AuthCredentials, BaseCase, BidiNetworkEvent, BrowserConfig, Cookie,
            InterceptGuard, InterceptPhase, RequestId,
        };
    };
    const _: () = {
        use seleniumbase_rs::WebRtcPolicy;
    };
    const _: () = {
        use seleniumbase_rs::tokio::test;
    };
    const _: () = {
        use seleniumbase_rs::prelude;
    };
    const _: () = {
        use seleniumbase_rs::prelude::{
            AccessibilityImpact, AccessibilityOptions, AccessibilityOptionsBuilder,
            AccessibilityReport, AccessibilitySource, AccessibilityViolation, AssertionApi,
            BaseCase, Browser, BrowserApi, BrowserConfig, BrowserConfigBuilder, BrowserKind,
            BrowserSession, By, Captcha, CaptchaApi, CdpBrowser, ColorScheme, Cookie, Cookies,
            DriverError, DriverErrorKind, DriverMode, Element, ElementApi, Emulation, ErrorKind,
            ErrorRemediation, FirefoxBidiBrowser, FirefoxBidiOptions, FirefoxBidiOptionsBuilder,
            HarExportFormat, ImageFormat, Key, Keys, LaunchOptions, LaunchOptionsBuilder,
            LoadState, Locator, MediaOptions, MediaType, NetworkResponseEvent, NetworkState,
            NetworkThrottle, Page, PdfOptions, Proxy, ProxyPreset, ReducedMotion, ResilientLocator,
            Result, ResultExt, RetryPolicy, RoleOptions, RunSettings, RunSettingsBuilder, SameSite,
            ScreenshotApi, ScreenshotOptions, SelectBy, Selector, SelectorRef, SeleniumBaseError,
            SolveOptions, Solved, Storage, TextMatch, TlsSettings, WcagLevel, Window,
            install_panic_hook, run_browser_test, run_cdp_test, tokio,
        };
    };
    const _: () = {
        use seleniumbase_rs::browser::config::Browser;
    };
    const _: () = {
        use seleniumbase_rs::browser::config::{Browser, BrowserConfig, DriverMode};
    };
    const _: () = {
        use seleniumbase_rs::browser::devtools;
        use seleniumbase_rs::browser::devtools::CdpClient;
    };
    const _: () = {
        use seleniumbase_rs::browser::options::{
            BrowserSettings, CapabilityOverrides, FirefoxPreference, ProxySettings,
        };
    };
    const _: () = {
        use seleniumbase_rs::browser::session::BrowserSession;
    };

    // `sb_cdp`, `sb_cdp::human`, and `undetected`.
    const _: () = {
        use seleniumbase_rs::sb_cdp;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::LaunchOptions;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{LaunchOptions, Proxy};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{LaunchOptions, Page};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, Page};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::SameSite;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Page, Proxy};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::Captcha;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Cookie, SameSite};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::Cookie;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page, SessionStore};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{LaunchOptions, SessionStore};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{CdpEvent, Page, Session, SolveOptions};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, BrowserContext, ContextOptions, Page};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::{
            Browser, Button, ContextOptions, LaunchOptions, LaunchOptionsBuilder, Page, Point,
            Rule, WorkerOverrides,
        };
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::human::{behavior, humanize};
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::human::behavior::Behavior;
    };
    const _: () = {
        use seleniumbase_rs::sb_cdp::human::humanize::Rng;
    };
    const _: () = {
        use seleniumbase_rs::undetected::{dprocess, patcher, reactor};
    };

    // Items the stealth tests and examples import, which need `test-util`.
    #[cfg(feature = "test-util")]
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, MockCtrl};
    };
    #[cfg(feature = "test-util")]
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, MockCtrl, Page};
    };
    #[cfg(feature = "test-util")]
    const _: () = {
        use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, MockCtrl};
    };

    // `plugin_api` items (`seleniumbase-rs-stealth` enables `features = ["plugins"]`).
    #[cfg(feature = "plugins")]
    const _: () = {
        use seleniumbase_rs::plugin_api::{
            BrowserFamily, BrowserHandle, Capability, Category, Engine, HostInfo, HostScope,
            LaunchContext, LaunchSettings, Metadata, PageHandle, Plugin, PluginError, PluginSet,
            Requirements, Result, WebRtcPolicy, async_trait, switch_policy,
        };
    };

    #[cfg(feature = "plugins")]
    fn plugin_paths_in_code() {
        let _ = seleniumbase_rs::plugin_api::BrowserFamily::Chromium;
    }

    // The error, proxy list, retry and shutdown helpers, and the URL normaliser.
    const _: () = {
        use seleniumbase_rs::error::SeleniumBaseError;
    };
    const _: () = {
        use seleniumbase_rs::{ErrorKind, SeleniumBaseError};
    };
    const _: () = {
        use seleniumbase_rs::config::proxy_list::{
            ProxyEntry, ProxyList, ProxyOutcome, RotationStrategy,
        };
    };
    const _: () = {
        use seleniumbase_rs::utilities::retry::RateLimiter;
    };
    const _: () = {
        use seleniumbase_rs::utilities::retry::RetryPolicy;
    };
    const _: () = {
        use seleniumbase_rs::utilities::retry::{RetryPolicy, poll_until};
    };
    const _: () = {
        use seleniumbase_rs::utils::urls::normalize_page_url;
    };
    const _: () = {
        use seleniumbase_rs::common::shutdown::{cleanup_within, spawn_cleanup, timeout_from_env};
    };
    const _: () = {
        use seleniumbase_rs::common::shutdown::cleanup_within;
    };

    // The facade crate (src/lib.rs) re-exports the whole of the core crate.
    pub mod facade {
        pub use seleniumbase_rs::*;
    }

    /// `[`Page::goto`](seleniumbase_rs::sb_cdp::Page::goto)` is linked from the fetch code, and
    /// every fetch calls it with a `&str`.
    async fn goto_is_called_with_a_str(
        page: &seleniumbase_rs::sb_cdp::Page,
    ) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
        let goto = seleniumbase_rs::sb_cdp::Page::goto;
        goto(page, "https://example.com/").await
    }

    // Paths the stealth crates write in code or in rustdoc links, not in a `use` line.
    fn paths_in_code(error: &seleniumbase_rs::SeleniumBaseError) {
        let _ = seleniumbase_rs::SeleniumBaseError::stealth("a stealth failure".to_owned());
        let _ = seleniumbase_rs::SeleniumBaseError::from(std::io::Error::other("io"));
        let _ = matches!(
            error.kind(),
            seleniumbase_rs::ErrorKind::InvalidConfig(_)
                | seleniumbase_rs::ErrorKind::Io(_)
                | seleniumbase_rs::ErrorKind::Json(_)
                | seleniumbase_rs::ErrorKind::Stealth { .. }
                | seleniumbase_rs::error::ErrorKind::SessionNotStarted
        );
        let _ = [
            seleniumbase_rs::WebRtcPolicy::DisableNonProxiedUdp,
            seleniumbase_rs::WebRtcPolicy::PublicAndPrivateInterfaces,
            seleniumbase_rs::WebRtcPolicy::PublicInterfaceOnly,
        ];
        let _ = seleniumbase_rs::AuthAction::ProvideCredentials {
            credentials: seleniumbase_rs::AuthCredentials::basic("user", "pass"),
        };
        let _ = seleniumbase_rs::BrowserConfig::default();
        let _ = seleniumbase_rs::BrowserSession::disconnected;
        let _ = seleniumbase_rs::Cookie::new("name", "value");
        let _ = seleniumbase_rs::RequestId::from("req-1".to_owned());
        let _ = seleniumbase_rs::sb_cdp::LaunchOptionsBuilder::browser;
        let _ = seleniumbase_rs::sb_cdp::Proxy::has_credentials;
        // The identity file and the wire measurements spell a browser with `as_str`.
        let _ = seleniumbase_rs::browser::config::Browser::Chrome.as_str();
        let _ = goto_is_called_with_a_str;
        let _: Option<seleniumbase_rs::sb_cdp::BrowserPool> = None;
        let _: Option<seleniumbase_rs::sb_cdp::SessionStore> = None;
        let _: Option<seleniumbase_rs::browser::options::BrowserSettings> = None;
        let _: Option<seleniumbase_rs::browser::options::ProxySettings> = None;
    }

    #[cfg(feature = "test-util")]
    fn mocked_paths_in_code() {
        let _ = seleniumbase_rs::sb_cdp::Browser::new_mocked;
        let _ = seleniumbase_rs::BrowserSession::attach_page;
    }
}

#[allow(
    dead_code,
    unused_imports,
    clippy::unused_async,
    clippy::items_after_statements,
    reason = "compile-time API surface verification for stealth crates"
)]
mod calls {
    //! The signatures the stealth crates call, as they call them.

    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use serde_json::{Value, json};

    use seleniumbase_rs::browser::config::{Browser as BrowserName, DriverMode};
    use seleniumbase_rs::browser::devtools::CdpClient;
    use seleniumbase_rs::browser::options::{BrowserSettings, ProxySettings};
    use seleniumbase_rs::config::proxy_list::{
        ProxyEntry, ProxyList, ProxyOutcome, RotationStrategy,
    };
    use seleniumbase_rs::sb_cdp::human::behavior::Behavior;
    use seleniumbase_rs::sb_cdp::human::humanize::Rng;
    use seleniumbase_rs::sb_cdp::{
        Browser, BrowserContext, Captcha, CdpEvent, ContextOptions, Cookie, LaunchOptions, Page,
        Proxy, SameSite, Session, SessionStore, SolveOptions,
    };
    use seleniumbase_rs::utilities::retry::{RateLimiter, RetryPolicy, poll_until};
    use seleniumbase_rs::utils::urls::normalize_page_url;
    use seleniumbase_rs::{BaseCase, BrowserConfig, BrowserSession, WebRtcPolicy};
    use seleniumbase_rs::{ErrorKind, SeleniumBaseError};
    use seleniumbase_rs::{common::shutdown, common::shutdown::cleanup_within};

    fn is_error<E: std::error::Error + Send + Sync + 'static>() {}

    fn is_debug_clone_eq<T: std::fmt::Debug + Clone + PartialEq>() {}

    /// What the stealth crates convert with `?`, or keep in their own error types.
    #[test]
    fn the_error_and_value_types_have_the_traits_the_stealth_crates_use() {
        is_error::<SeleniumBaseError>();
        is_debug_clone_eq::<RetryPolicy>();
        is_debug_clone_eq::<Cookie>();
        is_debug_clone_eq::<CdpEvent>();
        let _: fn(&Proxy) -> bool = Proxy::has_credentials;

        let err = SeleniumBaseError::cdp_driver("gone");
        let kind = match err.kind() {
            ErrorKind::InvalidConfig(msg) => msg.as_str(),
            ErrorKind::Io(io_err) => {
                let _ = io_err.kind();
                "io"
            }
            ErrorKind::Json(json_err) => {
                let _ = json_err.is_syntax();
                "json"
            }
            ErrorKind::Stealth { reason } => reason.as_str(),
            ErrorKind::CdpDriver(msg) => msg.as_str(),
            ErrorKind::Navigation { url, reason } => {
                let _ = (url.as_str(), reason.as_str());
                "nav"
            }
            _ => "other",
        };
        assert_eq!(kind, "gone");
        assert!(err.to_string().contains("gone"), "{err}");
    }

    /// `src/network/wire/fetch` and `src/session/cdp.rs`.
    #[test]
    fn a_page_url_is_normalised_as_page_goto_reads_it() {
        let _: fn(&str) -> Result<String, SeleniumBaseError> = normalize_page_url;
        assert_eq!(
            normalize_page_url("example.com").expect("a bare host"),
            "https://example.com"
        );
    }

    /// `src/session/pace.rs`.
    async fn the_pacers(calls: usize, window: Duration) {
        let limiter: Arc<RateLimiter> = Arc::new(RateLimiter::new(calls, window));
        limiter.acquire().await;
        let mut limiters: HashMap<String, Arc<RateLimiter>> = HashMap::new();
        limiters.insert("shop.example".to_owned(), Arc::clone(&limiter));
    }

    /// `src/session/challenge/mitigation.rs` and `src/session/cdp.rs`.
    async fn the_polling(timeout: Duration) -> Option<()> {
        let backoff: RetryPolicy = RetryPolicy::network();
        assert_eq!(backoff, RetryPolicy::network());
        poll_until(
            timeout,
            RetryPolicy::every(Duration::from_millis(250)),
            || async { Some(()) },
        )
        .await
    }

    /// `src/network/mitm/mod.rs` and `src/network/mitm/websocket.rs`.
    async fn the_shutdown_helpers(grace: Duration) {
        let _: Duration = shutdown::timeout_from_env();
        let ended: bool = cleanup_within(grace, async {}).await;
        let _: bool = ended;
        let _: bool = shutdown::spawn_cleanup(async {});
    }

    /// `src/identity/fingerprint/mod.rs` and `src/session/*.rs`.
    #[test]
    fn the_random_source_and_webrtc_policy() {
        let mut rng = Rng::new(7);
        let _: u64 = rng.next_u64();
        let policies = [
            WebRtcPolicy::DisableNonProxiedUdp,
            WebRtcPolicy::PublicAndPrivateInterfaces,
            WebRtcPolicy::PublicInterfaceOnly,
        ];
        assert_eq!(policies[0], WebRtcPolicy::DisableNonProxiedUdp);
    }

    /// `src/identity/profile_payloads/profile.rs`.
    #[test]
    fn the_browser_config_and_settings_fields_profile_payloads_write() {
        let mut config = BrowserConfig::default();
        config.session.webdriver_url = Some("http://localhost:4444".to_owned());
        config.session.mode = Some(DriverMode::Uc);
        config.browser = BrowserSettings {
            kind: BrowserName::Chrome,
            headless: true,
            user_agent: Some("UA/1.0".to_owned()),
            lang: Some("en-US".to_owned()),
            proxy: ProxySettings {
                server: Some("http://proxy.example:8080".to_owned()),
                ..Default::default()
            },
            user_data_dir: Some(PathBuf::from("./profile-data/default")),
            url: Some("https://example.com".to_owned()),
            mobile: false,
            ad_block: false,
            ..Default::default()
        };
        config
            .browser
            .chromium
            .args
            .push("--headless=new".to_owned());
        assert_eq!(BrowserName::Chrome.as_str(), "chrome");
        assert_eq!(BrowserName::Firefox.as_str(), "firefox");
    }

    /// `src/client/uc.rs`.
    async fn the_uc_cdp_client(cdp: &CdpClient) -> Result<(), SeleniumBaseError> {
        cdp.add_init_script("window.__patched = true;").await?;
        let _: Value = cdp
            .execute(
                "Emulation.setTimezoneOverride",
                json!({ "timezoneId": "UTC" }),
            )
            .await?;
        Ok(())
    }

    /// `src/identity/profile_payloads/profile.rs` and `src/client/apply.rs`.
    async fn the_base_case_and_session(
        session: BrowserSession,
        script: &str,
        width: u32,
        height: u32,
    ) -> Result<(), SeleniumBaseError> {
        let mut sb = BaseCase::with_session(BrowserConfig::default(), session);
        sb.execute_script(script).await?;
        let _: Value = sb.execute_async_script(script).await?;
        sb.set_window_size(width, height).await?;
        sb.set_geolocation(51.5, -0.1, 10.0).await?;
        sb.open("https://example.com").await?;
        Ok(())
    }

    /// `src/session/challenge/mitigation.rs`, `src/session/cdp.rs`, and
    /// `src/session/cdp_session/`.
    #[test]
    fn the_solver_options_the_scrapers_set_and_read() {
        is_debug_clone_eq::<SolveOptions>();
        let options: SolveOptions = SolveOptions::new()
            .locate_timeout(Duration::from_secs(6))
            .interstitial_timeout(Duration::from_secs(20))
            .verify_timeout(Duration::from_secs(30))
            .attempts(3)
            .backoff(Duration::from_millis(600))
            .retry_policy(RetryPolicy::network())
            .rounds(2)
            .cooldown(Duration::from_secs(5))
            .rotate_proxy_after(2)
            .rotate_fingerprint_after(3)
            .clearance_cookie("cf_clearance")
            .success_marker("document.title");
        let _: u32 = options.attempts_allowed();
        let _: u32 = options.rounds_allowed();
        let _: Duration = options.cooldown_between_rounds();
        let _: Duration = options.verify_timeout_allowed();
        let _: bool = options.proxy_rotation_due(2);
        let _: bool = options.fingerprint_rotation_due(3);
        assert_eq!(options.verify_timeout_allowed(), Duration::from_secs(30));
        let _: Duration = RetryPolicy::network().delay_for_attempt(2);
    }

    /// `src/session/passport/identity.rs` and `src/session/cdp.rs`.
    #[test]
    fn a_session_is_kept_in_an_identity_and_read_back_field_by_field() {
        let held: Session = Session::default();
        assert_eq!(held, Session::new(Vec::new()));
        let storage: std::collections::BTreeMap<String, String> =
            [("theme".to_owned(), "dark".to_owned())].into();
        let session: Session = Session::new(vec![a_cdp_cookie(None)])
            .into_builder()
            .local_storage("https://shop.example", storage.clone())
            .build();
        let _: &[Cookie] = session.cookies();
        let _: Option<&str> = session.origin();
        let _: &std::collections::BTreeMap<String, String> = session.local_storage();
        assert_eq!(session.local_storage(), &storage);
        is_debug_clone_eq::<Session>();
    }

    /// `src/network/proxy/pool.rs`.
    #[test]
    fn the_proxy_list_picks_and_reports_at_the_time_the_pool_gives() {
        fn is_send_sync<T: Send + Sync>() {}
        is_send_sync::<ProxyList>();

        let mut list: ProxyList = ProxyList::new();
        list.insert(Some("de"), "http://de.example:8080")
            .expect("a proxy");
        list.insert(Some("fr"), "http://fr.example:8080")
            .expect("a proxy");
        let list = list
            .rotation(RotationStrategy::Random { seed: Some(7) })
            .quarantine(3, Duration::from_secs(600));
        let now: SystemTime = UNIX_EPOCH + Duration::from_secs(1_000);

        let picked: Option<&ProxyEntry> = list.pick_at(Some("shop.example"), now);
        let picked = picked.expect("a proxy");
        let _: Option<&str> = picked.name();
        let _: &str = picked.server();
        let _: &str = picked.spec();
        let _: Option<&ProxyEntry> = list.pick_other_at(picked, None, now);
        let _: Option<&ProxyEntry> =
            list.pick_where_at(|entry: &ProxyEntry| entry.name() == Some("de"), None, now);
        list.report_at(picked, ProxyOutcome::Challenged, now);
        list.report_at(picked, ProxyOutcome::Success, now);
        for strategy in [
            RotationStrategy::RoundRobin,
            RotationStrategy::LeastFailures,
            RotationStrategy::StickyPerSite,
        ] {
            let _ = strategy;
        }
        let _: usize = seleniumbase_rs::config::proxy_list::MAX_STICKY_SITES;
    }

    /// `src/network/capture/` and `src/session/cdp_session/launcher.rs`.
    fn launch_options(
        headless: bool,
        lang: String,
        no_sandbox: bool,
        timeout: Duration,
        executable: Option<PathBuf>,
        extra: &[String],
    ) -> Result<LaunchOptions, SeleniumBaseError> {
        let mut builder = LaunchOptions::builder()
            .headless(headless)
            .lang(lang)
            .no_sandbox(no_sandbox)
            .startup_timeout(timeout);
        if let Some(path) = &executable {
            builder = builder.executable_path(path.clone());
        }
        for arg in extra {
            builder = builder.arg(arg.clone());
        }
        builder.build()
    }

    /// `src/network/mitm/mod.rs` (`MitmProxy::configure_launch`).
    fn configure_launch(
        options: LaunchOptions,
        proxy: String,
        args: Vec<String>,
        start_page: String,
    ) -> Result<LaunchOptions, SeleniumBaseError> {
        let prime = options.url().is_none().then_some(start_page);
        let builder = args
            .into_iter()
            .fold(options.into_builder().proxy(proxy), |builder, arg| {
                builder.arg(arg)
            });
        let builder = match prime {
            Some(url) => builder.url(url),
            None => builder,
        };
        builder.build()
    }

    /// `src/client/apply.rs`: reading and layering `LaunchOptions` fields.
    fn the_launch_options_getters_and_setters(
        held: &LaunchOptions,
    ) -> Result<LaunchOptions, SeleniumBaseError> {
        let mut builder = held.clone().into_builder();
        if held.user_agent().is_none() {
            builder = builder.user_agent("UA/1.0");
        }
        if held.lang().is_none() {
            builder = builder.lang("en-US");
        }
        if held.timezone().is_none() {
            builder = builder.timezone("UTC");
        }
        if held.geolocation().is_none() {
            builder = builder.geolocation(51.5, -0.1, Some(10.0));
        }
        if held.platform().is_none() {
            builder = builder.platform("Linux x86_64");
        }
        builder = builder.webrtc_policy(WebRtcPolicy::DisableNonProxiedUdp);
        builder.build()
    }

    /// `tests/cdp_session.rs` / `tests/hybrid_session/`.
    fn a_proxy_with_credentials(options: &LaunchOptions) -> bool {
        options.proxy().is_some_and(Proxy::has_credentials)
    }

    /// `src/session/cdp_session/launcher.rs` and `src/session/hybrid/`.
    async fn the_browser(options: LaunchOptions) -> Result<(), SeleniumBaseError> {
        let browser: Browser = Browser::launch(options).await?;
        let _: Value = browser.execute("Browser.getVersion", json!({})).await?;
        let page: Page = browser
            .default_page()
            .await?
            .with_timeout(Duration::from_secs(20));
        let attached: Browser = Browser::connect("127.0.0.1", browser.debugging_port()).await?;
        let _ = attached;
        browser.close().await?;
        drop(page);
        Ok(())
    }

    /// `src/session/cdp_session/rotate.rs` and `src/session/hybrid/rotate.rs`.
    async fn the_egress_switch(
        browser: &Browser,
        proxy: Option<&Proxy>,
    ) -> Result<Page, SeleniumBaseError> {
        let options = proxy.map_or_else(ContextOptions::new, |proxy| {
            ContextOptions::new().proxy(proxy.clone())
        });
        let context: BrowserContext = browser.new_context_with(options).await?;
        let _: &str = context.id();
        let page = context.new_page().await?;
        context.dispose().await?;
        Ok(page)
    }

    /// `src/session/cdp.rs`: what a scrape reads from and does to a tab.
    async fn the_page(page: &Page, url: &str, now: u64) -> Result<(), SeleniumBaseError> {
        let url = normalize_page_url(url)?;
        let _: Value = page.execute("Network.enable", json!({})).await?;
        let mut events = page.events();
        {
            let navigation = page.goto(&url);
            navigation.await?;
        }
        let event: Option<CdpEvent> = events.next().await;
        if let Some(event) = event {
            let _: &str = event.method.as_str();
            let _: &Value = &event.params;
        }
        let _: &str = page.id();
        let _: String = page.content().await?;
        let _: Value = page.evaluate("1 + 1").await?;
        let origin: String = page.evaluate_as("location.origin").await?;

        let emulation = page.emulation();
        emulation.locale("de-DE").await?;
        emulation.timezone("Europe/Berlin").await?;

        let cookies: Vec<Cookie> = page.cookies().all().await?;
        page.cookies().set(&cookies).await?;
        let entries = page.local_storage().entries().await?;
        let mut session = Session::new(cookies);
        if !entries.is_empty() {
            session = session
                .into_builder()
                .local_storage(origin, entries)
                .build();
        }
        let session = session.without_expired(now as f64);
        page.cookies().set(session.cookies()).await?;
        if let Some(origin) = session.origin() {
            let here: String = page.evaluate_as("location.origin").await?;
            if here == origin {
                let storage = page.local_storage();
                for (key, value) in session.local_storage() {
                    storage.set(key, value).await?;
                }
            }
        }

        // The warm-up and the CAPTCHA attempt.
        let behavior: Behavior = Behavior::builder()
            .seed(7)
            .build()
            .map_err(|error| SeleniumBaseError::stealth(format!("{error:#}")).with_source(error))?;
        page.human(behavior).scroll_by(60.0).await?;
        match page.solve_captcha_with(&SolveOptions::default()).await {
            Ok(Some(solved)) => drop(format!("{solved}")),
            Ok(None) => {}
            Err(error) => match error.kind() {
                ErrorKind::Captcha {
                    captcha,
                    attempts,
                    reason,
                } => drop(format!("{captcha} {attempts} {reason}")),
                _ => return Err(error),
            },
        }
        Ok(())
    }

    /// `src/session/jar/store/cdp.rs`: a CDP cookie, built with the constructor and setters.
    fn a_cdp_cookie(same_site: Option<SameSite>) -> Cookie {
        let mut cookie = Cookie::new("a", "b")
            .domain(".example.com")
            .path("/")
            .expires(1.0)
            .http_only(true)
            .secure(true);
        if let Some(same_site) = same_site {
            cookie = cookie.same_site(same_site);
        }
        let _: Option<f64> = cookie.expires;
        let _: &str = cookie.domain.as_str();
        cookie
    }

    /// `src/session/cdp_session/rotate.rs` and `builder.rs`.
    fn the_session_store(sessions: &SessionStore, session: Session) -> Option<Session> {
        sessions.save("name", session);
        let _loaded: Option<Session> = sessions.load("name");
        sessions.load("name")
    }

    /// `src/session/challenge/markers.rs` and `detect.rs`.
    #[test]
    fn the_captcha_widgets_the_challenge_detector_names() {
        let widgets = [
            Captcha::Turnstile,
            Captcha::Recaptcha,
            Captcha::Hcaptcha,
            Captcha::FriendlyCaptcha,
            Captcha::DataDome,
        ];
        assert_eq!(widgets[0], Captcha::Turnstile);
        assert_eq!(Some(widgets[1]), Some(Captcha::Recaptcha));
    }

    /// `src/client/apply.rs`: the internal lifecycle hook over `plugin_api` (`plugins` feature).
    #[cfg(feature = "plugins")]
    mod plugins_contract {
        use std::sync::Arc;

        use seleniumbase_rs::BrowserConfig;
        use seleniumbase_rs::SeleniumBaseError;
        use seleniumbase_rs::plugin_api::{
            Capability, Category, HostScope, LaunchSettings, Metadata, PageHandle, Plugin,
            PluginError, PluginSet, Requirements, Result as PluginResult,
            WebRtcPolicy as ApiWebRtcPolicy, async_trait, switch_policy,
        };
        use seleniumbase_rs::sb_cdp::LaunchOptions;

        #[derive(Clone, Debug)]
        struct HookContract;

        #[async_trait]
        impl Plugin for HookContract {
            fn name(&self) -> &str {
                "stealth-contract"
            }

            fn metadata(&self) -> Metadata {
                Metadata::new(Category::Privacy)
                    .capability(Capability::LaunchArgs)
                    .capability(Capability::LaunchNetwork)
                    .capability(Capability::PageScript(HostScope::Everywhere))
                    .capability(Capability::Cdp("Network".into()))
            }

            fn requirements(&self) -> Requirements {
                Requirements::empty()
            }

            fn per_launch(&self) -> Option<Arc<dyn Plugin>> {
                Some(Arc::new(self.clone()))
            }

            async fn before_launch(&self, launch: &mut LaunchSettings) -> PluginResult<()> {
                let arg = "--disable-blink-features=AutomationControlled".to_owned();
                if switch_policy::refusal(&arg).is_none() && !launch.args.contains(&arg) {
                    launch.args.push(arg);
                }
                if launch.webrtc_policy.is_none() {
                    launch.webrtc_policy = Some(ApiWebRtcPolicy::DisableNonProxiedUdp);
                }
                Ok(())
            }

            async fn on_page_created(&self, page: &dyn PageHandle) -> PluginResult<()> {
                page.add_init_script("/* contract */").await?;
                page.send("Network.enable", serde_json::json!({})).await?;
                Ok(())
            }
        }

        fn attach_to_launch_and_config(
            options: &LaunchOptions,
            config: &mut BrowserConfig,
        ) -> Result<LaunchOptions, SeleniumBaseError> {
            let existing: &PluginSet = options.plugins();
            let hooks = if existing.names().contains(&"stealth-contract") {
                existing.clone()
            } else {
                existing.clone().with(HookContract).map_err(|error| {
                    SeleniumBaseError::plugin("stealth-contract", format!("{error:#}"))
                        .with_source(error)
                })?
            };
            let built = options.clone().into_builder().plugins(hooks).build()?;

            let cfg_hooks = config
                .plugins
                .set()
                .clone()
                .with(HookContract)
                .map_err(|error| {
                    SeleniumBaseError::plugin("stealth-contract", format!("{error:#}"))
                        .with_source(error)
                })?;
            config.plugins = cfg_hooks.into();
            Ok(built)
        }
    }

    /// The mock browser and `BrowserSession::attach_page` the stealth tests drive pages with
    /// (needs `test-util`).
    #[cfg(feature = "test-util")]
    #[test]
    fn the_mock_browser_the_stealth_tests_use() {
        let (browser, mock): (Browser, seleniumbase_rs::sb_cdp::MockCtrl) = Browser::new_mocked();
        let _attach: fn(Page) -> BrowserSession = BrowserSession::attach_page;
        assert_eq!(browser.debugging_host(), "127.0.0.1");
        let _ = mock;
    }
}

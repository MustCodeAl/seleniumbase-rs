use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::{
    NavOrigin, Navigation, PageHandle, PluginSet, Result as PluginResult,
};

use super::super::browser::Browser;
use super::super::context::BrowserContext;
use super::super::context_options::{ContextOptions, ContextRoute};
use super::super::launch::{LaunchOptions, Proxy};
use super::super::page::Page;
use crate::error::{ErrorKind, SeleniumBaseError};

mod attach_tests {
    use crate::sb_cdp::tabs::tests::*;

    /// A DevTools port that takes the connection but never answers ends the
    /// attach with an error naming the address once the startup timeout
    /// passes, instead of hanging.
    #[tokio::test]
    async fn an_endpoint_that_never_answers_is_given_up() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test TCP listener");
        let port = listener
            .local_addr()
            .expect("read local socket address")
            .port();
        let silent = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.expect("accept incoming connection");
            std::future::pending::<()>().await;
        });
        let options = LaunchOptions::builder()
            .startup_timeout(Duration::from_millis(300))
            .build()
            .expect("operation should complete before timeout");
        let attached = tokio::time::timeout(
            Duration::from_secs(10),
            Browser::attach("127.0.0.1", port, options),
        )
        .await
        .expect("the startup timeout ends the attach");
        let error = attached
            .expect_err("no browser without an answer")
            .to_string();
        assert!(error.contains(&format!("127.0.0.1:{port}")), "{error}");
        silent.abort();
    }
}

#[cfg(test)]
mod proxy_login_tests {
    use super::super::super::mock::{Call, MockCtrl};
    use crate::sb_cdp::tabs::tests::*;
    use std::sync::atomic::Ordering;

    const PASSWORD: &str = "s3cret-proxy-password";

    async fn answering() -> (Browser, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let browser = browser
            .answering_proxy(("alice".to_owned(), PASSWORD.to_owned()))
            .await
            .expect("the mocked browser takes the login");
        (browser, mock)
    }

    async fn settle() {
        tokio::time::advance(Duration::from_millis(20)).await;
    }

    fn reported(mock: &MockCtrl, target: &str, kind: &str, session: &str, waiting: bool) {
        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": session,
                "targetInfo": { "targetId": target, "type": kind, "url": "about:blank" },
                "waitingForDebugger": waiting,
            }),
            None,
        );
    }

    fn sent(calls: &[Call], method: &str, session: &str) -> Vec<usize> {
        calls
            .iter()
            .enumerate()
            .filter(|(_, call)| {
                call.method == method && call.session_id.as_deref() == Some(session)
            })
            .map(|(index, _)| index)
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn the_tabs_the_browser_has_get_password_handling_and_nothing_else() {
        let (_browser, mock) = answering().await;

        let attach = &mock.calls_to("Target.attachToTarget")[0].params;
        assert_eq!(attach["targetId"], "T1");
        assert_eq!(attach["flatten"], true);
        let enable = &mock.calls_to("Fetch.enable")[0];
        assert_eq!(enable.params["handleAuthRequests"], true);
        assert_eq!(enable.session_id.as_deref(), Some("S1"));
        // A tab that chromedriver drives is not given the library's helpers.
        for method in [
            "Page.enable",
            "Runtime.evaluate",
            "Page.addScriptToEvaluateOnNewDocument",
            "Emulation.setFocusEmulationEnabled",
            "Network.enable",
        ] {
            assert!(mock.calls_to(method).is_empty(), "{method} was sent");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_browser_is_asked_to_hold_new_tabs_until_the_login_is_on() {
        let (_browser, mock) = answering().await;

        let auto_attach = mock.calls_to("Target.setAutoAttach");
        assert_eq!(auto_attach.len(), 1);
        assert_eq!(auto_attach[0].session_id, None, "the browser's own session");
        assert_eq!(auto_attach[0].params["autoAttach"], true);
        assert_eq!(auto_attach[0].params["waitForDebuggerOnStart"], true);
        assert_eq!(auto_attach[0].params["flatten"], true);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_tab_gets_the_login_before_it_is_let_go() {
        let (_browser, mock) = answering().await;

        reported(&mock, "T9", "page", "S9", true);
        settle().await;

        let calls = mock.calls();
        let enable = sent(&calls, "Fetch.enable", "S9");
        let resume = sent(&calls, "Runtime.runIfWaitingForDebugger", "S9");
        assert_eq!(enable.len(), 1, "{calls:?}");
        assert_eq!(resume.len(), 1, "{calls:?}");
        assert!(enable[0] < resume[0], "the tab ran before its login was on");
        assert_eq!(calls[enable[0]].params["handleAuthRequests"], true);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_reported_twice_is_set_up_once() {
        let (_browser, mock) = answering().await;

        // T1 has been set up already; T9 is reported twice.
        reported(&mock, "T1", "page", "S5", false);
        reported(&mock, "T9", "page", "S9", true);
        reported(&mock, "T9", "page", "S10", false);
        settle().await;

        let calls = mock.calls();
        assert_eq!(sent(&calls, "Fetch.enable", "S5"), Vec::<usize>::new());
        assert_eq!(sent(&calls, "Fetch.enable", "S9").len(), 1);
        assert_eq!(sent(&calls, "Fetch.enable", "S10"), Vec::<usize>::new());
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "S5"),
            Vec::<usize>::new()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_worker_is_let_go_and_given_no_fetch() {
        let (_browser, mock) = answering().await;

        reported(&mock, "W1", "service_worker", "S7", true);
        settle().await;

        let calls = mock.calls();
        assert_eq!(sent(&calls, "Fetch.enable", "S7"), Vec::<usize>::new());
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "S7").len(),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_child_session_iframe_attach_is_not_resumed_by_the_browser() {
        let (_browser, mock) = answering().await;

        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": "S-IFRAME",
                "waitingForDebugger": true,
                "targetInfo": { "targetId": "IF1", "type": "iframe" }
            }),
            Some("S1"),
        );
        settle().await;

        let calls = mock.calls();
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "S-IFRAME"),
            Vec::<usize>::new()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_proxy_prompt_of_a_later_tab_is_answered_and_a_websites_is_not() {
        let (_browser, mock) = answering().await;
        reported(&mock, "T9", "page", "S9", true);
        settle().await;

        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A1", "authChallenge": { "source": "Proxy" } }),
            Some("S9"),
        );
        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A2", "authChallenge": { "source": "Server" } }),
            Some("S9"),
        );
        settle().await;

        let answers = mock.calls_to("Fetch.continueWithAuth");
        assert_eq!(answers.len(), 2);
        let proxy = &answers[0].params["authChallengeResponse"];
        assert_eq!(proxy["username"], "alice");
        assert_eq!(proxy["password"], PASSWORD);
        let website = &answers[1].params["authChallengeResponse"];
        assert_eq!(website["response"], "Default");
        assert!(website.get("password").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_password_goes_nowhere_but_the_answer_to_the_proxy() {
        let (browser, mock) = answering().await;
        reported(&mock, "T9", "page", "S9", true);
        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A1", "authChallenge": { "source": "Proxy" } }),
            Some("S9"),
        );
        settle().await;

        for call in mock.calls() {
            if call.method != "Fetch.continueWithAuth" {
                assert!(
                    !call.params.to_string().contains(PASSWORD),
                    "{} carries the password",
                    call.method
                );
            }
        }
        assert!(!format!("{browser:?}").contains(PASSWORD));
    }

    #[tokio::test]
    async fn list_pages_preserves_opening_order_when_targets_reorder() {
        let (browser, mock) = Browser::new_mocked();
        let reordered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&reordered);
        mock.on("Target.getTargets", move |_| {
            let infos = if flag.load(Ordering::SeqCst) {
                json!([
                    { "targetId": "tab-2", "type": "page", "url": "about:blank", "title": "Second" },
                    { "targetId": "tab-1", "type": "page", "url": "about:blank", "title": "First" },
                ])
            } else {
                json!([
                    { "targetId": "tab-1", "type": "page", "url": "about:blank", "title": "First" },
                    { "targetId": "tab-2", "type": "page", "url": "about:blank", "title": "Second" },
                ])
            };
            Ok(json!({ "targetInfos": infos }))
        });

        let initial = browser
            .list_pages()
            .await
            .expect("list pages should succeed");
        assert_eq!(initial[0].id, "tab-1");
        assert_eq!(initial[1].id, "tab-2");

        reordered.store(true, Ordering::SeqCst);
        let after = browser
            .list_pages()
            .await
            .expect("list pages should succeed");
        assert_eq!(after[0].id, "tab-1");
        assert_eq!(after[1].id, "tab-2");
        assert_eq!(
            browser
                .newest_page()
                .await
                .expect("newest page should succeed")
                .id(),
            "tab-2"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn worker_scope_applies_overrides_and_init_script_before_resume() {
        use crate::sb_cdp::WorkerOverrides;

        let (browser, mock) = Browser::new_mocked();
        browser
            .set_worker_overrides(
                WorkerOverrides::new()
                    .user_agent("WorkerUA/1.0")
                    .accept_language("en-US")
                    .platform("Linux x86_64")
                    .hardware_concurrency(8)
                    .locale("en-US")
                    .timezone_id("America/New_York"),
            )
            .await
            .expect("set worker overrides should succeed");
        browser
            .add_worker_init_script("self.__patched = true;")
            .await
            .expect("add worker init script should succeed");

        for (idx, kind) in ["worker", "shared_worker", "service_worker"]
            .iter()
            .enumerate()
        {
            let tid = format!("W{idx}");
            let sid = format!("WS{idx}");
            reported(&mock, &tid, kind, &sid, true);
        }
        settle().await;

        let calls = mock.calls();
        assert_eq!(mock.calls_to("Target.setAutoAttach").len(), 1);
        for idx in 0..3 {
            let sid = format!("WS{idx}");
            let ua = sent(&calls, "Emulation.setUserAgentOverride", &sid);
            let hc = sent(&calls, "Emulation.setHardwareConcurrencyOverride", &sid);
            let loc = sent(&calls, "Emulation.setLocaleOverride", &sid);
            let tz = sent(&calls, "Emulation.setTimezoneOverride", &sid);
            let eval = sent(&calls, "Runtime.evaluate", &sid);
            let resume = sent(&calls, "Runtime.runIfWaitingForDebugger", &sid);
            assert_eq!(ua.len(), 1);
            assert_eq!(hc.len(), 1);
            assert_eq!(loc.len(), 1);
            assert_eq!(tz.len(), 1);
            assert_eq!(eval.len(), 1);
            assert_eq!(resume.len(), 1);
            assert!(ua[0] < resume[0]);
            assert!(hc[0] < resume[0]);
            assert!(loc[0] < resume[0]);
            assert!(tz[0] < resume[0]);
            assert!(eval[0] < resume[0]);
            assert_eq!(
                calls[eval[0]].params["expression"],
                "self.__patched = true;"
            );
            assert_eq!(calls[hc[0]].params["hardwareConcurrency"], 8);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn worker_resumes_infallibly_when_overrides_or_init_script_fail() {
        use crate::sb_cdp::WorkerOverrides;

        let (browser, mock) = Browser::new_mocked();
        mock.on("Emulation.setUserAgentOverride", |_| {
            Err("unsupported".into())
        });
        mock.on("Runtime.evaluate", |_| Err("csp blocked".into()));

        browser
            .set_worker_overrides(WorkerOverrides::new().user_agent("FailUA"))
            .await
            .expect("set worker overrides should succeed");
        browser
            .add_worker_init_script("throw new Error('boom');")
            .await
            .expect("add worker init script should succeed");

        reported(&mock, "W-FAIL", "worker", "WS-FAIL", true);
        settle().await;

        let calls = mock.calls();
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "WS-FAIL").len(),
            1,
            "worker must still be released even when overrides and init script fail"
        );
    }

    fn assert_page_worker_auto_attach(calls: &[Call], page_session: &str) {
        let matches: Vec<&Call> = calls
            .iter()
            .filter(|call| {
                call.method == "Target.setAutoAttach"
                    && call.session_id.as_deref() == Some(page_session)
            })
            .collect();
        assert!(
            !matches.is_empty(),
            "expected page-scoped Target.setAutoAttach on {page_session:?}, got {calls:?}"
        );
        let params = &matches[0].params;
        assert_eq!(params["autoAttach"], true);
        assert_eq!(params["waitForDebuggerOnStart"], true);
        assert_eq!(params["flatten"], true);
        let filter = params["filter"]
            .as_array()
            .expect("page worker auto-attach filter should be an array");
        assert!(
            filter
                .iter()
                .any(|entry| entry["type"] == "worker" && entry["exclude"] == false),
            "filter must include dedicated worker targets: {filter:?}"
        );
        assert!(
            filter
                .iter()
                .any(|entry| entry["type"] == "shared_worker" && entry["exclude"] == false),
            "filter must include shared_worker targets: {filter:?}"
        );
        assert!(
            filter
                .iter()
                .any(|entry| entry["type"] == "service_worker" && entry["exclude"] == false),
            "filter must include service_worker targets: {filter:?}"
        );
        assert_eq!(
            filter.last().and_then(|entry| entry["exclude"].as_bool()),
            Some(true),
            "filter must end with catch-all exclude: {filter:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dedicated_worker_from_page_session_gets_overrides_init_script_and_resume() {
        use crate::sb_cdp::WorkerOverrides;

        let (browser, mock) = Browser::new_mocked();
        let page = browser
            .default_page()
            .await
            .expect("default page should attach");
        assert_eq!(page.id(), "T1");
        assert!(
            sent(&mock.calls(), "Target.setAutoAttach", "S1").is_empty(),
            "page auto-attach should not be sent before worker hooks are registered"
        );

        browser
            .set_worker_overrides(
                WorkerOverrides::new()
                    .user_agent("DedicatedUA/1.0")
                    .platform("Win32"),
            )
            .await
            .expect("set worker overrides should succeed");
        browser
            .add_worker_init_script("self.__ded = 1;")
            .await
            .expect("add worker init script should succeed");
        browser
            .add_worker_init_script("self.__ded = 1;")
            .await
            .expect("duplicate worker init script should succeed");

        assert_page_worker_auto_attach(&mock.calls(), "S1");

        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": "W-DED-1",
                "waitingForDebugger": true,
                "targetInfo": {
                    "targetId": "WT-1",
                    "type": "worker",
                    "url": "https://example.test/worker.js",
                }
            }),
            Some("S1"),
        );
        settle().await;

        let calls = mock.calls();
        let ua = sent(&calls, "Emulation.setUserAgentOverride", "W-DED-1");
        let eval = sent(&calls, "Runtime.evaluate", "W-DED-1");
        let resume = sent(&calls, "Runtime.runIfWaitingForDebugger", "W-DED-1");
        assert_eq!(ua.len(), 1, "worker UA override must be sent once");
        assert_eq!(calls[ua[0]].params["userAgent"], "DedicatedUA/1.0");
        assert_eq!(calls[ua[0]].params["platform"], "Win32");
        assert_eq!(
            eval.len(),
            1,
            "duplicate worker init script must deduplicate"
        );
        assert_eq!(calls[eval[0]].params["expression"], "self.__ded = 1;");
        assert_eq!(resume.len(), 1, "dedicated worker must be resumed");
        assert!(
            ua[0] < resume[0],
            "UA override must run before worker resume"
        );
        assert!(
            eval[0] < resume[0],
            "worker init script must run before worker resume"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn page_prepared_after_worker_hooks_enables_page_worker_auto_attach() {
        use crate::sb_cdp::WorkerOverrides;

        let (browser, mock) = Browser::new_mocked();
        browser
            .set_worker_overrides(WorkerOverrides::new().platform("Win32"))
            .await
            .expect("set worker overrides should succeed");
        let page = browser
            .default_page()
            .await
            .expect("default page should attach");
        assert_eq!(page.id(), "T1");

        assert_page_worker_auto_attach(&mock.calls(), "S1");

        // A browser-scoped waiting target (e.g. browser-level OOPIF) is resumed so it cannot hang.
        reported(&mock, "IF-BROWSER", "iframe", "S-B-IFRAME", true);
        settle().await;
        assert_eq!(
            sent(
                &mock.calls(),
                "Runtime.runIfWaitingForDebugger",
                "S-B-IFRAME"
            )
            .len(),
            1,
            "browser-scoped waiting target must be resumed"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn launch_options_worker_hooks_enable_page_auto_attach_and_patch_dedicated_worker() {
        use super::super::super::client::Client;
        use super::super::super::core::{LOCAL_HOST, MOCK_WS_URL};
        use super::super::super::tab_ops::ensure_target_auto_attach;
        use crate::sb_cdp::WorkerOverrides;

        let mock = MockCtrl::new();
        let client = Arc::new(Client::mocked(mock.clone()));
        let options = LaunchOptions::builder()
            .headless(false)
            .worker_overrides(
                WorkerOverrides::new()
                    .user_agent("LaunchWorkerUA/1.0")
                    .platform("Win32"),
            )
            .worker_init_script("self.__launchWorker = true;")
            .build()
            .expect("build launch options with worker hooks");
        let browser = Browser::from_parts(
            client,
            None,
            None,
            None,
            (LOCAL_HOST.to_owned(), 0),
            MOCK_WS_URL.to_owned(),
            options,
        );
        assert!(
            browser.core().has_worker_hooks(),
            "launch options worker hooks should activate has_worker_hooks"
        );
        assert!(
            browser.core().wants_browser_auto_attach(),
            "launch options worker hooks should require browser auto-attach"
        );

        ensure_target_auto_attach(browser.core())
            .await
            .expect("browser auto-attach should succeed");
        let page = browser
            .default_page()
            .await
            .expect("default page should attach");
        assert_eq!(page.id(), "T1");

        assert_page_worker_auto_attach(&mock.calls(), "S1");

        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": "W-LAUNCH-1",
                "waitingForDebugger": true,
                "targetInfo": {
                    "targetId": "WT-LAUNCH-1",
                    "type": "worker",
                    "url": "https://example.test/launch-worker.js",
                }
            }),
            Some("S1"),
        );
        settle().await;

        let calls = mock.calls();
        let ua = sent(&calls, "Emulation.setUserAgentOverride", "W-LAUNCH-1");
        let eval = sent(&calls, "Runtime.evaluate", "W-LAUNCH-1");
        let resume = sent(&calls, "Runtime.runIfWaitingForDebugger", "W-LAUNCH-1");
        assert_eq!(ua.len(), 1);
        assert_eq!(calls[ua[0]].params["userAgent"], "LaunchWorkerUA/1.0");
        assert_eq!(calls[ua[0]].params["platform"], "Win32");
        assert_eq!(eval.len(), 1);
        assert_eq!(
            calls[eval[0]].params["expression"],
            "self.__launchWorker = true;"
        );
        assert_eq!(resume.len(), 1);
        assert!(ua[0] < resume[0]);
        assert!(eval[0] < resume[0]);
    }
}

#[cfg(test)]
mod route_tests {
    use crate::sb_cdp::tabs::tests::*;

    fn route_of(browser: &Browser, context: &BrowserContext) -> Option<ContextRoute> {
        browser.context_route(context.id())
    }

    #[tokio::test]
    async fn a_context_with_a_proxy_has_a_route_until_it_is_disposed() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Target.createBrowserContext",
            serde_json::json!({ "browserContextId": "C1" }),
        );
        let options = ContextOptions::new()
            .proxy(Proxy::parse("alice:s3cret@proxy.example:8080").expect("a valid proxy"))
            .bypass("*.internal.example");

        let context = browser
            .new_context_with(options)
            .await
            .expect("the context");

        let route = route_of(&browser, &context).expect("the context has a route");
        assert_eq!(route.proxy.server(), "proxy.example:8080");
        assert!(route.proxy.has_credentials());
        assert_eq!(route.bypass, ["*.internal.example"]);
        let shown = format!("{route:?}");
        assert!(
            !shown.contains("s3cret") && !shown.contains("alice"),
            "{shown}"
        );
        context.dispose().await.expect("the context is disposed");
        assert!(
            route_of(&browser, &context).is_none(),
            "the route goes with the context"
        );
    }

    #[tokio::test]
    async fn a_context_without_a_proxy_has_no_route() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Target.createBrowserContext",
            serde_json::json!({ "browserContextId": "C1" }),
        );

        let context = browser.new_context().await.expect("the context");

        assert!(route_of(&browser, &context).is_none());
    }

    #[tokio::test]
    async fn routes_are_kept_apart_by_context() {
        let (browser, mock) = Browser::new_mocked();
        let made = std::sync::atomic::AtomicUsize::new(0);
        mock.on("Target.createBrowserContext", move |_| {
            let id = made.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            Ok(serde_json::json!({ "browserContextId": format!("C{id}") }))
        });
        let one = ContextOptions::new().proxy(Proxy::parse("one.example:1").expect("valid"));
        let two = ContextOptions::new().proxy(Proxy::parse("two.example:2").expect("valid"));

        let first = browser.new_context_with(one).await.expect("the first");
        let second = browser.new_context_with(two).await.expect("the second");

        assert_eq!(
            route_of(&browser, &first).expect("route").proxy.server(),
            "one.example:1"
        );
        assert_eq!(
            route_of(&browser, &second).expect("route").proxy.server(),
            "two.example:2"
        );
    }
}

#[cfg(feature = "plugins")]
#[cfg(test)]
mod navigation_origin_tests {
    use std::sync::Mutex;

    use seleniumbase_rs_plugin::{NavDecision, Plugin, async_trait};

    use crate::sb_cdp::tabs::tests::*;

    /// Writes down who asked for each navigation.
    struct Origins(Arc<Mutex<Vec<String>>>);

    #[async_trait]
    impl Plugin for Origins {
        fn name(&self) -> &'static str {
            "origins"
        }

        async fn before_navigate(
            &self,
            _page: &dyn PageHandle,
            navigation: &Navigation,
        ) -> PluginResult<NavDecision> {
            self.0
                .lock()
                .expect("acquire mutex lock")
                .push(format!("{:?} {}", navigation.origin, navigation.url));
            Ok(NavDecision::Continue)
        }
    }

    #[tokio::test]
    async fn the_origin_of_a_navigation_is_who_asked_for_it() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mock = crate::sb_cdp::mock::MockCtrl::new();
        let options = LaunchOptions::builder()
            .headless(true)
            .plugins(
                PluginSet::new()
                    .with(Origins(Arc::clone(&seen)))
                    .expect("register plugin in PluginSet"),
            )
            .build()
            .expect("build instance");
        let browser = Browser::launch_mocked(options, &mock)
            .await
            .expect("Browser::launch_mocked should succeed");
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");

        page.goto("https://a.example/")
            .await
            .expect("goto should succeed");
        page.goto_from("https://b.example/", NavOrigin::Mcp)
            .await
            .expect("goto from should succeed");
        PageHandle::navigate(&page, "https://c.example/")
            .await
            .expect("navigate page");

        assert_eq!(
            *seen.lock().expect("acquire mutex lock"),
            [
                "Program https://a.example/",
                "Mcp https://b.example/",
                "Program https://c.example/",
            ]
        );
    }
}

mod trace_goto_tests {
    use crate::sb_cdp::mock::MockCtrl;
    use crate::sb_cdp::tabs::tests::*;
    use base64::Engine as _;
    use std::path::{Path, PathBuf};
    const TAKE_PREFIX: &str = "(window.__sbtrace ? window.__sbtrace.take(";
    const RELEASE_EXPRESSION: &str = "(function () { var t = window.__sbtrace; if (!t) { return null; } var r = t.take(false); t.release(); return r; })()";

    fn value(result: &Value) -> Value {
        json!({ "result": { "value": result } })
    }

    fn script(mock: &MockCtrl, console: Value, title: &str) {
        let title = title.to_owned();
        let mut console = Some(console);
        mock.on("Runtime.evaluate", move |params| {
            let expression = params["expression"].as_str().unwrap_or_default();
            if expression.starts_with(TAKE_PREFIX) {
                return Ok(value(&json!({
                    "url": "https://user:pw@shop.test/cart?token=abc",
                    "title": title,
                    "html": "<!doctype html><html><body><p>Hello</p></body></html>",
                    "console": console.take().unwrap_or_else(|| json!([])),
                    "dropped": 0,
                })));
            }
            if expression == RELEASE_EXPRESSION {
                return Ok(value(&json!({ "console": [], "dropped": 0 })));
            }
            Ok(value(&Value::Null))
        });
        mock.reply(
            "Page.captureScreenshot",
            json!({ "data": base64::engine::general_purpose::STANDARD.encode(b"\xff\xd8jpeg\xff\xd9") }),
        );
        mock.reply(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "identifier": "42" }),
        );
    }

    /// A tab of a mocked browser that waits only briefly for elements.
    async fn tab() -> (Page, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed")
            .with_timeout(Duration::from_millis(150));
        (page, mock)
    }

    /// A page ready to be traced, and the folder (absent) to trace into.
    async fn traced_tab(console: Value) -> (Page, MockCtrl, tempfile::TempDir, PathBuf) {
        let (page, mock) = tab().await;
        script(&mock, console, "Cart");
        let temp = tempfile::tempdir().expect("create temp directory");
        let dir = temp.path().join("trace");
        (page, mock, temp, dir)
    }

    fn json_file(dir: &Path, name: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).expect("read file to string"))
            .expect("parse JSON string")
    }

    /// Every file under `dir`, read as lossy text.
    fn all_text(dir: &Path) -> String {
        let mut text = String::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(path) = stack.pop() {
            for entry in std::fs::read_dir(path).expect("read directory") {
                let path = entry.expect("entry should succeed").path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    text.push_str(&String::from_utf8_lossy(
                        &std::fs::read(&path).expect("read file bytes"),
                    ));
                }
            }
        }
        text
    }

    #[tokio::test]
    async fn goto_is_noted_with_the_address_and_without_its_credentials() {
        let (page, mock, _temp, dir) = traced_tab(json!([])).await;
        let recorder = page
            .start_trace(&dir)
            .await
            .expect("start trace should succeed");

        page.goto("https://ada:lovelace@shop.test/login?next=%2F")
            .await
            .expect("goto should succeed");
        recorder.stop().await.expect("stop session or service");

        let file = json_file(&dir, "trace.json");
        assert_eq!(file["actions"][0]["name"], "goto");
        assert_eq!(
            file["actions"][0]["detail"],
            "https://shop.test/login?next=%2F"
        );
        assert!(!all_text(&dir).contains("lovelace"));
        assert_ne!(mock.calls_to("Page.navigate").len(), 0);
    }

    #[tokio::test]
    async fn a_failed_goto_notes_its_error_without_the_address_credentials() {
        let (page, mock, _temp, dir) = traced_tab(json!([])).await;
        mock.reply(
            "Page.navigate",
            json!({ "errorText": "net::ERR_NAME_NOT_RESOLVED" }),
        );
        let recorder = page
            .start_trace(&dir)
            .await
            .expect("start trace should succeed");

        let result = page.goto("https://admin:s3cret@staging.internal/").await;
        recorder.stop().await.expect("stop session or service");

        assert!(matches!(
            result.as_ref().map_err(SeleniumBaseError::kind),
            Err(ErrorKind::Navigation { .. })
        ));
        let file = json_file(&dir, "trace.json");
        let action = &file["actions"][0];
        assert_eq!(action["ok"], false);
        assert_eq!(
            action["error"],
            "navigation to 'https://staging.internal/' failed: net::ERR_NAME_NOT_RESOLVED"
        );
        assert_eq!(action["detail"], "https://staging.internal/");
        assert!(!all_text(&dir).contains("s3cret"));
    }

    #[tokio::test]
    async fn a_goto_refused_before_it_is_sent_notes_no_credentials_either() {
        let (page, mock, _temp, dir) = traced_tab(json!([])).await;
        let recorder = page
            .start_trace(&dir)
            .await
            .expect("start trace should succeed");

        // Without a scheme the address is refused as one with the scheme
        // `admin`, and the refusal quotes it.
        let schemeless = page.goto("admin:s3cret@staging.internal").await;
        let foreign = page.goto("ftp://admin:s3cret@staging.internal/").await;
        recorder.stop().await.expect("stop session or service");

        assert!(schemeless.is_err() && foreign.is_err());
        assert_eq!(mock.calls_to("Page.navigate").len(), 0);
        let file = json_file(&dir, "trace.json");
        assert_eq!(
            file["actions"]
                .as_array()
                .expect("JSON value should be an array")
                .len(),
            2
        );
        assert!(!all_text(&dir).contains("s3cret"));
    }
}

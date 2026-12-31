use super::*;
use std::time::Duration;
#[cfg(feature = "webdriver")]
use thirtyfour::error::{WebDriverError, WebDriverErrorInner};

#[test]
fn element_not_found_carries_strategy() {
    let err = SeleniumBaseError::element_not_found("//div[@id='x']");
    assert!(matches!(err.kind(), ErrorKind::ElementNotFound{
            selector,
            strategy,
        }
        if selector == "//div[@id='x']" && strategy == "xpath"));
}

#[test]
fn wait_timeout_keeps_compat_shape() {
    let err = SeleniumBaseError::wait_timeout("visible //h1", Some(Duration::from_secs(5)));
    assert!(matches!(err.kind(), ErrorKind::WaitTimeout(_)));
    let msg = err.to_string();
    assert!(msg.contains("visible //h1"));
    assert!(msg.contains("5000"));
}

#[test]
fn wait_timeout_without_duration() {
    let err = SeleniumBaseError::wait_timeout("ready", None);
    assert!(matches!(err.kind(), ErrorKind::WaitTimeout(_)));
}

#[test]
fn transient_detection() {
    assert!(SeleniumBaseError::browser_disconnected("reset").is_transient());
    assert!(!SeleniumBaseError::invalid_config("bad").is_transient());
}

#[test]
fn element_error_detection() {
    assert!(SeleniumBaseError::element_not_found("#x").is_element_error());
    assert!(!SeleniumBaseError::invalid_config("x".to_owned()).is_element_error());
}

#[test]
fn category_is_stable() {
    assert_eq!(
        SeleniumBaseError::element_not_found("#x").category(),
        "element_not_found"
    );
}

#[test]
fn hint_for_not_found() {
    let err = SeleniumBaseError::element_not_found("#missing");
    let hint = err.hint().expect("hint should succeed");
    assert!(hint.contains("#missing"));
    assert!(hint.contains("css selector"));
}

/// The error `inner` becomes when `?` turns it into ours.
#[cfg(feature = "webdriver")]
fn driver_said(inner: WebDriverErrorInner) -> SeleniumBaseError {
    SeleniumBaseError::from(WebDriverError::from_inner(inner))
}

/// What the driver sends with an answer, as the WebDriver library holds it.
#[cfg(feature = "webdriver")]
fn info() -> thirtyfour::error::WebDriverErrorInfo {
    thirtyfour::error::WebDriverErrorInfo::new("the driver's words".to_owned())
}

/// The kind of the driver error that `error` is; panics with what it is instead.
#[cfg(feature = "webdriver")]
fn kind_of_driver_error(error: SeleniumBaseError) -> DriverErrorKind {
    match error.kind() {
        ErrorKind::WebDriver(driver) => driver.kind(),
        other => panic!("expected a WebDriver error, got {other:?}"),
    }
}

#[cfg(feature = "webdriver")]
#[test]
fn every_case_of_the_webdriver_librarys_error_is_told_by_its_kind() {
    use DriverErrorKind as Kind;
    use WebDriverErrorInner as Inner;
    let cases = [
        (Inner::NoSuchElement(info()), Kind::ElementNotFound),
        (Inner::StaleElementReference(info()), Kind::StaleElement),
        (
            Inner::ElementNotInteractable(info()),
            Kind::ElementNotInteractable,
        ),
        (
            Inner::ElementClickIntercepted(info()),
            Kind::ElementNotInteractable,
        ),
        (
            Inner::InvalidElementState(info()),
            Kind::ElementNotInteractable,
        ),
        (
            Inner::MoveTargetOutOfBounds(info()),
            Kind::ElementNotInteractable,
        ),
        (Inner::NoSuchFrame(info()), Kind::FrameNotFound),
        (Inner::NoSuchWindow(info()), Kind::WindowNotFound),
        (Inner::NoSuchAlert(info()), Kind::AlertNotFound),
        (Inner::NoSuchCookie(info()), Kind::CookieNotFound),
        (Inner::JavascriptError(info()), Kind::ScriptFailed),
        (Inner::Timeout("slow".to_owned()), Kind::TimedOut),
        (Inner::WebDriverTimeout(info()), Kind::TimedOut),
        (Inner::ScriptTimeout(info()), Kind::TimedOut),
        (Inner::SessionNotCreated(info()), Kind::BrowserLaunch),
        (Inner::InvalidArgument(info()), Kind::InvalidArgument),
        (
            Inner::InvalidUrl(url::Url::parse("not a url").expect_err("invalid URL should fail")),
            Kind::InvalidArgument,
        ),
        (Inner::InvalidCookieDomain(info()), Kind::InvalidArgument),
        (Inner::UnableToSetCookie(info()), Kind::InvalidArgument),
        (
            Inner::RequestFailed("refused".to_owned()),
            Kind::Unreachable,
        ),
        (Inner::HttpError("502".to_owned()), Kind::Unreachable),
        (
            Inner::IoError(std::io::Error::other("disk")),
            Kind::Unreachable,
        ),
        (Inner::UnknownResponse(500, "?".to_owned()), Kind::Other),
        (Inner::NotInSpec(info()), Kind::Other),
        (Inner::ParseError("x".to_owned()), Kind::Other),
        (Inner::Json("x".to_owned()), Kind::Other),
        (Inner::InsecureCertificate(info()), Kind::Other),
        (Inner::NotFound("x".to_owned(), "y".to_owned()), Kind::Other),
    ];
    for (inner, kind) in cases {
        let said = format!("{inner:?}");
        assert_eq!(kind_of_driver_error(driver_said(inner)), kind, "{said}");
    }
    // A case of the library that the table does not name is `Other`.
    let fatal = SeleniumBaseError::from(WebDriverError::FatalError("boom".to_owned()));
    assert_eq!(kind_of_driver_error(fatal), Kind::Other);
}

#[cfg(feature = "webdriver")]
#[test]
fn an_invalid_session_id_is_a_browser_that_is_gone() {
    let error = driver_said(WebDriverErrorInner::InvalidSessionId(info()));
    assert!(
        matches!(error.kind(), ErrorKind::BrowserDisconnected{ reason }
            if reason.contains("the driver's words")),
        "{error:?}"
    );
    assert!(error.is_transient());
}

#[cfg(feature = "webdriver")]
#[test]
fn an_invalid_selector_is_the_selector_error() {
    let error = driver_said(WebDriverErrorInner::InvalidSelector(info()));
    assert!(
        matches!(error.kind(), ErrorKind::InvalidSelector(detail)
            if detail.contains("the driver's words")),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), 2);
}

#[cfg(feature = "webdriver")]
#[test]
fn a_driver_error_keeps_the_drivers_words_and_the_error_that_carried_them() {
    let error = driver_said(WebDriverErrorInner::NoSuchAlert(info()));
    let ErrorKind::WebDriver(driver) = error.kind() else {
        panic!("expected a WebDriver error, got {error:?}");
    };

    assert!(driver.message().contains("the driver's words"));
    assert_eq!(
        error.to_string(),
        format!("webdriver command failed: {}", driver.message())
    );
    let source = std::error::Error::source(driver).expect("the carrying error is the source");
    assert!(source.downcast_ref::<WebDriverError>().is_some());
    // The category and the exit status are those of the variant.
    assert_eq!((error.category(), error.exit_code()), ("webdriver", 4));
    // An error made by hand has no WebDriver library error behind it.
    let by_hand = DriverError::new(DriverErrorKind::Other, "x");
    assert!(std::error::Error::source(&by_hand).is_none());
}

#[cfg(feature = "webdriver")]
#[test]
fn a_summary_is_one_line_without_the_stack_trace() {
    use thirtyfour::error::{WebDriverErrorInfo, WebDriverErrorValue};
    let info = WebDriverErrorInfo {
        status: 400,
        error: "element click intercepted".to_owned(),
        value: WebDriverErrorValue {
            message: "element click intercepted: other element would receive the click".to_owned(),
            error: None,
            stacktrace: Some("#0 0x1 first\n#1 0x2 second".to_owned()),
            data: None,
        },
    };
    let error = driver_said(WebDriverErrorInner::ElementClickIntercepted(info));
    let ErrorKind::WebDriver(driver) = error.into_kind() else {
        panic!("expected a WebDriver error");
    };

    let summary = driver.summary();

    assert!(
        summary.contains("other element would receive the click"),
        "{summary}"
    );
    assert!(
        !summary.contains("#0") && !summary.contains('\n'),
        "{summary}"
    );
    // The whole text stays the message.
    assert!(driver.message().contains("#0 0x1 first"));
}

#[test]
fn every_kind_has_advice_of_its_own() {
    use DriverErrorKind as Kind;
    let kinds = [
        Kind::ElementNotFound,
        Kind::StaleElement,
        Kind::ElementNotInteractable,
        Kind::FrameNotFound,
        Kind::WindowNotFound,
        Kind::AlertNotFound,
        Kind::CookieNotFound,
        Kind::ScriptFailed,
        Kind::TimedOut,
        Kind::BrowserLaunch,
        Kind::InvalidArgument,
        Kind::Unreachable,
        Kind::Other,
    ];
    let mut seen = Vec::new();
    for kind in kinds {
        let error = SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
            kind,
            "the driver's words",
        )));
        let hint = error.hint().expect("every error has a hint");
        assert!(hint.len() > 40 && hint.ends_with('.'), "{kind:?}: {hint}");
        assert!(!seen.contains(&hint), "{kind:?} repeats advice: {hint}");
        seen.push(hint);
    }
}

/// One error of every kind, for checks that must hold for all of them.
fn one_of_each() -> Vec<SeleniumBaseError> {
    vec![
        SeleniumBaseError::element_not_found("#x"),
        SeleniumBaseError::element_not_interactable("#x", "hidden"),
        SeleniumBaseError::stale_element("#x"),
        SeleniumBaseError::from(ErrorKind::InvalidSelector("p[".to_owned())),
        SeleniumBaseError::wait_timeout("visible #x", None),
        SeleniumBaseError::browser_launch("chrome", "missing"),
        SeleniumBaseError::browser_disconnected("reset"),
        SeleniumBaseError::session_not_started(),
        SeleniumBaseError::navigation("https://a.test", "dns"),
        SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
            DriverErrorKind::Other,
            "boom",
        ))),
        SeleniumBaseError::cdp_driver("boom"),
        SeleniumBaseError::playwright("boom"),
        SeleniumBaseError::patcher("chromedriver", "read only"),
        SeleniumBaseError::stealth("bad"),
        SeleniumBaseError::network("https://a.test", 404, "gone"),
        SeleniumBaseError::download("https://a.test/f", "gone"),
        SeleniumBaseError::from(std::io::Error::other("disk")),
        SeleniumBaseError::from(
            serde_json::from_str::<u8>("x").expect_err("invalid JSON string should fail"),
        ),
        SeleniumBaseError::parse("x", "a number"),
        SeleniumBaseError::invalid_config("bad"),
        SeleniumBaseError::assertion_failed("bad"),
        SeleniumBaseError::unsupported("bad"),
        SeleniumBaseError::gui("bad"),
        SeleniumBaseError::screenshot("bad"),
        SeleniumBaseError::pdf("bad"),
        SeleniumBaseError::authentication("bad"),
        SeleniumBaseError::mcp("tool", "bad"),
        SeleniumBaseError::python_migration("bad"),
        SeleniumBaseError::test_lifecycle("bad"),
        SeleniumBaseError::database("bad".to_owned()),
        SeleniumBaseError::plugin("adblock", "bad"),
        SeleniumBaseError::plugin("", "bad"),
    ]
}

#[test]
fn every_error_has_a_hint_that_says_more_than_its_message() {
    for error in one_of_each() {
        let hint = error.hint();
        let hint = hint.as_deref().unwrap_or_default();
        assert!(
            hint.len() > 40 && hint.ends_with(['.', '?']),
            "{}: {hint:?}",
            error.category()
        );
        assert_ne!(hint, error.to_string());
    }
}

#[test]
fn exit_codes_follow_the_category() {
    let code = |error: SeleniumBaseError| error.exit_code();
    assert_eq!(code(SeleniumBaseError::assertion_failed("x")), 1);
    assert_eq!(code(SeleniumBaseError::invalid_config("x")), 2);
    assert_eq!(code(SeleniumBaseError::element_not_found("#x")), 3);
    assert_eq!(code(SeleniumBaseError::wait_timeout("x", None)), 3);
    assert_eq!(code(SeleniumBaseError::session_not_started()), 4);
    assert_eq!(code(SeleniumBaseError::navigation("u", "r")), 5);
    assert_eq!(code(SeleniumBaseError::database("x".to_owned())), 6);
    assert_eq!(code(SeleniumBaseError::mcp("t", "r")), 7);
    for error in one_of_each() {
        assert!((1..=7).contains(&error.exit_code()), "{error}");
    }
}

#[cfg(feature = "plugins")]
#[test]
fn a_plugin_error_keeps_the_plugins_name_and_its_message() {
    use seleniumbase_rs_plugin::PluginError;

    let error = SeleniumBaseError::from(PluginError::Hook {
        plugin: "adblock".to_owned(),
        hook: "on_page_created",
        message: "boom".to_owned(),
    });
    assert!(
        matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "adblock"),
        "{error:?}"
    );
    assert!(error.to_string().contains("on_page_created"), "{error}");
    assert!(
        error
            .hint()
            .expect("hint should succeed")
            .contains("`adblock`")
    );
    assert_eq!(error.exit_code(), 4);

    let missing = SeleniumBaseError::from(PluginError::MissingDependency {
        plugin: "stealth".to_owned(),
        missing: "user-agent".to_owned(),
    });
    assert!(matches!(missing.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "stealth"));
    assert!(missing.to_string().contains("`user-agent`"), "{missing}");

    let other = SeleniumBaseError::from(PluginError::other("no reason"));
    assert!(matches!(other.kind(), ErrorKind::Plugin{ plugin, .. } if plugin.is_empty()));
    assert!(
        other
            .hint()
            .expect("hint should succeed")
            .starts_with("A plugin")
    );
}

#[cfg(feature = "plugins")]
#[test]
fn the_newer_plugin_errors_name_the_plugin_that_is_at_fault() {
    use seleniumbase_rs_plugin::PluginError as E;

    let named = |error: E| match SeleniumBaseError::from(error).into_kind() {
        ErrorKind::Plugin { plugin, .. } => plugin,
        other => panic!("{other:?}"),
    };
    let owned = |text: &str| text.to_owned();

    assert_eq!(
        named(E::Unsupported {
            plugin: owned("tor"),
            capability: owned("net.intercept"),
            host: "an embedded webview",
        }),
        "tor"
    );
    assert_eq!(
        named(E::Capability {
            plugin: owned("shield"),
            capability: owned("launch.args"),
            reason: owned("it is required but not granted"),
        }),
        "shield"
    );
    assert_eq!(named(E::Undeclared(owned("legacy"))), "legacy");
    assert_eq!(
        named(E::Conflict {
            a: owned("tor"),
            b: owned("vpn"),
        }),
        "tor",
        "the plugin that declares the conflict"
    );
    assert_eq!(
        named(E::Sealed {
            field: "proxy",
            a: owned("tor"),
            b: owned("vpn"),
        }),
        "vpn",
        "the plugin that tried to change what the other sealed"
    );
    assert_eq!(named(E::Cycle(vec![owned("a"), owned("b")])), "");
    assert_eq!(named(E::Config(owned("bad option"))), "");

    let denied = SeleniumBaseError::from(E::Capability {
        plugin: owned("shield"),
        capability: owned("launch.args"),
        reason: owned("it is required but not granted"),
    });
    assert!(denied.to_string().contains("not granted"), "{denied}");
    let hint = denied.hint().expect("hint should succeed");
    assert!(
        hint.contains("`shield`") && hint.contains("with_trusted"),
        "{hint}"
    );
}

#[test]
fn the_strategy_named_in_an_error_is_the_one_the_lookup_uses() {
    let strategy = |selector: &str| match SeleniumBaseError::element_not_found(selector).into_kind()
    {
        ErrorKind::ElementNotFound { strategy, .. } => strategy,
        other => panic!("{other}"),
    };
    assert_eq!(strategy("text=Home"), "link text");
    assert_eq!(strategy("p_link=Ho"), "partial link text");
    assert_eq!(strategy("parent::div"), "xpath");
    assert_eq!(strategy("(//a)[2]"), "xpath");
    assert_eq!(
        strategy("name=q"),
        "css selector",
        "name= is not a strategy, so it is looked up as CSS"
    );
}

#[test]
fn a_likely_mistake_in_a_selector_is_pointed_out() {
    let advice = |selector: &str| selector_advice(selector).unwrap_or_default();
    assert!(
        advice("lnk=Home").contains("`link=Home`"),
        "{}",
        advice("lnk=Home")
    );
    assert!(advice("css=#a").contains("Drop the `css=` prefix"));
    assert!(advice("xpath=//a").contains("Drop the `xpath=` prefix"));
    assert!(advice("id=main").contains("`#main`"));
    assert!(advice("name=q").contains("[name=\"q\"]"));
    assert!(advice("div[@id='x']").contains("`//div[@id='x']`"));
    assert!(advice("#a[").contains("not balanced"));
    assert!(advice("  ").contains("empty"));
    for fine in [
        "#ok",
        "a[href='x']",
        "//a[@id='(']",
        "link=Foo (bar",
        "input[name=q]",
    ] {
        assert_eq!(selector_advice(fine), None, "{fine}");
    }
}

#[test]
fn the_not_found_hint_carries_the_selector_advice() {
    let hint = SeleniumBaseError::element_not_found("lnk=Home")
        .hint()
        .expect("hint should succeed");
    assert!(
        hint.contains("lnk=Home") && hint.contains("`link=Home`"),
        "{hint}"
    );
}

#[test]
fn close_matches_allow_a_typo_or_two_but_not_a_different_word() {
    let tools = ["click_element", "type_text", "open_url", "close_browser"];
    assert_eq!(closest_match("clik_element", tools), Some("click_element"));
    assert_eq!(closest_match("Open_URL", tools), Some("open_url"));
    assert_eq!(closest_match("lnik", ["link", "name"]), Some("link"));
    assert_eq!(closest_match("open", ["close"]), None);
    assert_eq!(closest_match("make_coffee", tools), None);
    assert_eq!(closest_match("type_text", tools), None, "not a typo");
}

#[test]
fn hints_follow_what_the_backend_said() {
    let hint = |error: SeleniumBaseError| error.hint().expect("hint should succeed");
    assert!(
        hint(SeleniumBaseError::cdp_driver(
            "Execution context was destroyed"
        ))
        .contains("navigated away")
    );
    assert!(
        hint(SeleniumBaseError::cdp_driver(
            "ReferenceError: x is not defined"
        ))
        .contains("script threw")
    );
    assert!(hint(SeleniumBaseError::network("https://a.test", 403, "no")).contains("credentials"));
    assert!(hint(SeleniumBaseError::network("https://a.test", 503, "no")).contains("Server error"));
    assert!(
        hint(SeleniumBaseError::from(std::io::Error::from(
            std::io::ErrorKind::NotFound
        )))
        .contains("does not exist")
    );
}

#[test]
fn display_is_actionable() {
    let err = SeleniumBaseError::patcher("chromedriver", "checksum mismatch");
    let msg = err.to_string();
    assert!(msg.contains("chromedriver"));
    assert!(msg.contains("checksum mismatch"));
}

/// What the `error-backtrace` feature adds after the hint of `{:?}`: the backtrace, when
/// `RUST_BACKTRACE` made one be captured.
#[cfg(feature = "error-backtrace")]
fn backtrace_suffix(error: &SeleniumBaseError, color: bool) -> String {
    error.backtrace().map_or_else(String::new, |backtrace| {
        format!(
            "\n{}",
            super::color::format_backtrace(&backtrace.to_string(), color)
        )
    })
}

/// Without the `error-backtrace` feature `{:?}` ends with the hint.
#[cfg(not(feature = "error-backtrace"))]
fn backtrace_suffix(_error: &SeleniumBaseError, _color: bool) -> String {
    String::new()
}

#[test]
fn debug_is_the_message_and_the_hint_so_a_failing_main_reads_well() {
    let expected_color = super::color::stderr_color();
    for error in one_of_each() {
        let shown = format!("{error:?}");
        assert_eq!(
            shown,
            error.debug_with_color(expected_color),
            "{}",
            error.category()
        );
        assert!(!shown.contains(" { "), "{shown}");
    }
    // What `fn main() -> Result<(), SeleniumBaseError>` prints on failure.
    let sample = SeleniumBaseError::element_not_found("button");
    let printed = format!("Error: {sample:?}");
    assert_eq!(
        printed,
        format!("Error: {}", sample.debug_with_color(expected_color))
    );
    assert!(
        printed.contains("element not found: button (strategy: css selector)"),
        "{printed}"
    );
    assert!(printed.contains("hint:"), "{printed}");
    assert!(!printed.contains("ElementNotFound"), "{printed}");
}

#[test]
fn debug_is_styled_only_when_colour_is_on() {
    let error = SeleniumBaseError::element_not_found("button");
    let hint = error.hint().expect("a hint");
    let colored = error.debug_with_color(true);
    let expected_hint = super::color::highlight_cli_prose(
        &hint,
        super::color::palette::DIM,
        super::color::TerminalCaps::TRUECOLOR,
    );
    assert_eq!(
        colored,
        format!(
            "\x1b[31;1m{error}\x1b[0m\n\x1b[33;1mhint:\x1b[0m {expected_hint}{}",
            backtrace_suffix(&error, true)
        )
    );
    assert!(colored.contains("\x1b[36;1m`button`\x1b[0m"), "{colored:?}");
    assert_eq!(
        super::color::strip_ansi(&colored),
        format!("{error}\nhint: {hint}{}", backtrace_suffix(&error, false))
    );
    assert_eq!(
        error.debug_with_color(false),
        format!("{error}\nhint: {hint}{}", backtrace_suffix(&error, false))
    );
}

#[test]

fn alternate_debug_keeps_a_structured_form() {
    let shown = format!("{:#?}", SeleniumBaseError::wait_timeout("visible #x", None));
    assert!(shown.starts_with("SeleniumBaseError {"), "{shown}");
    assert!(shown.contains("category: \"wait_timeout\""), "{shown}");
    assert!(shown.contains("exit_code: 3"), "{shown}");
    assert!(shown.contains("transient: true"), "{shown}");
    assert!(shown.contains("visible #x"), "{shown}");
    assert!(shown.contains("hint: Some("), "{shown}");
}

#[test]
fn result_ext_attaches_context() {
    let res: std::result::Result<(), std::io::Error> =
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "oops"));
    let error = res
        .sb_context("reading config")
        .expect_err("sb context should fail");
    let msg = error.to_string();
    assert!(msg.contains("reading config"), "{msg}");
    assert!(msg.contains("oops"), "{msg}");
    let source = std::error::Error::source(&error).expect("the io error");
    assert_eq!(source.to_string(), "oops");
    assert_eq!(error.category(), "context");
    assert_eq!(error.exit_code(), 2);

    let inner: Result<()> = Err(SeleniumBaseError::wait_timeout("visible #x", None));
    let wrapped = inner
        .sb_context("opening the page")
        .expect_err("sb context should fail");
    assert_eq!(wrapped.category(), "wait_timeout");
    assert_eq!(wrapped.exit_code(), 3);
    assert!(wrapped.is_transient());
}

#[test]
fn a_plugin_value_without_a_cause_has_no_source() {
    let error = SeleniumBaseError::plugin("adblock", "refused");
    assert_eq!(error.to_string(), "plugin error: refused");
    assert!(std::error::Error::source(&error).is_none());
}

#[test]
fn a_database_driver_error_keeps_its_cause() {
    let cause = std::io::Error::other("locked");
    let error = SeleniumBaseError::new(ErrorKind::Database(cause.to_string()), cause);
    assert_eq!(error.to_string(), "database error: locked");
    assert_eq!(error.category(), "database");
    assert_eq!(error.exit_code(), 6);
    let source = std::error::Error::source(&error).expect("the driver error");
    assert_eq!(source.to_string(), "locked");
}

#[cfg(feature = "plugins")]
#[test]
fn converting_a_plugin_error_keeps_it() {
    use seleniumbase_rs_plugin::PluginError;
    let error = SeleniumBaseError::from(PluginError::DuplicateName("twice".to_owned()));
    assert!(error.to_string().starts_with("plugin error:"));
    match error.kind() {
        ErrorKind::Plugin { plugin, .. } => {
            assert_eq!(plugin, "twice");
        }
        other => panic!("{other}"),
    }
    assert!(
        std::error::Error::source(&error)
            .expect("the plugin error")
            .downcast_ref::<PluginError>()
            .is_some()
    );
}

#[test]
fn remediation_classifies_error_kinds_and_unwraps_context() {
    assert_eq!(
        SeleniumBaseError::wait_timeout("visible #x", None).remediation(),
        ErrorRemediation::Retry,
    );
    assert!(
        SeleniumBaseError::stale_element("#x")
            .remediation()
            .is_retryable()
    );
    assert_eq!(
        SeleniumBaseError::network("https://example.test", 503, "unavailable").remediation(),
        ErrorRemediation::Retry,
    );
    assert_eq!(
        SeleniumBaseError::browser_disconnected("closed").remediation(),
        ErrorRemediation::RestartSession,
    );
    assert_eq!(
        SeleniumBaseError::session_not_started().remediation(),
        ErrorRemediation::RestartSession,
    );
    assert_eq!(
        SeleniumBaseError::captcha("Turnstile", 3, "did not clear").remediation(),
        ErrorRemediation::SolveChallenge,
    );
    assert_eq!(
        SeleniumBaseError::invalid_selector("[").remediation(),
        ErrorRemediation::FixInput,
    );
    assert_eq!(
        SeleniumBaseError::strict_mode_violation(".row", 3).remediation(),
        ErrorRemediation::FixInput,
    );
    assert_eq!(
        SeleniumBaseError::assertion_failed("mismatch").remediation(),
        ErrorRemediation::Terminal,
    );
    assert_eq!(
        SeleniumBaseError::element_not_found("#missing").remediation(),
        ErrorRemediation::Terminal,
    );
    assert_eq!(
        SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
            DriverErrorKind::TimedOut,
            "timed out",
        )))
        .remediation(),
        ErrorRemediation::Retry,
    );

    let wrapped: Result<()> = Err(SeleniumBaseError::captcha("Turnstile", 1, "blocked"));
    assert_eq!(
        wrapped
            .sb_context("checkout step")
            .expect_err("sb context should fail")
            .remediation(),
        ErrorRemediation::SolveChallenge,
    );
    assert_eq!(
        ErrorRemediation::SolveChallenge.to_string(),
        "solve_challenge"
    );
    assert!(!ErrorRemediation::FixInput.is_retryable());
}

#[test]
fn format_pretty_renders_plain_and_colored_diagnostics_with_causes() {
    let root = std::io::Error::other("disk full");
    let err = SeleniumBaseError::new(ErrorKind::Database("could not save".to_owned()), root);

    let plain = err.format_pretty(false);
    assert!(
        !plain.contains('\x1b'),
        "plain must have no escapes: {plain:?}"
    );
    assert!(
        plain.starts_with("[FAIL] sbrs::database [TERMINAL]\n"),
        "{plain}"
    );
    assert!(
        plain.contains("  x database error: could not save\n"),
        "{plain}"
    );
    assert!(plain.contains("  -> caused by: disk full\n"), "{plain}");
    assert!(plain.contains("  hint: "), "{plain}");

    let colored = err.format_pretty(true);
    assert!(
        colored.contains("\x1b[31;1m[FAIL]\x1b[0m"),
        "bold red [FAIL]: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[36;1msbrs::database\x1b[0m"),
        "bold cyan category: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[31;1m[TERMINAL]\x1b[0m"),
        "bold red remediation badge: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[31;1mx database error: could not save\x1b[0m"),
        "bold red message: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[2m-> caused by:\x1b[0m \x1b[33mdisk full\x1b[0m"),
        "dim label + yellow cause: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[33;1mhint:\x1b[0m \x1b[36m"),
        "yellow hint label + cyan hint text: {colored:?}"
    );

    // Deduplicates a direct I/O source whose text already ends the message.
    let io_err = SeleniumBaseError::from(std::io::Error::other("permission denied"));
    let io_plain = io_err.format_pretty(false);
    assert!(
        !io_plain.contains("-> caused by:"),
        "duplicate suffix cause should be omitted: {io_plain}"
    );
}

#[test]
fn format_pretty_covers_all_remediation_badges_and_sanitizes_escapes() {
    let retry = SeleniumBaseError::wait_timeout("visible #save", None).format_pretty(false);
    assert!(retry.contains("[RETRY]"), "{retry}");

    let restart = SeleniumBaseError::session_not_started().format_pretty(false);
    assert!(restart.contains("[RESTART SESSION]"), "{restart}");

    let challenge = SeleniumBaseError::captcha("Turnstile", 2, "not cleared").format_pretty(false);
    assert!(challenge.contains("[SOLVE CHALLENGE]"), "{challenge}");

    let fix = SeleniumBaseError::invalid_selector("[").format_pretty(false);
    assert!(fix.contains("[FIX INPUT]"), "{fix}");

    // Hostile terminal escapes in message, cause, and hint must be neutralized.
    let hostile_cause = std::io::Error::other("bad\x1b]0;owned\x07");
    let hostile = SeleniumBaseError::new(
        ErrorKind::ElementNotFound {
            selector: "#x\x1b[2J".to_owned(),
            strategy: "css".to_owned(),
        },
        hostile_cause,
    );
    let plain = hostile.format_pretty(false);
    assert!(
        !plain.contains('\x1b') && !plain.contains('\x07'),
        "{plain:?}"
    );
    assert!(plain.contains('\u{fffd}'), "{plain:?}");

    let colored = hostile.format_pretty(true);
    assert!(
        !colored.contains("\x1b[2J") && !colored.contains("\x1b]0;") && !colored.contains('\x07'),
        "{colored:?}"
    );
    assert!(colored.contains('\u{fffd}'), "{colored:?}");

    let auto = SeleniumBaseError::session_not_started().pretty();
    assert!(auto.contains("sbrs::session_not_started"), "{auto}");
}

#[test]
fn format_pretty_uses_undercurl_for_invalid_expressions_and_bold_italic_for_env_vars() {
    let bad_sel = SeleniumBaseError::invalid_selector("div[id=");
    let plain_sel = bad_sel.format_pretty(false);
    let colored_sel = bad_sel.format_pretty(true);
    assert!(!plain_sel.contains('\x1b'));
    assert!(
        colored_sel.contains("\x1b[31m\x1b[4:3mdiv[id=\x1b[0m"),
        "expected undercurled selector: {colored_sel:?}"
    );
    assert_eq!(super::color::strip_ansi(&colored_sel), plain_sel);

    let bad_parse = SeleniumBaseError::parse("not-a-port", "u16");
    let plain_parse = bad_parse.format_pretty(false);
    let colored_parse = bad_parse.format_pretty(true);
    assert!(!plain_parse.contains('\x1b'));
    assert!(
        colored_parse.contains("\x1b[31m\x1b[4:3mnot-a-port\x1b[0m"),
        "expected undercurled parse input: {colored_parse:?}"
    );
    assert_eq!(super::color::strip_ansi(&colored_parse), plain_parse);

    let db_err = SeleniumBaseError::database("locked".to_owned());
    let plain_db = db_err.format_pretty(false);
    let colored_db = db_err.format_pretty(true);
    assert!(
        colored_db.contains("\x1b[35;1;3mSB_REPORT_DB\x1b[0m"),
        "expected bold+italic SB_REPORT_DB env var in hint: {colored_db:?}"
    );
    assert_eq!(super::color::strip_ansi(&colored_db), plain_db);

    let cfg_err = SeleniumBaseError::invalid_config("invalid SB_BROWSER value");
    let cfg_colored = cfg_err.format_pretty_for(super::color::TerminalCaps::TRUECOLOR);
    assert!(
        cfg_colored.contains("\x1b[35;1;3mSB_BROWSER\x1b[0m"),
        "expected bold+italic SB_BROWSER env var in error message: {cfg_colored:?}"
    );
    let sel_ansi16 = bad_sel.format_pretty_for(super::color::TerminalCaps::ANSI16);
    assert!(
        !sel_ansi16.contains(super::color::UNDERCURL),
        "ANSI16 degrades undercurl to underline: {sel_ansi16:?}"
    );
    assert!(sel_ansi16.contains("\x1b[31;4mdiv[id=\x1b[0m"));
}

#[cfg(feature = "error-backtrace")]
#[test]
fn error_backtrace_feature_exposes_backtrace_and_formats_in_color() {
    let err = SeleniumBaseError::session_not_started();
    // `backtrace()` compiles and returns Option without panicking whether RUST_BACKTRACE is set or not.
    let _ = err.backtrace();

    let captured = std::backtrace::Backtrace::force_capture();
    let formatted = super::color::format_backtrace(&captured.to_string(), true);
    assert!(
        formatted.contains("\x1b[36m0:\x1b[0m"),
        "frame 0 is labelled: {formatted}"
    );
    assert!(formatted.contains('\x1b'));
}

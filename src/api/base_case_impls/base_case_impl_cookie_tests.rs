// Tests of `get_cookie`, `get_cookies` and `add_cookie` against a scripted test
// WebDriver (no browser). Included (for tests only) at the end of
// `base_case.rs` like the files beside it.

mod tests_cookie_calls {
    use crate::cookie::SameSite;
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use serde_json::json;

    /// A page whose only cookie is `sid`; the driver says "no such cookie"
    /// for any other name.
    fn page_with_sid() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/cookie/sid") => Reply::Value(json!({
                    "name": "sid", "value": "abc", "domain": "www.example.test", "path": "/",
                    "secure": true, "httpOnly": true, "expiry": 4_102_444_800_i64,
                    "sameSite": "Lax"
                })),
                ("GET", "/cookie/missing") => Reply::Error(404, "no such cookie"),
                ("GET", "/cookie/broken") => Reply::Error(500, "unknown error"),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// The cookie `sid` as the tests below expect to read it.
    fn sid() -> Cookie {
        Cookie::new("sid", "abc")
            .domain("www.example.test")
            .secure(true)
            .http_only(true)
            .expires(4_102_444_800.0)
            .same_site(SameSite::Lax)
    }

    /// The session cookie `theme`.
    fn theme() -> Cookie {
        Cookie::new("theme", "dark").domain("www.example.test")
    }

    /// The two cookies as WebDriver reports them.
    fn webdriver_cookies() -> Value {
        json!([
            {
                "name": "sid", "value": "abc", "domain": "www.example.test", "path": "/",
                "secure": true, "httpOnly": true, "expiry": 4_102_444_800_i64,
                "sameSite": "Lax"
            },
            {
                "name": "theme", "value": "dark", "domain": "www.example.test", "path": "/",
                "secure": false, "httpOnly": false
            }
        ])
    }

    /// The same two cookies as the DevTools Protocol reports them: a float `expires`, `-1`
    /// for a session cookie, and fields WebDriver has no name for.
    fn devtools_cookies() -> Value {
        json!([
            {
                "name": "sid", "value": "abc", "domain": "www.example.test", "path": "/",
                "expires": 4_102_444_800.0, "size": 6, "httpOnly": true, "secure": true,
                "session": false, "sameSite": "Lax", "priority": "Medium"
            },
            {
                "name": "theme", "value": "dark", "domain": "www.example.test", "path": "/",
                "expires": -1, "size": 9, "httpOnly": false, "secure": false,
                "session": true, "priority": "Medium"
            }
        ])
    }

    /// A page at `https://www.example.test/home` that holds the two cookies, whichever way it
    /// is asked for them.
    fn page_with_cookies() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/cookie") => Reply::Value(webdriver_cookies()),
                ("GET", "/url") => Reply::Value(json!("https://www.example.test/home")),
                // `document.readyState`, which loading cookies waits for.
                ("POST", "/execute/sync") => Reply::Value(json!("complete")),
                ("POST", "/goog/cdp/execute") if request.body["cmd"] == "Network.getCookies" => {
                    Reply::Value(json!({ "cookies": devtools_cookies() }))
                }
                ("POST", "/goog/cdp/execute") => Reply::Value(json!({})),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// The cookies the driver was asked to add, oldest first.
    fn added(driver: &MockWebDriver) -> Vec<Value> {
        driver
            .requests("/cookie")
            .into_iter()
            .filter(|request| request.method == "POST")
            .map(|request| request.body["cookie"].clone())
            .collect()
    }

    #[tokio::test]
    async fn a_cookie_that_is_not_there_is_not_an_error() {
        let sb = page_with_sid().base_case().await;
        let found = sb.cookie("missing")
            .await
            .expect("a missing cookie is not an error");
        assert!(found.is_none(), "{found:?}");
    }

    #[tokio::test]
    async fn any_other_driver_error_is_still_an_error() {
        let sb = page_with_sid().base_case().await;
        let error = sb.cookie("broken").await.expect_err("cookie should fail");
        assert!(matches!(error.kind(), ErrorKind::WebDriver(_)), "{error:?}");
    }

    #[tokio::test]
    async fn a_cookie_that_is_there_comes_back_field_by_field() {
        let sb = page_with_sid().base_case().await;
        assert_eq!(sb.cookie("sid").await.expect("cookie should succeed"), Some(sid()));
    }

    #[tokio::test]
    async fn the_cookies_of_a_plain_webdriver_session_are_ours() {
        let driver = page_with_cookies();
        let sb = driver.base_case().await;
        assert_eq!(sb.cookies().await.expect("read cookies"), [sid(), theme()]);
        assert!(
            driver.requests("/goog/cdp/execute").is_empty(),
            "no DevTools in this mode"
        );
    }

    #[tokio::test]
    async fn the_cookies_of_a_devtools_session_are_ours_too() {
        let driver = page_with_cookies();
        let sb = driver.cdp_base_case().await;
        assert_eq!(sb.cookies().await.expect("read cookies"), [sid(), theme()]);
        assert!(
            driver.requests("/cookie").is_empty(),
            "not asked through WebDriver"
        );
        assert!(
            driver
                .requests("/goog/cdp/execute")
                .iter()
                .any(|request| request.body["cmd"] == "Network.getCookies"),
            "asked through DevTools"
        );
    }

    #[tokio::test]
    async fn both_paths_give_equal_cookies_for_the_same_cookies() {
        let over_webdriver = page_with_cookies()
            .base_case()
            .await.cookies()
            .await
            .expect("read cookies");
        let over_devtools = page_with_cookies()
            .cdp_base_case()
            .await.cookies()
            .await
            .expect("read cookies");
        assert_eq!(over_webdriver, over_devtools);
        // A session cookie has no expiry on both: DevTools says `-1`, WebDriver says nothing.
        assert_eq!(over_webdriver[1].expires, None);
        assert_eq!(over_devtools[1].expires, None);
    }

    #[tokio::test]
    async fn cookies_that_were_read_go_back_in_as_they_are() {
        let driver = page_with_cookies();
        let sb = driver.base_case().await;
        for cookie in sb.cookies().await.expect("read cookies") {
            sb.add_cookie(&cookie)
                .expiry(CookieExpiry::Saved)
                .await
                .expect("expiry should succeed");
        }
        let expected = webdriver_cookies().as_array().expect("JSON value should be an array").clone();
        assert_eq!(added(&driver), expected);
    }

    #[tokio::test]
    async fn a_file_saved_by_python_loads() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/cookies/python_saved_cookies.txt");
        let driver = page_with_cookies();
        let sb = driver.base_case().await;

        sb.load_cookies_from_path(&file, CookieExpiry::Saved)
            .await
            .expect("load cookies from path should succeed");

        let sent = added(&driver);
        assert_eq!(sent.len(), 3, "{sent:?}");
        // The cookie of another domain takes the page's; the rest is as Python saved it.
        assert_eq!(sent[0]["name"], "sid");
        assert_eq!(sent[0]["domain"], "www.example.test");
        assert_eq!(sent[0]["httpOnly"], true);
        assert_eq!(sent[0]["expiry"], 4_102_444_800_i64);
        assert_eq!(sent[0]["sameSite"], "Lax");
        // No expiry and no policy in the file, none sent; the flags are as saved.
        assert_eq!(sent[1]["name"], "theme");
        assert_eq!(sent[1]["secure"], true);
        assert!(sent[1].get("expiry").is_none(), "{:?}", sent[1]);
        assert!(sent[1].get("sameSite").is_none(), "{:?}", sent[1]);
        assert_eq!(sent[2]["path"], "/docs");
        assert_eq!(sent[2]["expiry"], 1_893_456_000_i64);
        assert_eq!(sent[2]["sameSite"], "None");
    }

    #[tokio::test]
    async fn the_cookies_are_saved_in_the_format_python_reads() {
        // The file holds the driver's own cookie objects, which Python's `load_cookies`
        // takes as they are; it also reads back as our cookies.
        let driver = page_with_cookies();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");
        let file = dir.path().join("cookies.txt");

        sb.save_cookies_to_path(&file).await.expect("save cookies to path should succeed");

        let text = std::fs::read_to_string(&file).expect("read file to string");
        let written: Value = serde_json::from_str(&text).expect("parse JSON string");
        assert_eq!(written, webdriver_cookies(), "{text}");
        let saved: Vec<Cookie> = serde_json::from_str(&text).expect("parse JSON string");
        assert_eq!(saved, [sid(), theme()]);
    }

    #[tokio::test]
    async fn add_cookies_sends_each_pair_with_the_defaults_of_the_standard() {
        let driver = page_with_cookies();
        let mut sb = driver.base_case().await;
        let pairs = std::collections::HashMap::from([
            ("sid".to_owned(), "abc".to_owned()),
            ("theme".to_owned(), "dark".to_owned()),
        ]);

        sb.add_cookies(&pairs).await.expect("add cookies should succeed");

        let mut sent = added(&driver);
        sent.sort_by_key(|cookie| cookie["name"].as_str().unwrap_or_default().to_owned());
        // The path, `secure` and `httpOnly` are what WebDriver takes when a cookie names none.
        // There is no domain (the page's is used) and no expiry (it lasts for the session).
        assert_eq!(
            sent,
            [
                json!({
                    "name": "sid", "value": "abc", "path": "/", "secure": false, "httpOnly": false
                }),
                json!({
                    "name": "theme", "value": "dark", "path": "/", "secure": false,
                    "httpOnly": false
                }),
            ]
        );
    }

    #[tokio::test]
    async fn a_devtools_answer_with_no_list_of_cookies_is_an_error_not_no_cookies() {
        // Chromedriver says "DevTools didn't return cookies" for such an answer; an empty list
        // would read as a page without cookies.
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/url") => Reply::Value(json!("https://www.example.test/home")),
                ("POST", "/goog/cdp/execute") => Reply::Value(json!({})),
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.cdp_base_case().await;

        let error = sb.cookies().await.expect_err("cookies should fail");

        assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
    }

    #[tokio::test]
    async fn a_devtools_session_asks_for_the_cookies_of_the_current_url_only() {
        let driver = page_with_cookies();
        let sb = driver.cdp_base_case().await;

        sb.cookies().await.expect("read cookies");

        let asked: Vec<Value> = driver
            .requests("/goog/cdp/execute")
            .into_iter()
            .filter(|request| request.body["cmd"] == "Network.getCookies")
            .map(|request| request.body["params"].clone())
            .collect();
        // Without `urls` the protocol answers the cookies of the page and of every frame in
        // it, which WebDriver does not: chromedriver asks for the current URL.
        assert_eq!(asked, [json!({ "urls": ["https://www.example.test/home"] })]);
    }

    #[tokio::test]
    async fn directory_scoped_cookie_helpers_round_trip_without_reading_cwd() {
        let driver = page_with_cookies();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");

        let saved_path = sb.save_cookies_in(dir.path(), "session").await.expect("save cookies in should succeed");
        assert_eq!(
            saved_path,
            dir.path().join("saved_cookies").join("session.txt")
        );
        assert!(saved_path.is_file());

        let parsed = sb.saved_cookies_in(dir.path(), "session.txt").expect("saved cookies in should succeed");
        assert_eq!(parsed, webdriver_cookies());

        sb.load_cookies_in(dir.path(), "session", CookieExpiry::Saved)
            .await
            .expect("load cookies in should succeed");
        let sent = added(&driver);
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[0]["name"], "sid");
        assert_eq!(sent[1]["name"], "theme");

        sb.delete_saved_cookies_in(dir.path(), "session")
            .await
            .expect("delete saved cookies in should succeed");
        assert!(!saved_path.exists());
        // Deleting a missing file is a no-op.
        sb.delete_saved_cookies_in(dir.path(), "session")
            .await
            .expect("delete saved cookies in should succeed");
    }

    #[tokio::test]
    async fn directory_scoped_cookie_helpers_reject_invalid_names() {
        let driver = page_with_cookies();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");

        for bad in ["", ".", "..", "dir/"] {
            assert!(
                matches!(
                    sb.save_cookies_in(dir.path(), bad)
                        .await
                        .map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "save_cookies_in({bad:?})"
            );
            assert!(
                matches!(
                    sb.saved_cookies_in(dir.path(), bad)
                        .map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "saved_cookies_in({bad:?})"
            );
            assert!(
                matches!(
                    sb.load_cookies_in(dir.path(), bad, CookieExpiry::Session)
                        .await
                        .map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "load_cookies_in({bad:?})"
            );
            assert!(
                matches!(
                    sb.delete_saved_cookies_in(dir.path(), bad)
                        .await
                        .map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "delete_saved_cookies_in({bad:?})"
            );
        }
    }
}

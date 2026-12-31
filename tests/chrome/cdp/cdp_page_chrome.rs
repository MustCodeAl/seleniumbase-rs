//! The `BaseCase::cdp_*` helpers (`api::cdp_page::CdpPage`) against a real
//! Chrome driven through chromedriver.
//!
//! The scripts these helpers send are checked here, where a JavaScript engine
//! runs them: a click on an element below the fold, the errors for what is not
//! there, and the dropdown selection. The test needs Chrome and chromedriver,
//! so it is ignored by default. Run it with:
//!
//! ```text
//! cargo test --test chrome cdp_page_chrome -- --ignored
//! ```

use seleniumbase_rs::{BaseCase, BrowserConfig, DriverMode, ErrorKind, SeleniumBaseError};

/// The `%` and `#` characters a data URL cannot hold are left out of it.
const PAGE: &str = "data:text/html,<html><head><title>CDP page</title></head>\
    <body style=\"height:3000px\">\
    <select id=planet><option value=earth>Earth</option><option value=mars>Mars</option></select>\
    <a id=link href=\"/x\">Link</a>\
    <input id=name value=Ada><textarea id=bio>Typed</textarea>\
    <div id=out>waiting</div>\
    <button id=low style=\"margin-top:2000px\" \
    onclick=\"document.getElementById('out').textContent='clicked'\">Low</button>\
    </body></html>";

#[tokio::test]
#[ignore = "requires a local Chrome and chromedriver"]
#[serial_test::serial(chrome)]
async fn the_cdp_helpers_click_read_select_and_report_what_is_missing() {
    let mut config = BrowserConfig::builder()
        .headless(true)
        .mode(DriverMode::Cdp)
        .build()
        .expect("a valid config");
    config.session.auto_start_driver = true;
    let mut sb = BaseCase::new(config).await.expect("Chrome starts");
    sb.open(PAGE).await.expect("open file or resource");

    // The button is far below the fold: the click scrolls to it first.
    sb.cdp_click("#low")
        .await
        .expect("cdp click should succeed");
    assert_eq!(
        sb.cdp_get_text("#out")
            .await
            .expect("cdp get text should succeed"),
        "clicked"
    );

    // Reads.
    // A field's text is its value, as Python's `sb.cdp.get_text` gives it.
    assert_eq!(
        sb.cdp_get_text("#name")
            .await
            .expect("cdp get text should succeed"),
        "Ada"
    );
    assert_eq!(
        sb.cdp_get_text("#bio")
            .await
            .expect("cdp get text should succeed"),
        "Typed"
    );
    assert_eq!(
        sb.cdp_get_attribute("#planet", "id")
            .await
            .expect("cdp get attribute should succeed"),
        Some("planet".to_owned())
    );
    assert_eq!(
        sb.cdp_get_attribute("#link", "download")
            .await
            .expect("cdp get attribute should succeed"),
        None
    );
    assert!(matches!(
        sb.cdp_get_text("#nope")
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::ElementNotFound { .. })
    ));
    assert!(matches!(
        sb.cdp_get_attribute("#nope", "id")
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::ElementNotFound { .. })
    ));
    assert_eq!(
        sb.cdp_get_property("#planet", "value")
            .await
            .expect("cdp get property should succeed"),
        Some("earth".to_owned())
    );

    // Dropdowns: a value that is there, one that is not, and no dropdown.
    sb.cdp_select_option_by_value("#planet", "mars")
        .await
        .expect("cdp select option by value should succeed");
    assert_eq!(
        sb.cdp_get_property("#planet", "value")
            .await
            .expect("cdp get property should succeed"),
        Some("mars".to_owned())
    );
    assert!(matches!(
        sb.cdp_select_option_by_value("#planet", "venus")
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::InvalidSelector(_))
    ));
    assert_eq!(
        sb.cdp_get_property("#planet", "value")
            .await
            .expect("cdp get property should succeed"),
        Some("mars".to_owned()),
        "a value the dropdown lacks must not change it"
    );
    assert!(matches!(
        sb.cdp_select_option_by_value("#nodropdown", "earth")
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::ElementNotFound { .. })
    ));
    sb.cdp_select_option_by_text("#planet", "Earth")
        .await
        .expect("cdp select option by text should succeed");
    sb.cdp_select_option_by_index("#planet", 1)
        .await
        .expect("cdp select option by index should succeed");
    assert!(matches!(
        sb.cdp_select_option_by_index("#planet", 9)
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::InvalidSelector(_))
    ));

    // Scripts: a value comes back, a final `return` is dropped, a throw is an error.
    assert_eq!(
        sb.cdp_evaluate("1 + 1")
            .await
            .expect("cdp evaluate should succeed"),
        2
    );
    assert_eq!(
        sb.cdp_evaluate("const a = 20;\nreturn a + 1")
            .await
            .expect("cdp evaluate should succeed"),
        21
    );
    assert!(
        matches!(sb.cdp_evaluate("throw new Error('boom')").await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::CdpDriver(message)) if message.contains("boom"))
    );

    sb.quit().await.expect("quit session");
}

#[tokio::test]
#[ignore = "requires a local Chrome and chromedriver"]
#[serial_test::serial(chrome)]
async fn cdp_click_hits_the_button_on_a_page_scrolled_down() {
    let mut config = BrowserConfig::builder()
        .headless(true)
        .mode(DriverMode::Cdp)
        .build()
        .expect("a valid config");
    config.session.auto_start_driver = true;
    let mut sb = BaseCase::new(config).await.expect("Chrome starts");
    sb.open(PAGE).await.expect("open file or resource");

    // The button is 2000 px down. With the page scrolled to it, its place in
    // the document (WebDriver's rectangle) is 1900 px below its place in the
    // viewport, which is where the click must go.
    sb.execute_script("window.scrollTo(0, 1900);")
        .await
        .expect("execute script");
    sb.cdp_click("#low")
        .await
        .expect("cdp click should succeed");
    assert_eq!(
        sb.cdp_get_text("#out")
            .await
            .expect("cdp get text should succeed"),
        "clicked"
    );

    sb.quit().await.expect("quit session");
}

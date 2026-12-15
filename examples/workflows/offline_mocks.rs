//! Offline mock testing with `Browser::new_mocked` and `MockBidiServer` (`test-util`).

use seleniumbase_rs::common::webdriver_mock::MockBidiServer;
use seleniumbase_rs::firefox_bidi::FirefoxBidiBrowser;
use seleniumbase_rs::json::json;
use seleniumbase_rs::sb_cdp::Browser;

#[seleniumbase_rs::tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    // Exercise the mocked Pure CDP browser without starting Chrome.
    let (browser, mock) = Browser::new_mocked();
    mock.reply(
        "Runtime.evaluate",
        json!({ "result": { "value": "mock-ok" } }),
    );
    let page = browser.default_page().await?;
    let val = page.evaluate("document.title").await?;
    println!("Mocked CDP evaluate: {val}");

    // Exercise the mocked WebDriver BiDi server and driverless Firefox client.
    let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
        "session.new" => Ok(json!({ "sessionId": "mock-bidi", "capabilities": {} })),
        "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "tab-1" }] })),
        "browsingContext.navigate" => Ok(json!({ "navigation": "nav-1" })),
        "session.end" => Ok(json!({})),
        _ => Ok(json!({})),
    })
    .await;
    let bidi = FirefoxBidiBrowser::connect(server.url()).await?;
    bidi.navigate("tab-1", "https://example.com").await?;
    bidi.close().await?;
    println!(
        "MockBidiServer recorded {} BiDi command(s).",
        server.commands().len()
    );
    Ok(())
}

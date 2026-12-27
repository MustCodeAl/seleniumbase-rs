use super::super::{ScriptImport, ScriptImportOptions, import_playwright, import_puppeteer};

fn pw_js(body: &str) -> ScriptImport {
    let source = format!(
        "import {{ test, expect }} from '@playwright/test';\n\
         test('t', async ({{ page }}) => {{\n{body}\n}});\n"
    );
    import_playwright(&source, &ScriptImportOptions::default()).expect("imports")
}

fn pw_py(body: &str) -> ScriptImport {
    let mut source = String::from(
        "from playwright.sync_api import Page, expect\n\n\ndef test_t(page: Page) -> None:\n",
    );
    for line in body.lines() {
        source.push_str("    ");
        source.push_str(line);
        source.push('\n');
    }
    import_playwright(&source, &ScriptImportOptions::default()).expect("imports")
}

fn pptr(body: &str) -> ScriptImport {
    let source =
        format!("describe('t', () => {{\n  it('x', async () => {{\n{body}\n  }});\n}});\n");
    import_puppeteer(&source, &ScriptImportOptions::default()).expect("imports")
}

#[track_caller]
fn assert_lines_and_parses(import: &ScriptImport, expected_lines: &[&str]) {
    assert!(
        import.is_complete(),
        "{:?}\n{}",
        import.diagnostics,
        import.rust
    );
    for expected in expected_lines {
        assert!(
            import.rust.lines().any(|line| line.trim() == *expected),
            "missing `{expected}` in:\n{}",
            import.rust
        );
    }
    syn::parse_file(&import.rust).unwrap_or_else(|err| panic!("{err}\n{}", import.rust));
}

#[test]
fn value_and_page_matcher_tables_cover_edge_cases() {
    let import = pptr(
        "const a = await page.locator('#a').getAttribute('data-x');\n\
         const t = await page.locator('#a').textContent();\n\
         const n = await page.locator('li').count();\n\
         expect(a).toBeNull();\n\
         expect(a).toBeDefined();\n\
         expect(a).toContain('sub');\n\
         expect(t).toHaveLength(4);\n\
         expect(t).toMatch(/^ok$/);\n\
         expect(n).toBeGreaterThanOrEqual(2);\n\
         expect(n).toBeLessThanOrEqual(5);\n\
         await expect(page).toSelect('#s', 'blue');\n\
         await expect(page).toUploadFile('#f', 'a.txt');\n\
         await expect(page).not.toMatchElement('#missing');",
    );
    assert!(import.is_complete(), "{:?}", import.diagnostics);
    for expected in [
        "assert!(a.is_none());",
        "assert!(!(a.is_none()));",
        "assert!(a.as_deref().unwrap_or_default().contains(\"sub\"));",
        "assert_eq!(t.chars().count(), 4);",
        "assert_eq!(t, \"ok\");",
        "assert!(n >= 2);",
        "assert!(n <= 5);",
        "support::select_option(&page.locator(\"#s\"), \"blue\").await?;",
        "support::set_input_files(&page.locator(\"#f\"), \"a.txt\").await?;",
        "page.locator(\"#missing\").expect().not().to_exist().await?;",
    ] {
        assert!(
            import.rust.lines().any(|line| line.trim() == expected),
            "missing `{expected}` in:\n{}",
            import.rust
        );
    }

    let refused = pptr("await expect(page).not.toClick('#btn');");
    assert!(!refused.is_complete());
    assert!(
        refused.diagnostics[0]
            .message
            .contains("`not.toClick()` is not converted"),
        "{:?}",
        refused.diagnostics
    );
}

#[test]
fn virtual_clock_translations_and_fallbacks() {
    let js = pw_js(
        "await page.clock.install();\n\
         await page.clock.install({ time: 1704067200000 });\n\
         await page.clock.install({ time: new Date('2024-01-01T00:00:00Z') });\n\
         await page.clock.setFixedTime('2024-01-01T01:00:00+01:00');\n\
         await page.clock.pauseAt(1704067200250);\n\
         await page.clock.pause();\n\
         await page.clock.fastForward(1500);\n\
         await page.clock.runFor('01:30');\n\
         await page.clock.fastForward('01:00:05');\n\
         await page.clock.resume();",
    );
    assert_lines_and_parses(
        &js,
        &[
            "use seleniumbase_rs::sb_cdp::Browser;",
            "page.clock().install(None).await?;",
            "page.clock().install(Some(1704067200000)).await?;",
            "page.clock().pause_at(1704067200000).await?;",
            "page.clock().pause_at(1704067200250).await?;",
            "page.clock().pause().await?;",
            "page.clock().fast_forward(std::time::Duration::from_millis(1500)).await?;",
            "page.clock().fast_forward(std::time::Duration::from_millis(90000)).await?;",
            "page.clock().fast_forward(std::time::Duration::from_millis(3605000)).await?;",
            "page.clock().resume().await?;",
        ],
    );

    let py = pw_py(
        "page.clock.install(time=\"2024-01-01\")\n\
         page.clock.set_fixed_time(1704067200000)\n\
         page.clock.fast_forward(ticks=250)\n\
         page.clock.pause_at(time=\"2024-01-01T00:00:00.25Z\")\n\
         page.clock.run_for(\"00:05\")\n\
         page.clock.resume()",
    );
    assert_lines_and_parses(
        &py,
        &[
            "page.clock().install(Some(1704067200000)).await?;",
            "page.clock().pause_at(1704067200000).await?;",
            "page.clock().fast_forward(std::time::Duration::from_millis(250)).await?;",
            "page.clock().pause_at(1704067200250).await?;",
            "page.clock().fast_forward(std::time::Duration::from_millis(5000)).await?;",
            "page.clock().resume().await?;",
        ],
    );

    for (snippet, expected_err) in [
        (
            "await page.clock.setSystemTime(1704067200000);",
            "`clock.setSystemTime()` is not converted",
        ),
        (
            "await page.clock.pauseAt('2024-01-01T12:00:00');",
            "not a supported UTC/offset ISO-8601 date",
        ),
        (
            "await page.clock.fastForward(-100);",
            "not a whole non-negative number of milliseconds",
        ),
        (
            "await page.clock.resume(100);",
            "`clock.resume()` with arguments is not converted",
        ),
    ] {
        let refused = pw_js(snippet);
        assert!(!refused.is_complete(), "{snippet}");
        assert!(
            refused.diagnostics[0].message.contains(expected_err),
            "{snippet}: {:?}",
            refused.diagnostics
        );
    }
}

#[test]
fn script_and_style_injection_translations_and_fallbacks() {
    let js = pw_js(
        "await page.addInitScript('window.ready = true;');\n\
         await page.addInitScript(() => { window.boot = 1; });\n\
         await page.addInitScript({ path: 'init.js' });\n\
         await page.addScriptTag({ url: 'https://cdn.test/app.js' });\n\
         await page.addScriptTag({ content: 'window.x = 2;' });\n\
         await page.addScriptTag({ path: 'bundle.js' });\n\
         const cssUrl = await page.locator('#link').textContent();\n\
         await page.addStyleTag({ url: cssUrl });\n\
         await page.addStyleTag({ content: 'body { color: red; }' });\n\
         await page.addStyleTag({ path: 'theme.css' });",
    );
    assert_lines_and_parses(
        &js,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, TagSource};",
            "page.add_init_script(\"window.ready = true;\").await?;",
            "page.add_init_script(\"(() => { window.boot = 1; })()\").await?;",
            "page.add_init_script(std::fs::read_to_string(\"init.js\")?).await?;",
            "page.add_script_tag(TagSource::url(\"https://cdn.test/app.js\")).await?;",
            "page.add_script_tag(TagSource::content(\"window.x = 2;\")).await?;",
            "page.add_script_tag(TagSource::content(std::fs::read_to_string(\"bundle.js\")?)).await?;",
            "page.add_style_tag(TagSource::url(css_url.as_str())).await?;",
            "page.add_style_tag(TagSource::content(\"body { color: red; }\")).await?;",
            "page.add_style_tag(TagSource::content(std::fs::read_to_string(\"theme.css\")?)).await?;",
        ],
    );

    let pup = pptr("await page.evaluateOnNewDocument('window.pptr = true;');");
    assert_lines_and_parses(
        &pup,
        &[
            "use seleniumbase_rs::sb_cdp::Browser;",
            "page.add_init_script(\"window.pptr = true;\").await?;",
        ],
    );

    for (snippet, expected_err) in [
        (
            "await page.addScriptTag({ url: 'a.js', content: 'x' });",
            "more than one source option",
        ),
        (
            "await page.addStyleTag({ type: 'text/css', content: 'body{}' });",
            "the `type` option of `addStyleTag()` is not converted",
        ),
        (
            "await page.addInitScript((x) => x, 1);",
            "`addInitScript()` with arguments is not converted",
        ),
    ] {
        let refused = pw_js(snippet);
        assert!(!refused.is_complete(), "{snippet}");
        assert!(
            refused.diagnostics[0].message.contains(expected_err),
            "{snippet}: {:?}",
            refused.diagnostics
        );
    }
}

#[test]
fn mouse_primitives_track_position_and_emit_button_and_wheel() {
    let js = pw_js(
        "await page.mouse.down();\n\
         await page.mouse.move(10, 20);\n\
         await page.mouse.down({ button: 'right' });\n\
         await page.mouse.move(50, 60);\n\
         await page.mouse.up({ button: 'right' });\n\
         await page.mouse.wheel(0, 120);\n\
         await page.mouse.click(15, 25);\n\
         await page.mouse.down({ button: 'middle' });\n\
         await page.mouse.up({ button: 'middle' });",
    );
    assert_lines_and_parses(
        &js,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, Button, Point};",
            "page.mouse().down(Point::new(0.0, 0.0), Button::Left).await?;",
            "page.mouse().move_to(Point::new(10.0, 20.0)).await?;",
            "page.mouse().down(Point::new(10.0, 20.0), Button::Right).await?;",
            "page.mouse().move_to(Point::new(50.0, 60.0)).await?;",
            "page.mouse().up(Point::new(50.0, 60.0), Button::Right).await?;",
            "page.mouse().wheel(Point::new(50.0, 60.0), 0.0, 120.0).await?;",
            "page.mouse().click(Point::new(15.0, 25.0)).await?;",
            "page.mouse().down(Point::new(15.0, 25.0), Button::Middle).await?;",
            "page.mouse().up(Point::new(15.0, 25.0), Button::Middle).await?;",
        ],
    );

    let pup = pptr("await page.mouse.move(30, 40);\nawait page.mouse.wheel({ deltaY: -80 });");
    assert_lines_and_parses(
        &pup,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, Point};",
            "page.mouse().move_to(Point::new(30.0, 40.0)).await?;",
            "page.mouse().wheel(Point::new(30.0, 40.0), 0.0, -80.0).await?;",
        ],
    );

    for (snippet, expected_err) in [
        (
            "await page.mouse.down({ button: 'back' });",
            "the mouse button \"back\" is not converted",
        ),
        (
            "await page.mouse.down({ clickCount: 2 });",
            "mouse button count",
        ),
        (
            "await page.mouse.wheel({});",
            "`mouse.wheel()` without deltas is not converted",
        ),
    ] {
        let refused = pw_js(snippet);
        assert!(!refused.is_complete(), "{snippet}");
        assert!(
            refused.diagnostics[0].message.contains(expected_err),
            "{snippet}: {:?}",
            refused.diagnostics
        );
    }
}

#[test]
fn emulation_and_viewport_translations_and_fallbacks() {
    let js = pw_js(
        "await page.setViewportSize({ width: 1280, height: 720 });\n\
         await page.setViewportSize({ width: 390, height: 844, deviceScaleFactor: 3, isMobile: true, hasTouch: true });\n\
         await page.emulateMedia({ colorScheme: 'dark' });\n\
         await page.emulateMedia({ colorScheme: 'light' });\n\
         await page.emulateMedia({ colorScheme: null });",
    );
    assert_lines_and_parses(
        &js,
        &[
            "use seleniumbase_rs::browser::options::DeviceMetrics;",
            "use seleniumbase_rs::sb_cdp::{Browser, ColorScheme};",
            "page.window().set_bounds(0, 0, 1280, 720).await?;",
            "page.emulation().device_metrics(DeviceMetrics::new(390, 844, 3.0), true).await?;",
            "page.emulation().touch(true).await?;",
            "page.emulation().color_scheme(ColorScheme::Dark).await?;",
            "page.emulation().color_scheme(ColorScheme::Light).await?;",
            "page.emulation().color_scheme(ColorScheme::NoPreference).await?;",
        ],
    );

    let pup = pptr(
        "await page.setViewport({ width: 800, height: 600, deviceScaleFactor: 2 });\n\
         await page.emulateMediaFeatures([{ name: 'prefers-color-scheme', value: 'dark' }]);\n\
         await page.emulateTimezone('America/New_York');\n\
         await page.setOfflineMode(true);\n\
         await page.setGeolocation({ latitude: 37.7749, longitude: -122.4194, accuracy: 10 });",
    );
    assert_lines_and_parses(
        &pup,
        &[
            "use seleniumbase_rs::browser::options::DeviceMetrics;",
            "use seleniumbase_rs::sb_cdp::{Browser, ColorScheme};",
            "page.emulation().device_metrics(DeviceMetrics::new(800, 600, 2.0), false).await?;",
            "page.emulation().color_scheme(ColorScheme::Dark).await?;",
            "page.emulation().timezone(\"America/New_York\").await?;",
            "page.emulation().offline(true).await?;",
            "page.emulation().geolocation(37.7749, -122.4194, 10.0).await?;",
        ],
    );

    for (snippet, expected_err) in [
        (
            "await page.emulateMedia({ forcedColors: 'active' });",
            "the `forcedColors` option of `emulateMedia()` is not converted",
        ),
        (
            "await page.emulateMedia({ colorScheme: 'sepia' });",
            "the colorScheme \"sepia\"",
        ),
        (
            "await page.setViewportSize({ width: 800, height: 600, isLandscape: true });",
            "the `isLandscape` option of `setViewportSize()` is not converted",
        ),
        (
            "await page.setViewportSize({ width: 800, height: 600, deviceScaleFactor: 0 });",
            "must be positive",
        ),
    ] {
        let refused = pw_js(snippet);
        assert!(!refused.is_complete(), "{snippet}");
        assert!(
            refused.diagnostics[0].message.contains(expected_err),
            "{snippet}: {:?}",
            refused.diagnostics
        );
    }
}

#[test]
fn har_replay_translations_and_fallbacks() {
    let basic = pw_js("await page.routeFromHAR('fixtures/api.har');");
    assert_lines_and_parses(
        &basic,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, HarReplayOptions};",
            "let _har_replay = page.replay_har_file(\"fixtures/api.har\", HarReplayOptions::new()).await?;",
        ],
    );
    assert!(
        !basic.rust.contains("HarUnmatchedPolicy"),
        "unexpected HarUnmatchedPolicy import in:\n{}",
        basic.rust
    );

    let full = pw_js(
        "await page.routeFromHAR('fixtures/api.har', { url: '**/api/**', notFound: 'abort' });\n\
         await page.routeFromHAR('fixtures/api.har', { notFound: 'fallback', update: false });",
    );
    assert_lines_and_parses(
        &full,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, HarReplayOptions, HarUnmatchedPolicy};",
            "let _har_replay = page.replay_har_file(\"fixtures/api.har\", HarReplayOptions::new().url_filter(\"**/api/**\").unmatched(HarUnmatchedPolicy::Abort)).await?;",
            "let _har_replay = page.replay_har_file(\"fixtures/api.har\", HarReplayOptions::new().unmatched(HarUnmatchedPolicy::Fallback)).await?;",
        ],
    );

    let py = pw_py("page.route_from_har(\"api.har\", url=\"**/api/**\", not_found=\"abort\")");
    assert_lines_and_parses(
        &py,
        &[
            "use seleniumbase_rs::sb_cdp::{Browser, HarReplayOptions, HarUnmatchedPolicy};",
            "let _har_replay = page.replay_har_file(\"api.har\", HarReplayOptions::new().url_filter(\"**/api/**\").unmatched(HarUnmatchedPolicy::Abort)).await?;",
        ],
    );

    for (snippet, expected_err) in [
        (
            "await page.routeFromHAR('api.har', { update: true });",
            "HAR recording",
        ),
        (
            "await page.routeFromHAR('api.har', { url: /api/ });",
            "regular expression",
        ),
        (
            "await page.routeFromHAR('api.har', { notFound: 'retry' });",
            "notFound",
        ),
    ] {
        let refused = pw_js(snippet);
        assert!(!refused.is_complete(), "{snippet}");
        assert!(
            refused.diagnostics[0].message.contains(expected_err),
            "{snippet}: {:?}",
            refused.diagnostics
        );
    }
}

#[test]
fn locator_methods_and_assertions_emit_valid_sb_cdp_or_support_calls() {
    let js = pw_js(
        "const val = await page.locator('#name').inputValue();\n\
         expect(val).toBe('alice');\n\
         await page.locator('#upload').setInputFiles('doc.txt');\n\
         await expect(page.locator('#name')).toHaveValue('alice');\n\
         await expect(page.locator('#go')).toBeEnabled();\n\
         await expect(page.locator('#off')).toBeDisabled();\n\
         await expect(page.locator('#agree')).toBeChecked();",
    );
    assert_lines_and_parses(
        &js,
        &[
            "let val = support::field_value(&page.locator(\"#name\")).await?;",
            "assert_eq!(val, \"alice\");",
            "support::set_input_files(&page.locator(\"#upload\"), \"doc.txt\").await?;",
            "support::expect_field_value(&page.locator(\"#name\"), \"alice\", false).await?;",
            "support::expect_enabled(&page.locator(\"#go\"), true).await?;",
            "support::expect_enabled(&page.locator(\"#off\"), false).await?;",
            "page.locator(\"#agree\").expect().to_be_checked().await?;",
        ],
    );
}

#[test]
fn screenshot_pdf_headers_media_and_network_waits() {
    let media = pw_js(
        "await page.emulateMedia({ media: 'print', reducedMotion: 'reduce' });\n\
         await page.screenshot({ fullPage: true, path: 'full.png' });\n\
         await page.screenshot({ type: 'jpeg', quality: 80, omitBackground: true, clip: { x: 1, y: 2, width: 100, height: 50 }, path: 'clip.jpg' });\n\
         await page.pdf({ path: 'out.pdf', landscape: true, printBackground: false, scale: 0.8, format: 'A4', margin: { top: '1in', left: '0.5in' }, pageRanges: '1-3', headerTemplate: '<b>H</b>', footerTemplate: '<i>F</i>' });\n\
         await page.setExtraHTTPHeaders({ 'X-Test': 'yes' });\n\
         await page.waitForLoadState('domcontentloaded');\n\
         const res = await page.waitForResponse(r => r.url().includes('/api') && r.status() === 200);\n\
         const req = await page.waitForRequest('**/submit');\n\
         expect(res.ok).toBeTruthy();\n\
         expect(req.method).toBe('POST');",
    );
    assert_lines_and_parses(
        &media,
        &[
            "page.emulation().media(&MediaOptions::new().media(MediaType::Print).reduced_motion(ReducedMotion::Reduce)).await?;",
            "std::fs::write(\"full.png\", page.full_page_screenshot().await?)?;",
            "std::fs::write(\"clip.jpg\", page.screenshot_with(&ScreenshotOptions::new().format(ImageFormat::Jpeg).quality(80).clip(Rect { x: 1.0, y: 2.0, width: 100.0, height: 50.0 }).omit_background()).await?)?;",
            "std::fs::write(\"out.pdf\", page.pdf_with(&PdfOptions::new().landscape().omit_background().scale(0.8).paper_width(8.27).paper_height(11.7).margin_top(1.0).margin_left(0.5).page_ranges(\"1-3\").header_template(\"<b>H</b>\").footer_template(\"<i>F</i>\")).await?)?;",
            "page.set_extra_http_headers([(\"X-Test\", \"yes\")]).await?;",
            "page.wait_for_load_state(LoadState::DomContentLoaded).await?;",
            "let res = page.wait_for_response(|res| res.url.contains(\"/api\") && res.status == 200).await?;",
            "let req = page.wait_for_request(|req| req.url.contains(\"/submit\")).await?;",
            "assert!((200..300).contains(&res.status));",
            "assert_eq!(req.method.clone(), \"POST\");",
        ],
    );
}

#[test]
fn context_options_test_use_routes_and_locators() {
    let source = "import { test, expect } from '@playwright/test';\n\
                  test.use({ viewport: { width: 800, height: 600 }, colorScheme: 'dark', extraHTTPHeaders: { Authorization: 'Bearer tok' } });\n\
                  test('runs', async ({ page }) => {\n\
                    await page.route('**/ads/**', r => r.abort());\n\
                    await page.route('**/ok', r => r.fulfill({ status: 201, contentType: 'application/json', body: '{}' }));\n\
                    const texts = await page.locator('li').allInnerTexts();\n\
                    const raw = await page.locator('li').allTextContents();\n\
                    const editable = await page.locator('#edit').isEditable();\n\
                    await expect(page.locator('#edit')).toBeEditable();\n\
                    expect(texts).toContain('One');\n\
                    expect(raw).toHaveLength(1);\n\
                    expect(editable).toBe(true);\n\
                  });";
    let import =
        super::super::import_playwright(source, &super::super::ScriptImportOptions::default())
            .expect("imports");
    assert_lines_and_parses(
        &import,
        &[
            "page.window().set_bounds(0, 0, 800, 600).await?;",
            "page.emulation().color_scheme(ColorScheme::Dark).await?;",
            "page.set_extra_http_headers([(\"Authorization\", \"Bearer tok\")]).await?;",
            "let _intercept = page.intercept(vec![Rule::block().url(\"**/ads/**\")]).await?;",
            "let _intercept = page.intercept(vec![Rule::fulfill(Response::new(201, \"{}\").header(\"content-type\", \"application/json\")).url(\"**/ok\")]).await?;",
            "let texts = page.locator(\"li\").all_texts().await?;",
            "let raw = page.locator(\"li\").all_text_contents().await?;",
            "let editable = page.locator(\"#edit\").is_editable().await?;",
            "assert!(page.locator(\"#edit\").is_editable().await?);",
            "assert!(texts.iter().any(|s| s == \"One\"));",
            "assert_eq!(raw.len(), 1);",
            "assert!(editable);",
        ],
    );

    let pup = pptr(
        "await page.setUserAgent('CustomUA', { platform: 'Linux' });\n\
         await page.emulateNetworkConditions({ offline: false, latency: 50, downloadThroughput: 50000, uploadThroughput: -1 });",
    );
    assert_lines_and_parses(
        &pup,
        &[
            "use seleniumbase_rs::browser::options::NetworkThrottle;",
            "page.emulation().user_agent(\"CustomUA\", Some(\"Linux\")).await?;",
            "page.emulation().network_throttle(&NetworkThrottle { offline: false, latency: std::time::Duration::from_millis(50), download: Some(50000), upload: None }).await?;",
        ],
    );
}

#[test]
fn media_type_reduced_motion_and_set_content() {
    let pup = pptr(
        "await page.emulateMediaType('print');\n\
         await page.emulateMediaType('screen');\n\
         await page.emulateMediaType(null);\n\
         await page.emulateMediaFeatures([{ name: 'prefers-reduced-motion', value: 'reduce' }]);\n\
         await page.emulateMediaFeatures([{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }]);",
    );
    assert_lines_and_parses(
        &pup,
        &[
            "page.emulation().media(&MediaOptions::new().media(MediaType::Print)).await?;",
            "page.emulation().media(&MediaOptions::new().media(MediaType::Screen)).await?;",
            "page.emulation().media(&MediaOptions::new()).await?;",
            "page.emulation().media(&MediaOptions::new().reduced_motion(ReducedMotion::Reduce)).await?;",
            "page.emulation().media(&MediaOptions::new().color_scheme(ColorScheme::Dark).reduced_motion(ReducedMotion::NoPreference)).await?;",
        ],
    );

    let html = pw_js(
        "await page.setContent('<h1>Hi</h1>');\n\
         await page.setContent('<p>x</p>', { waitUntil: 'load' });",
    );
    assert_lines_and_parses(
        &html,
        &[
            "use seleniumbase_rs::sb_cdp::{LaunchOptions, Page};",
            "support::set_content(&page, \"<h1>Hi</h1>\").await?;",
            "support::set_content(&page, \"<p>x</p>\").await?;",
            "pub async fn set_content(page: &Page, html: &str) -> Result<(), Box<dyn std::error::Error>> {",
        ],
    );
}

#[test]
fn locator_html_bounding_box_element_reads_and_class_empty_assertions() {
    let import = pw_js(
        "const locHtml = await page.locator('#box').innerHTML();\n\
         const pageHtml = await page.innerHTML('#box');\n\
         const rect = await page.locator('#box').boundingBox();\n\
         const evalHtml = await page.$eval('#box', el => el.innerHTML);\n\
         const disabled = await page.$eval('#btn', el => el.disabled);\n\
         const tag = await page.$eval('#box', el => el.tagName);\n\
         const href = await page.$eval('a', el => el.href);\n\
         const cls = await page.$eval('#box', el => el.className);\n\
         await expect(page.locator('#box')).toHaveClass('btn primary');\n\
         await expect(page.locator('#box')).toContainClass('active');\n\
         await expect(page.locator('#box')).not.toHaveClass('disabled');\n\
         await expect(page.locator('#empty')).toBeEmpty();\n\
         await expect(page.locator('#box')).not.toBeEmpty();\n\
         expect(locHtml).toContain('hi');\n\
         expect(pageHtml).toBe('<b>hi</b>');\n\
         expect(evalHtml).toBe('<b>hi</b>');\n\
         expect(disabled).toBe(true);\n\
         expect(tag).toBe('DIV');\n\
         expect(href).toBe('https://x.test');\n\
         expect(cls).toBe('btn');",
    );
    assert_lines_and_parses(
        &import,
        &[
            "let loc_html = page.locator(\"#box\").html().await?;",
            "let page_html = page.locator(\"#box\").html().await?;",
            "let _rect = page.locator(\"#box\").bounding_box().await?;",
            "let eval_html = page.locator(\"#box\").html().await?;",
            "let disabled = !page.locator(\"#btn\").is_enabled().await?;",
            "let tag = page.locator(\"#box\").info().await?.tag.to_ascii_uppercase();",
            "let href = page.locator(\"a\").attribute(\"href\").await?;",
            "let cls = page.locator(\"#box\").attribute(\"class\").await?;",
            "support::expect_class(&page.locator(\"#box\"), \"btn primary\", true, false).await?;",
            "support::expect_class(&page.locator(\"#box\"), \"active\", false, false).await?;",
            "support::expect_class(&page.locator(\"#box\"), \"disabled\", true, true).await?;",
            "page.locator(\"#empty\").expect().to_have_text(\"\").await?;",
            "page.locator(\"#box\").expect().not().to_have_text(\"\").await?;",
        ],
    );
}

#[test]
fn route_continue_json_fulfill_deferred_context_cookies_and_extended_keys() {
    let source = "import { test } from '@playwright/test';\n\
                  test('routes and context', async ({ browser }) => {\n\
                    const context = await browser.newContext();\n\
                    await context.addCookies([{ name: 'sid', value: '1', domain: 'x.test', sameSite: 'Lax' }]);\n\
                    await context.routeFromHAR('api.har', { url: '**/api/*', notFound: 'fallback' });\n\
                    const page = await context.newPage();\n\
                    await page.route('**/api/**', r => r.continue({ url: 'https://alt.test/', method: 'POST', postData: 'ok', headers: { 'X-Mod': '1' } }));\n\
                    await page.route('**/json', r => r.fulfill({ status: 200, json: { count: 2, ok: true } }));\n\
                    await page.keyboard.press('F5');\n\
                    await page.keyboard.press('Insert');\n\
                    await page.keyboard.press('NumpadEnter');\n\
                    await page.keyboard.press('Esc');\n\
                    await page.keyboard.press('Shift');\n\
                    await page.locator('#in').press('F2');\n\
                  });";
    let import = import_playwright(source, &ScriptImportOptions::default()).expect("imports");
    assert_lines_and_parses(
        &import,
        &[
            "page.cookies().set(&[Cookie::new(\"sid\", \"1\").domain(\"x.test\").same_site(SameSite::Lax)]).await?;",
            "let _har_replay = page.replay_har_file(\"api.har\", HarReplayOptions::new().url_filter(\"**/api/*\").unmatched(HarUnmatchedPolicy::Fallback)).await?;",
            "let _intercept = page.intercept(vec![Rule::modify().url(\"**/api/**\").redirect_to(\"https://alt.test/\").change_method(\"POST\").replace_body(\"ok\").set_header(\"X-Mod\", \"1\")]).await?;",
            "let _intercept = page.intercept(vec![Rule::fulfill(Response::new(200, \"{\\\"count\\\":2,\\\"ok\\\":true}\").header(\"content-type\", \"application/json\")).url(\"**/json\")]).await?;",
            "page.keyboard().press(Key::F5).await?;",
            "page.keyboard().press(Key::Insert).await?;",
            "page.keyboard().press(Key::Enter).await?;",
            "page.keyboard().press(Key::Escape).await?;",
            "page.keyboard().press(Key::Shift).await?;",
            "page.locator(\"#in\").press(Key::F2).await?;",
        ],
    );
}

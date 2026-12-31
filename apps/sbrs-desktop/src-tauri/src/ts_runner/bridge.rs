//! Lazily launched Pure CDP browser session backing the `sbrs` global API.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use seleniumbase_rs::Browser as BrowserKind;
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::script_events::{LogLevel, ScriptBrowserOptions, ScriptLogEvent};

const DEFAULT_WAIT_TIMEOUT_MS: u64 = 10_000;
const SCREENSHOT_DIR: &str = "latest_logs";

/// Callback invoked for each `console.*` or runtime log event emitted by a script.
pub(crate) type LogEmitter = Arc<dyn Fn(ScriptLogEvent) + Send + Sync>;

struct LazyBrowser {
    browser: Browser,
    page: Page,
}

/// Shared runtime bridge between QuickJS async callbacks and a lazily launched Pure CDP browser.
pub(crate) struct ScriptBridge {
    run_id: u64,
    options: ScriptBrowserOptions,
    cancel: CancellationToken,
    emit_log: LogEmitter,
    session: Mutex<Option<LazyBrowser>>,
}

impl ScriptBridge {
    /// Creates a new bridge with no browser launched yet.
    pub(crate) fn new(
        run_id: u64,
        options: ScriptBrowserOptions,
        cancel: CancellationToken,
        emit_log: LogEmitter,
    ) -> Self {
        Self {
            run_id,
            options,
            cancel,
            emit_log,
            session: Mutex::new(None),
        }
    }

    /// Emits a structured log line to the caller's callback.
    pub(crate) fn emit(&self, level: LogLevel, message: String) {
        (self.emit_log)(ScriptLogEvent {
            run_id: self.run_id,
            level,
            message,
        });
    }

    /// Closes the lazily launched browser if one was started during the script run.
    pub(crate) async fn shutdown(&self) {
        let active = {
            let mut guard = self.session.lock().await;
            guard.take()
        };
        if let Some(active) = active
            && let Err(err) = active.browser.close().await
        {
            self.emit(
                LogLevel::Warn,
                format!("browser close reported an error: {err}"),
            );
        }
    }

    /// Returns the active [`Page`], lazily launching Chromium on the first browser call.
    async fn ensure_page(&self) -> Result<Page, String> {
        self.check_cancelled()?;
        let mut guard = self.session.lock().await;
        if let Some(active) = guard.as_ref() {
            return Ok(active.page.clone());
        }

        let launch_options = build_launch_options(&self.options)?;
        let browser = Browser::launch(launch_options)
            .await
            .map_err(|err| format!("failed to launch browser: {err}"))?;
        let page = match browser.default_page().await {
            Ok(page) => page,
            Err(err) => {
                if let Err(close_err) = browser.close().await {
                    self.emit(
                        LogLevel::Warn,
                        format!("browser close after startup failure reported: {close_err}"),
                    );
                }
                return Err(format!("failed to open initial page: {err}"));
            }
        };

        let handle = page.clone();
        *guard = Some(LazyBrowser { browser, page });
        Ok(handle)
    }

    fn check_cancelled(&self) -> Result<(), String> {
        if self.cancel.is_cancelled() {
            Err("script cancelled".to_owned())
        } else {
            Ok(())
        }
    }

    pub(crate) async fn open(&self, url: &str) -> Result<(), String> {
        let page = self.ensure_page().await?;
        page.goto(url)
            .await
            .map_err(|err| format!("sbrs.open({url:?}) failed: {err}"))
    }

    pub(crate) async fn click(&self, selector: &str) -> Result<(), String> {
        let page = self.ensure_page().await?;
        page.locator(selector)
            .click()
            .await
            .map_err(|err| format!("sbrs.click({selector:?}) failed: {err}"))
    }

    pub(crate) async fn type_text(&self, selector: &str, text: &str) -> Result<(), String> {
        let page = self.ensure_page().await?;
        page.locator(selector)
            .type_text(text)
            .await
            .map_err(|err| format!("sbrs.type({selector:?}) failed: {err}"))
    }

    pub(crate) async fn wait_for(
        &self,
        selector: &str,
        timeout_ms: Option<u64>,
    ) -> Result<(), String> {
        let page = self.ensure_page().await?;
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_WAIT_TIMEOUT_MS));
        page.locator(selector)
            .with_timeout(timeout)
            .wait_for(State::Visible)
            .await
            .map_err(|err| format!("sbrs.waitFor({selector:?}) failed: {err}"))
    }

    pub(crate) async fn text(&self, selector: &str) -> Result<String, String> {
        let page = self.ensure_page().await?;
        page.locator(selector)
            .text()
            .await
            .map_err(|err| format!("sbrs.text({selector:?}) failed: {err}"))
    }

    pub(crate) async fn title(&self) -> Result<String, String> {
        let page = self.ensure_page().await?;
        page.title()
            .await
            .map_err(|err| format!("sbrs.title() failed: {err}"))
    }

    pub(crate) async fn url(&self) -> Result<String, String> {
        let page = self.ensure_page().await?;
        page.url()
            .await
            .map_err(|err| format!("sbrs.url() failed: {err}"))
    }

    pub(crate) async fn eval_in_page(&self, expression: &str) -> Result<serde_json::Value, String> {
        let page = self.ensure_page().await?;
        page.evaluate(expression)
            .await
            .map_err(|err| format!("sbrs.eval() failed: {err}"))
    }

    pub(crate) async fn screenshot(&self, filename: Option<&str>) -> Result<String, String> {
        let page = self.ensure_page().await?;
        let bytes = page
            .screenshot()
            .await
            .map_err(|err| format!("sbrs.screenshot() failed: {err}"))?;
        let path = resolve_screenshot_path(filename)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|err| format!("failed to create screenshot directory: {err}"))?;
        }
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|err| format!("failed to write screenshot {}: {err}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }

    pub(crate) async fn assert_text(
        &self,
        expected: &str,
        selector: Option<&str>,
    ) -> Result<(), String> {
        let page = self.ensure_page().await?;
        let target = selector.unwrap_or("body");
        let actual = page
            .locator(target)
            .text()
            .await
            .map_err(|err| format!("sbrs.assertText() failed reading {target:?}: {err}"))?;
        if actual.contains(expected) {
            Ok(())
        } else {
            Err(format!(
                "assertText failed: expected {target:?} to contain {expected:?}, got {actual:?}"
            ))
        }
    }

    pub(crate) async fn sleep(&self, ms: u64) -> Result<(), String> {
        self.check_cancelled()?;
        tokio::select! {
            () = self.cancel.cancelled() => Err("script cancelled".to_owned()),
            () = tokio::time::sleep(Duration::from_millis(ms)) => Ok(()),
        }
    }
}

fn build_launch_options(options: &ScriptBrowserOptions) -> Result<LaunchOptions, String> {
    let mut builder = LaunchOptions::builder().headless(options.headless);
    if let Some(browser_name) = options
        .browser
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        let kind: BrowserKind = browser_name
            .parse()
            .map_err(|err| format!("invalid browser {browser_name:?}: {err}"))?;
        builder = builder.browser(kind);
    }
    builder
        .build()
        .map_err(|err| format!("invalid browser launch options: {err}"))
}

fn resolve_screenshot_path(filename: Option<&str>) -> Result<PathBuf, String> {
    let base_dir = PathBuf::from(SCREENSHOT_DIR);
    let Some(raw) = filename.map(str::trim).filter(|name| !name.is_empty()) else {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        return Ok(base_dir.join(format!("script_{stamp}.png")));
    };

    // Keep screenshots confined inside `latest_logs/` so sandboxed scripts cannot write arbitrary paths.
    let candidate = PathBuf::from(raw);
    let leaf = candidate
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .ok_or_else(|| format!("invalid screenshot filename {raw:?}"))?;
    if raw.contains('/') || raw.contains('\\') || raw.contains("..") {
        return Err(format!(
            "screenshot filename {raw:?} must be a plain filename without path separators"
        ));
    }
    let with_ext = if leaf.ends_with(".png") {
        leaf.to_owned()
    } else {
        format!("{leaf}.png")
    };
    Ok(base_dir.join(with_ext))
}

//! Shared network-failure watchers and HAR capture helpers for `cdp` and WebDriver (`BaseCase`) sessions.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};
use tokio::sync::mpsc::Receiver;
use tokio::task::JoinHandle;

use super::failure::shorten;
use super::support::write_file;
use super::tool::{Output, ToolError};
use crate::browser::session::BidiNetworkEvent;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::{
    Browser, DevToolsEndpoint, Har, HarExportFormat, HarOptions, HarRecorder, Page,
};

/// The most failed requests a network watch keeps; older ones are dropped.
const MAX_FAILURES: usize = 200;

/// The most unfinished requests a network watch remembers the URL of.
const MAX_PENDING: usize = 2000;

/// Whether reading recorded failures drains the buffer or leaves entries intact.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum FailureDrain {
    Keep,
    Clear,
}

/// The failed requests of one tab, as its `Network` or `BiDi` events report them.
#[derive(Debug, Default)]
struct NetworkLog {
    /// URL and resource type of requests that have not finished yet.
    pending: HashMap<String, (String, String)>,
    failures: VecDeque<Value>,
    dropped: usize,
}

impl NetworkLog {
    fn note_cdp(&mut self, method: &str, params: &Value) {
        let id = params["requestId"].as_str().unwrap_or_default();
        match method {
            "Network.requestWillBeSent" => {
                if self.pending.len() >= MAX_PENDING {
                    self.pending.clear();
                }
                let url = params["request"]["url"].as_str().unwrap_or_default();
                let kind = params["type"].as_str().unwrap_or_default();
                self.pending
                    .insert(id.to_owned(), (url.to_owned(), kind.to_owned()));
            }
            "Network.responseReceived" => {
                let status = params["response"]["status"].as_u64().unwrap_or(0);
                if status >= 400 {
                    self.push(&json!({
                        "url": params["response"]["url"],
                        "status": status,
                        "status_text": params["response"]["statusText"],
                        "type": params["type"],
                    }));
                }
            }
            "Network.loadingFailed" => {
                let (url, kind) = self.pending.remove(id).unwrap_or_default();
                self.push(&json!({
                    "url": url,
                    "type": params["type"].as_str().unwrap_or(&kind),
                    "error": params["errorText"],
                    "blocked_reason": params["blockedReason"],
                    "canceled": params["canceled"],
                }));
            }
            "Network.loadingFinished" => {
                self.pending.remove(id);
            }
            _ => {}
        }
    }

    fn note_bidi(&mut self, event: &BidiNetworkEvent) {
        match event {
            BidiNetworkEvent::ResponseCompleted(ev) if ev.response.status >= 400 => {
                self.push(&json!({
                    "url": ev.response.url,
                    "status": ev.response.status,
                    "status_text": ev.response.status_text,
                    "method": ev.request.method,
                }));
            }
            BidiNetworkEvent::FetchError(ev) => {
                self.push(&json!({
                    "url": ev.request.url,
                    "method": ev.request.method,
                    "error": ev.error_text,
                }));
            }
            _ => {}
        }
    }

    fn push(&mut self, failure: &Value) {
        if self.failures.len() == MAX_FAILURES {
            self.failures.pop_front();
            self.dropped += 1;
        }
        self.failures.push_back(shorten(failure, 300));
    }
}

/// Records the failed requests of one tab or `BiDi` session until dropped.
#[derive(Debug)]
pub(crate) struct NetworkWatch {
    target_id: String,
    log: Arc<Mutex<NetworkLog>>,
    task: JoinHandle<()>,
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl NetworkWatch {
    /// Starts watching `Network.*` events on a Pure CDP `Page`.
    pub(crate) async fn start_cdp_page(page: &Page) -> Result<Self, SeleniumBaseError> {
        // Subscribe first so no event between the two calls is missed.
        let mut events = page.events();
        page.execute("Network.enable", json!({})).await?;
        let log = Arc::new(Mutex::new(NetworkLog::default()));
        let sink = Arc::clone(&log);
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.method.starts_with("Network.") {
                    crate::common::poison::locked(&sink).note_cdp(&event.method, &event.params);
                }
            }
        });
        Ok(Self {
            target_id: page.id().to_owned(),
            log,
            task,
        })
    }

    /// Starts watching `Network.*` events on an existing browser via `endpoint`.
    async fn start_cdp_endpoint(
        endpoint: &DevToolsEndpoint,
        current_url: Option<&str>,
    ) -> Result<Self, SeleniumBaseError> {
        let (browser, page) = connect_cdp_page(endpoint, current_url).await?;
        let mut events = page.events();
        page.execute("Network.enable", json!({})).await?;
        let target_id = page.id().to_owned();
        let log = Arc::new(Mutex::new(NetworkLog::default()));
        let sink = Arc::clone(&log);
        let task = tokio::spawn(async move {
            let _keep = (browser, page);
            while let Some(event) = events.next().await {
                if event.method.starts_with("Network.") {
                    crate::common::poison::locked(&sink).note_cdp(&event.method, &event.params);
                }
            }
        });
        Ok(Self {
            target_id,
            log,
            task,
        })
    }

    /// Starts watching network failures over a WebDriver `BiDi` stream.
    fn start_bidi(mut rx: Receiver<BidiNetworkEvent>) -> Self {
        let log = Arc::new(Mutex::new(NetworkLog::default()));
        let sink = Arc::clone(&log);
        let task = tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                crate::common::poison::locked(&sink).note_bidi(&event);
            }
        });
        Self {
            target_id: String::new(),
            log,
            task,
        }
    }

    pub(crate) fn matches_target(&self, id: &str) -> bool {
        self.target_id == id
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub(crate) fn failures(&self, drain: FailureDrain) -> (Vec<Value>, usize) {
        let mut log = crate::common::poison::locked(&self.log);
        let found = (log.failures.iter().cloned().collect(), log.dropped);
        if drain == FailureDrain::Clear {
            log.failures.clear();
            log.dropped = 0;
        }
        found
    }
}

enum CaseHar {
    Direct(HarRecorder),
    Attached {
        _browser: Browser,
        recorder: HarRecorder,
    },
}

#[derive(Default)]
struct CaseMonitors {
    network: Option<NetworkWatch>,
    har: Option<CaseHar>,
}

fn case_monitors() -> &'static Mutex<HashMap<usize, CaseMonitors>> {
    static REGISTRY: OnceLock<Mutex<HashMap<usize, CaseMonitors>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prune_finished(monitors: &mut HashMap<usize, CaseMonitors>) {
    monitors.retain(|_, entry| {
        if entry
            .network
            .as_ref()
            .is_some_and(NetworkWatch::is_finished)
        {
            entry.network = None;
        }
        entry.network.is_some() || entry.har.is_some()
    });
}

/// Transport source for starting a session-scoped network failure watch.
pub(crate) enum NetworkWatchSource {
    PureCdp(Page),
    Bidi(Receiver<BidiNetworkEvent>),
    DevTools {
        endpoint: DevToolsEndpoint,
        current_url: Option<String>,
    },
}

/// Transport source for starting a session-scoped HAR recording.
pub(crate) enum HarWatchSource {
    PureCdp(Page),
    DevTools {
        endpoint: DevToolsEndpoint,
        current_url: Option<String>,
    },
}

/// Connects a non-owning Pure CDP handle to a running Chromium WebDriver session.
async fn connect_cdp_page(
    endpoint: &DevToolsEndpoint,
    current_url: Option<&str>,
) -> Result<(Browser, Page), SeleniumBaseError> {
    let parsed = url::Url::parse(endpoint.http_url()).map_err(|error| {
        SeleniumBaseError::cdp_driver("invalid DevTools HTTP endpoint").with_source(error)
    })?;
    let host = parsed.host_str().ok_or_else(|| {
        SeleniumBaseError::cdp_driver("DevTools endpoint URL has no host".to_owned())
    })?;
    let port = parsed.port_or_known_default().ok_or_else(|| {
        SeleniumBaseError::cdp_driver("DevTools endpoint URL has no port".to_owned())
    })?;
    let browser = Browser::connect(host, port).await?;
    if let Some(wanted) = current_url
        && let Ok(pages) = browser.pages().await
    {
        for page in pages {
            match page.url().await {
                Ok(url) if url == wanted => return Ok((browser, page)),
                Ok(_) => {}
                Err(error) => {
                    tracing::debug!(%error, target_id = page.id(), "could not query CDP tab URL");
                }
            }
        }
    }
    let page = browser.default_page().await?;
    Ok((browser, page))
}

/// Returns `true` when session `key` already has an active network watch matching `pure_page_id`.
pub(crate) fn is_watching_network(key: usize, pure_page_id: Option<&str>) -> bool {
    let mut reg = crate::common::poison::locked(case_monitors());
    prune_finished(&mut reg);
    reg.get(&key)
        .and_then(|entry| entry.network.as_ref())
        .is_some_and(|watch| pure_page_id.is_none_or(|id| watch.matches_target(id)))
}

/// Starts network failure collection for session `key` using `source`.
pub(crate) async fn register_network_watch(
    key: usize,
    source: NetworkWatchSource,
) -> Result<bool, SeleniumBaseError> {
    let watch = match source {
        NetworkWatchSource::PureCdp(page) => NetworkWatch::start_cdp_page(&page).await?,
        NetworkWatchSource::Bidi(rx) => NetworkWatch::start_bidi(rx),
        NetworkWatchSource::DevTools {
            endpoint,
            current_url,
        } => NetworkWatch::start_cdp_endpoint(&endpoint, current_url.as_deref()).await?,
    };

    let mut reg = crate::common::poison::locked(case_monitors());
    reg.entry(key).or_default().network = Some(watch);
    Ok(true)
}

/// Reads (and optionally clears) recorded network failures for session `key`.
pub(crate) fn session_network_failures(
    key: usize,
    drain: FailureDrain,
) -> Option<(Vec<Value>, usize)> {
    let mut reg = crate::common::poison::locked(case_monitors());
    prune_finished(&mut reg);
    reg.get(&key)
        .and_then(|entry| entry.network.as_ref())
        .map(|watch| watch.failures(drain))
}

/// Ensures session `key` does not already have an active HAR recording.
pub(crate) fn ensure_no_active_har(key: usize) -> Result<(), ToolError> {
    let mut reg = crate::common::poison::locked(case_monitors());
    prune_finished(&mut reg);
    if reg.get(&key).is_some_and(|entry| entry.har.is_some()) {
        return Err(ToolError::Refused(
            "a HAR recording is already active; call stop_har before starting another".to_owned(),
        ));
    }
    Ok(())
}

/// Starts HAR capture for session `key` using `source`.
pub(crate) async fn start_session_har(
    key: usize,
    source: HarWatchSource,
    options: HarOptions,
) -> Result<(), ToolError> {
    let har = match source {
        HarWatchSource::PureCdp(page) => CaseHar::Direct(page.start_har_with(options).await?),
        HarWatchSource::DevTools {
            endpoint,
            current_url,
        } => {
            let (browser, page) = connect_cdp_page(&endpoint, current_url.as_deref()).await?;
            let recorder = page.start_har_with(options).await?;
            CaseHar::Attached {
                _browser: browser,
                recorder,
            }
        }
    };

    let mut reg = crate::common::poison::locked(case_monitors());
    reg.entry(key).or_default().har = Some(har);
    Ok(())
}

/// Stops HAR capture for session `key` and returns the completed [`Har`].
pub(crate) async fn stop_session_har(key: usize) -> Result<Har, ToolError> {
    let active = {
        let mut reg = crate::common::poison::locked(case_monitors());
        reg.get_mut(&key).and_then(|entry| entry.har.take())
    };
    let Some(har) = active else {
        return Err(ToolError::Refused(
            "no HAR recording is active; call start_har first".to_owned(),
        ));
    };
    let finished = match har {
        CaseHar::Direct(recorder) | CaseHar::Attached { recorder, .. } => recorder.finish().await?,
    };
    Ok(finished)
}

/// Drops any network watch or HAR recorder associated with session `key`.
pub(crate) fn clear_session_monitors(key: usize) {
    let mut reg = crate::common::poison::locked(case_monitors());
    reg.remove(&key);
}

/// Exports a finished [`Har`] in `format` to `path` confined inside `output_dir`,
/// and returns the MCP JSON payload.
pub(crate) async fn export_har_to_path(
    har: Har,
    format: HarExportFormat,
    output_dir: &Path,
    path: &Path,
) -> Result<Output, ToolError> {
    let entries = har.log.entries.len();
    let exported = har.export(format)?;
    write_file(output_dir, path, exported.as_bytes()).await?;
    Ok(json!({
        "format": format.as_str(),
        "entries": entries,
        "path": path.display().to_string(),
    })
    .into())
}

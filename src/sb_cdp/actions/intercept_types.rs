//! Types, matching rules, and request/response translation for network interception.

use std::collections::{BTreeMap, VecDeque};
#[cfg(feature = "plugins")]
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::sync::locked;
#[cfg(feature = "plugins")]
use crate::error::SeleniumBaseError;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const LOG_LIMIT: usize = 10_000;

/// What kind of resource a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ResourceType {
    /// An HTML document, including frames.
    Document,
    /// A CSS stylesheet requested via `<link>` or `@import`.
    Stylesheet,
    /// A raster or vector image asset (PNG, JPEG, WebP, SVG).
    Image,
    /// Audio or video.
    Media,
    /// A web font.
    Font,
    /// An executable script loaded via `<script>` or dynamic import.
    Script,
    /// An `XMLHttpRequest`.
    Xhr,
    /// A `fetch()` call.
    Fetch,
    /// A WebSocket handshake.
    WebSocket,
    /// Anything else.
    Other,
}

impl ResourceType {
    #[must_use]
    pub(crate) fn from_protocol(name: &str) -> Self {
        match name {
            "Document" => Self::Document,
            "Stylesheet" => Self::Stylesheet,
            "Image" => Self::Image,
            "Media" => Self::Media,
            "Font" => Self::Font,
            "Script" => Self::Script,
            "XHR" => Self::Xhr,
            "Fetch" => Self::Fetch,
            "WebSocket" => Self::WebSocket,
            _ => Self::Other,
        }
    }
}

/// A request the page made, as it was when paused.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The full URL.
    pub url: String,
    /// The HTTP method.
    pub method: String,
    /// What the request is for.
    pub resource_type: ResourceType,
    /// The request headers.
    pub headers: BTreeMap<String, String>,
}

/// How a request was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Outcome {
    /// Failed before it reached the network.
    Blocked,
    /// Answered with a made-up response.
    Fulfilled,
    /// Sent on with changes.
    Modified,
    /// Sent on unchanged.
    Continued,
}

/// A response to serve in place of the network's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    /// A response with this status and body, and no headers.
    #[must_use]
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// A JSON response.
    #[must_use]
    pub fn json(status: u16, value: &Value) -> Self {
        Self::new(status, value.to_string()).header("Content-Type", "application/json")
    }

    /// An HTML response.
    #[must_use]
    pub fn html(status: u16, html: impl Into<String>) -> Self {
        Self::new(status, html.into()).header("Content-Type", "text/html; charset=utf-8")
    }

    /// Adds a header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// What a [`Rule`] does to a request it matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Block,
    Fulfill(Response),
    Modify(Changes),
}

/// Changes to make to a request on its way to the network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Changes {
    set_headers: BTreeMap<String, String>,
    remove_headers: Vec<String>,
    remove_header_prefixes: Vec<String>,
    url: Option<String>,
    method: Option<String>,
    body: Option<Vec<u8>>,
}

/// A condition on requests and what to do with those that meet it.
///
/// A rule with no condition matches every request. Conditions combine with
/// "and"; giving a resource type several times means "any of these".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    action: Action,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    sites: Vec<String>,
    #[serde(default)]
    origins: Vec<String>,
    #[serde(default)]
    methods: Vec<String>,
    #[serde(default)]
    types: Vec<ResourceType>,
}

impl Rule {
    fn with(action: Action) -> Self {
        Self {
            action,
            url: None,
            sites: Vec::new(),
            origins: Vec::new(),
            methods: Vec::new(),
            types: Vec::new(),
        }
    }

    /// Fails matching requests before they reach the network.
    #[must_use]
    pub fn block() -> Self {
        Self::with(Action::Block)
    }

    /// Answers matching requests with `response`, never touching the network.
    #[must_use]
    pub fn fulfill(response: Response) -> Self {
        Self::with(Action::Fulfill(response))
    }

    /// Sends matching requests on with the changes added by
    /// [`set_header`](Self::set_header) and its siblings.
    #[must_use]
    pub fn modify() -> Self {
        Self::with(Action::Modify(Changes::default()))
    }

    /// Only requests whose whole URL matches `glob`, where `*` matches any run
    /// of characters and `?` any one character.
    #[must_use]
    pub fn url(mut self, glob: impl Into<String>) -> Self {
        self.url = Some(glob.into());
        self
    }

    /// Only requests whose host equals `host` or is a subdomain of `host`
    /// (case-insensitive; ignores scheme, port, path, and query string). Repeat
    /// for several sites.
    ///
    /// For example, `site("example.com")` matches `https://example.com/a` and
    /// `http://api.example.com:8443/b`, and does not match `notexample.com` or
    /// `evil.com?next=example.com`.
    #[must_use]
    pub fn site(mut self, host: impl Into<String>) -> Self {
        let raw = host.into();
        let normalized = normalize_site(&raw);
        if !normalized.is_empty() {
            self.sites.push(normalized);
        }
        self
    }

    /// Only requests matching `origin` exactly (scheme, host, and effective
    /// port, e.g. `"https://example.com"` or `"http://127.0.0.1:8080"`). Repeat
    /// for several origins.
    #[must_use]
    pub fn origin(mut self, origin: impl Into<String>) -> Self {
        let raw = origin.into();
        let normalized = normalize_origin(&raw);
        if !normalized.is_empty() {
            self.origins.push(normalized);
        }
        self
    }

    /// Only requests using this HTTP method (case-insensitive). Repeat for
    /// several.
    #[must_use]
    pub fn method(mut self, method: impl Into<String>) -> Self {
        self.methods.push(method.into().to_ascii_uppercase());
        self
    }

    /// Only requests for this kind of resource. Repeat for several.
    #[must_use]
    pub fn resource_type(mut self, kind: ResourceType) -> Self {
        self.types.push(kind);
        self
    }

    fn changes(mut self, change: impl FnOnce(&mut Changes)) -> Self {
        if let Action::Modify(changes) = &mut self.action {
            change(changes);
        }
        self
    }

    /// For a [`modify`](Self::modify) rule: sets a request header.
    #[must_use]
    pub fn set_header(self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.changes(|c| {
            c.set_headers.insert(name.into(), value.into());
        })
    }

    /// For a [`modify`](Self::modify) rule: removes a request header.
    #[must_use]
    pub fn remove_header(self, name: impl Into<String>) -> Self {
        self.changes(|c| c.remove_headers.push(name.into()))
    }

    /// For a [`modify`](Self::modify) rule: removes every request header named
    /// in `names` (case-insensitive).
    #[must_use]
    pub fn remove_headers<I, S>(self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.changes(|c| c.remove_headers.extend(names.into_iter().map(Into::into)))
    }

    /// For a [`modify`](Self::modify) rule: removes every request header whose
    /// name starts with `prefix` (ASCII case-insensitive), unless explicitly
    /// set with [`set_header`](Self::set_header) on this rule or a higher-priority
    /// rule.
    #[must_use]
    pub fn remove_header_prefix(self, prefix: impl Into<String>) -> Self {
        self.changes(|c| c.remove_header_prefixes.push(prefix.into()))
    }

    /// For a [`modify`](Self::modify) rule: sends the request to another URL.
    #[must_use]
    pub fn redirect_to(self, url: impl Into<String>) -> Self {
        self.changes(|c| c.url = Some(url.into()))
    }

    /// For a [`modify`](Self::modify) rule: changes the HTTP method.
    #[must_use]
    pub fn change_method(self, method: impl Into<String>) -> Self {
        self.changes(|c| c.method = Some(method.into()))
    }

    /// For a [`modify`](Self::modify) rule: replaces the request body.
    #[must_use]
    pub fn replace_body(self, body: impl Into<Vec<u8>>) -> Self {
        self.changes(|c| c.body = Some(body.into()))
    }

    /// Whether the rule applies to `request`.
    #[must_use]
    pub fn matches(&self, request: &Request) -> bool {
        // Evaluate cheap, zero-allocation filters before parsing the URL.
        if !self.types.is_empty() && !self.types.contains(&request.resource_type) {
            return false;
        }
        if !self.methods.is_empty()
            && !self
                .methods
                .iter()
                .any(|method| method.eq_ignore_ascii_case(&request.method))
        {
            return false;
        }
        if let Some(glob) = self.url.as_deref()
            && !glob_match(glob, &request.url)
        {
            return false;
        }
        if self.sites.is_empty() && self.origins.is_empty() {
            return true;
        }
        let Ok(parsed) = url::Url::parse(&request.url) else {
            return false;
        };
        let site_ok = self.sites.is_empty()
            || parsed.host_str().is_some_and(|host| {
                self.sites.iter().any(|site| {
                    host.eq_ignore_ascii_case(site)
                        || (host.len() > site.len()
                            && host.as_bytes()[host.len() - site.len() - 1] == b'.'
                            && host.as_bytes()[host.len() - site.len()..]
                                .eq_ignore_ascii_case(site.as_bytes()))
                })
            });
        let origin_ok = self.origins.is_empty() || {
            let origin = parsed.origin().ascii_serialization();
            self.origins.contains(&origin)
        };
        site_ok && origin_ok
    }

    /// Whether the rule settles the request without the network: it blocks it
    /// or answers it itself.
    #[cfg(feature = "plugins")]
    pub(super) fn is_final(&self) -> bool {
        matches!(self.action, Action::Block | Action::Fulfill(_))
    }

    pub(super) fn outcome(&self) -> Outcome {
        match self.action {
            Action::Block => Outcome::Blocked,
            Action::Fulfill(_) => Outcome::Fulfilled,
            Action::Modify(_) => Outcome::Modified,
        }
    }

    pub(super) fn answer(
        &self,
        request_id: &str,
        request: &Request,
        extra: &BTreeMap<String, String>,
    ) -> (&'static str, Value) {
        match &self.action {
            Action::Block => (
                "Fetch.failRequest",
                json!({ "requestId": request_id, "errorReason": "BlockedByClient" }),
            ),
            Action::Fulfill(response) => {
                ("Fetch.fulfillRequest", fulfill_params(request_id, response))
            }
            Action::Modify(changes) => (
                "Fetch.continueRequest",
                modify_params(request_id, request, &with_extra(changes, extra)),
            ),
        }
    }
}

pub(super) fn normalize_site(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('.');
    if let Ok(parsed) = url::Url::parse(trimmed)
        && let Some(host) = parsed.host_str()
    {
        return host.trim_end_matches('.').to_ascii_lowercase();
    }
    trimmed.to_ascii_lowercase()
}

pub(super) fn normalize_origin(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = url::Url::parse(trimmed) {
        return parsed.origin().ascii_serialization();
    }
    trimmed.trim_end_matches('/').to_ascii_lowercase()
}

/// Wraps a JavaScript init script so it runs only on documents matching `host` or its subdomains.
pub(crate) fn wrap_site_init_script(host: &str, source: &str) -> String {
    let normalized = normalize_site(host);
    let host_json = serde_json::to_string(&normalized).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        "(() => {{ const __sb_h = (location.hostname || \"\").toLowerCase(); const __sb_t = {host_json}; if (__sb_h === __sb_t || __sb_h.endsWith(\".\" + __sb_t)) {{\n{source}\n}} }})();"
    )
}

/// Wraps a JavaScript init script so it runs only on documents matching `origin` exactly.
pub(crate) fn wrap_origin_init_script(origin: &str, source: &str) -> String {
    let normalized = normalize_origin(origin);
    let origin_json = serde_json::to_string(&normalized).unwrap_or_else(|_| "\"\"".to_owned());
    format!("(() => {{ if (location.origin === {origin_json}) {{\n{source}\n}} }})();")
}

/// Whether `text` matches `pattern`, where `*` matches any run of characters
/// (including none) and `?` any single character.
pub(super) fn glob_match(pattern: &str, text: &str) -> bool {
    if pattern.is_ascii() && text.is_ascii() {
        return glob_match_slice(pattern.as_bytes(), text.as_bytes(), b'?', b'*');
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    glob_match_slice(&pattern, &text, '?', '*')
}

fn glob_match_slice<T: Copy + Eq>(pattern: &[T], text: &[T], any_one: T, any_many: T) -> bool {
    let (mut p, mut t) = (0, 0);
    // Where the last `*` was, and how much text it has swallowed so far.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == any_one || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == any_many {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == any_many)
}

/// One request an `Interception` saw, and what it did.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The intercepted HTTP request details captured before any rule acted.
    pub request: Request,
    /// How it was answered.
    pub outcome: Outcome,
}

#[cfg(feature = "plugins")]
type RouterFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SeleniumBaseError>> + Send + 'a>>;
#[cfg(feature = "plugins")]
type AttachedRulesLog = (Arc<Mutex<Vec<Seen>>>, u64);

/// Abstraction over the per-tab plugin network router so `intercept` does not
/// directly depend on `plugin_network`.
#[cfg(feature = "plugins")]
pub(super) trait FetchRouter: Send + Sync + std::fmt::Debug {
    fn apply_box(&self) -> RouterFuture<'_, ()>;

    fn attach_user_box(&self, rules: Vec<Rule>) -> RouterFuture<'_, AttachedRulesLog>;

    fn detach_user_box(&self, generation: u64) -> RouterFuture<'_, ()>;

    fn shutdown_router(&self);
}

pub(super) fn parse_request(request: &Value, resource_type: &Value) -> Request {
    Request {
        url: request["url"].as_str().unwrap_or_default().to_owned(),
        method: request["method"].as_str().unwrap_or("GET").to_owned(),
        resource_type: ResourceType::from_protocol(resource_type.as_str().unwrap_or_default()),
        headers: request["headers"].as_object().map_or_default(|headers| {
            headers
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect()
        }),
    }
}

/// The command that answers a paused request: what `rule` does to it, or
/// sending it on, with the headers in `extra` added first. A header the rule
/// sets or removes itself keeps the rule's say; `extra` only fills in.
pub(super) fn answer(
    request_id: &str,
    request: &Request,
    rule: Option<&Rule>,
    extra: &BTreeMap<String, String>,
) -> (&'static str, Value) {
    match rule {
        Some(rule) => rule.answer(request_id, request, extra),
        None if extra.is_empty() => ("Fetch.continueRequest", json!({ "requestId": request_id })),
        None => (
            "Fetch.continueRequest",
            modify_params(request_id, request, &with_extra(&Changes::default(), extra)),
        ),
    }
}

/// Whether a per-tab `Fetch` hub composes browser-wide rules underneath per-tab rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InterceptScope {
    WithBrowserRules,
    TabOnly,
}

impl InterceptScope {
    pub(super) const fn includes_browser(self) -> bool {
        matches!(self, Self::WithBrowserRules)
    }

    pub(super) const fn from_bool(include_browser: bool) -> Self {
        if include_browser {
            Self::WithBrowserRules
        } else {
            Self::TabOnly
        }
    }
}

static NEXT_MOCK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub(super) enum MockAction {
    Respond(Response),
    Abort,
    Redirect(String),
}

impl MockAction {
    fn to_rule(&self) -> Rule {
        match self {
            Self::Respond(response) => Rule::fulfill(response.clone()),
            Self::Abort => Rule::block(),
            Self::Redirect(url) => Rule::modify().redirect_to(url.clone()),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct MockState {
    pub(super) method_filter: Option<String>,
    pub(super) once: VecDeque<MockAction>,
    pub(super) sticky: Option<MockAction>,
    pub(super) calls: Vec<Request>,
}

/// Shared runtime state registered inside `TabIntercept` for a [`NetworkMock`](super::NetworkMock).
#[derive(Debug)]
pub(in crate::sb_cdp) struct MockEntry {
    id: u64,
    url_glob: String,
    state: Mutex<MockState>,
}

fn normalize_method_filter(method: Option<&str>) -> Option<String> {
    method
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_ascii_uppercase)
}

fn method_matches(filter: Option<&str>, method: &str) -> bool {
    filter.is_none_or(|expected| method.eq_ignore_ascii_case(expected))
}

fn record_mock_call(calls: &mut Vec<Request>, request: &Request) {
    if calls.len() < LOG_LIMIT {
        calls.push(request.clone());
    }
}

impl MockEntry {
    pub(super) fn new(url_glob: String, method_filter: Option<&str>) -> Self {
        Self {
            id: NEXT_MOCK_ID.fetch_add(1, Ordering::AcqRel),
            url_glob,
            state: Mutex::new(MockState {
                method_filter: normalize_method_filter(method_filter),
                ..MockState::default()
            }),
        }
    }

    pub(in crate::sb_cdp) const fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn url_glob(&self) -> &str {
        &self.url_glob
    }

    pub(super) fn set_method_filter(&self, method: Option<&str>) {
        let normalized = normalize_method_filter(method);
        locked(&self.state).method_filter = normalized;
    }

    pub(super) fn with_state<R>(&self, f: impl FnOnce(&mut MockState) -> R) -> R {
        let mut state = locked(&self.state);
        f(&mut state)
    }

    /// Evaluates `request` against this mock, recording the call; returns the rule to
    /// answer with, or `None` when the mock does not match or has no action queued.
    pub(in crate::sb_cdp) fn handle(&self, request: &Request) -> Option<Rule> {
        if !glob_match(&self.url_glob, &request.url) {
            return None;
        }
        let mut state = locked(&self.state);
        if !method_matches(state.method_filter.as_deref(), &request.method) {
            return None;
        }
        record_mock_call(&mut state.calls, request);
        let action = state.once.pop_front().or_else(|| state.sticky.clone());
        action.map(|item| item.to_rule())
    }

    /// Records `request` when it matches this mock without consuming any queued `*_once` action.
    pub(in crate::sb_cdp) fn observe(&self, request: &Request) {
        if !glob_match(&self.url_glob, &request.url) {
            return;
        }
        let mut state = locked(&self.state);
        if !method_matches(state.method_filter.as_deref(), &request.method) {
            return;
        }
        record_mock_call(&mut state.calls, request);
    }
}

/// Active browser-wide or per-tab rule set paired with its request log.
#[derive(Debug, Clone)]
pub(super) struct InterceptRules {
    pub(super) rules: Arc<Vec<Rule>>,
    pub(super) log: Arc<Mutex<Vec<Seen>>>,
    pub(super) generation: u64,
}

/// Shared interception rules across launch, runtime browser-wide, and fallback layers.
#[derive(Debug)]
pub(super) struct InterceptState {
    launch: Arc<Vec<Rule>>,
    fallback: Mutex<Arc<Vec<Rule>>>,
    browser: Mutex<Option<InterceptRules>>,
    generation: AtomicU64,
    new_tabs: AtomicBool,
}

impl InterceptState {
    pub(super) fn new(launch: Vec<Rule>, fallback: Vec<Rule>, new_tabs: bool) -> Self {
        Self {
            launch: Arc::new(launch),
            fallback: Mutex::new(Arc::new(fallback)),
            browser: Mutex::new(None),
            generation: AtomicU64::new(0),
            new_tabs: AtomicBool::new(new_tabs),
        }
    }

    pub(super) fn replace_fallback(&self, rules: Vec<Rule>) {
        *locked(&self.fallback) = Arc::new(rules);
    }

    pub(super) fn snapshot(&self) -> (Vec<Rule>, Vec<Rule>, bool) {
        let mut combined = (*self.launch).clone();
        if let Some(browser) = locked(&self.browser).as_ref() {
            combined.extend(browser.rules.iter().cloned());
        }
        let fallback = locked(&self.fallback).to_vec();
        (combined, fallback, self.new_tabs())
    }

    pub(super) fn new_tabs(&self) -> bool {
        self.new_tabs.load(Ordering::Relaxed)
    }

    pub(super) fn configure_new_tabs(&self, enabled: bool) -> bool {
        self.new_tabs.store(enabled, Ordering::Relaxed);
        enabled && self.has_any_browser_wide()
    }

    pub(super) fn set_browser(&self, rules: Vec<Rule>) -> (Arc<Mutex<Vec<Seen>>>, u64) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let log = Arc::new(Mutex::new(Vec::new()));
        *locked(&self.browser) = Some(InterceptRules {
            rules: Arc::new(rules),
            log: Arc::clone(&log),
            generation,
        });
        (log, generation)
    }

    pub(super) fn clear_browser(&self, generation: u64) -> bool {
        let mut browser = locked(&self.browser);
        if browser.as_ref().map(|entry| entry.generation) != Some(generation) {
            return false;
        }
        *browser = None;
        true
    }

    pub(super) fn has_any_browser_wide(&self) -> bool {
        !self.launch.is_empty()
            || !locked(&self.fallback).is_empty()
            || locked(&self.browser).is_some()
    }

    pub(super) fn has_rules_for_new_tab(&self) -> bool {
        self.new_tabs() && self.has_any_browser_wide()
    }

    pub(super) fn effective_rule(
        &self,
        tab_rules: Option<&[Rule]>,
        include_browser: bool,
        request: &Request,
    ) -> (Option<Rule>, Option<InterceptRules>) {
        let (browser, fallback) = if include_browser {
            (
                locked(&self.browser).clone(),
                Some(Arc::clone(&locked(&self.fallback))),
            )
        } else {
            (None, None)
        };
        let mut resolved = fallback
            .as_deref()
            .and_then(|rules| first_match(rules, request))
            .cloned();
        if include_browser && let Some(launch) = first_match(&self.launch, request) {
            resolved = compose_rule_pair(Some(launch), resolved.as_ref());
        }
        if let Some(browser_rule) = browser
            .as_ref()
            .and_then(|entry| first_match(&entry.rules, request))
        {
            resolved = compose_rule_pair(Some(browser_rule), resolved.as_ref());
        }
        if let Some(tab) = tab_rules.and_then(|rules| first_match(rules, request)) {
            resolved = compose_rule_pair(Some(tab), resolved.as_ref());
        }
        (resolved, browser)
    }
}

/// Action to take in a WebDriver `BiDi` `network.beforeRequestSent` responder.
pub(crate) enum BidiRuleAction {
    Continue {
        headers: Option<Vec<(String, String)>>,
        url: Option<String>,
        method: Option<String>,
    },
    Fail,
    Fulfill {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
}

/// Encodes header pairs into the WebDriver `BiDi` wire shape (`[{ name, value: { type, value } }]`).
pub(crate) fn bidi_headers(headers: &[(String, String)]) -> Vec<Value> {
    headers
        .iter()
        .map(|(name, value)| {
            json!({
                "name": name,
                "value": { "type": "string", "value": value },
            })
        })
        .collect()
}

/// Resolves `rules` + `fallback` against a WebDriver `BiDi` request without touching CDP types.
pub(crate) fn resolve_bidi_request(
    rules: &[Rule],
    fallback: &[Rule],
    request: &Request,
) -> BidiRuleAction {
    let mut resolved = first_match(fallback, request).cloned();
    if let Some(rule) = first_match(rules, request) {
        resolved = compose_rule_pair(Some(rule), resolved.as_ref());
    }
    let Some(rule) = resolved else {
        return BidiRuleAction::Continue {
            headers: None,
            url: None,
            method: None,
        };
    };
    match rule.action {
        Action::Block => BidiRuleAction::Fail,
        Action::Fulfill(response) => BidiRuleAction::Fulfill {
            status: response.status,
            headers: response.headers,
            body: response.body,
        },
        Action::Modify(changes) => {
            let mut headers: BTreeMap<String, String> = request
                .headers
                .iter()
                .filter(|(name, _)| {
                    !changes
                        .set_headers
                        .keys()
                        .any(|set| set.eq_ignore_ascii_case(name))
                        && !removed_header(&changes, name)
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            headers.extend(changes.set_headers);
            BidiRuleAction::Continue {
                headers: Some(headers.into_iter().collect()),
                url: changes.url,
                method: changes.method,
            }
        }
    }
}

pub(super) fn record_log(log: &Mutex<Vec<Seen>>, request: Request, outcome: Outcome) {
    let mut seen = locked(log);
    if seen.len() < LOG_LIMIT {
        seen.push(Seen { request, outcome });
    }
}

fn first_match<'a>(rules: &'a [Rule], request: &Request) -> Option<&'a Rule> {
    rules.iter().find(|rule| rule.matches(request))
}

fn compose_rule_pair(higher: Option<&Rule>, lower: Option<&Rule>) -> Option<Rule> {
    match (higher, lower) {
        (None, None) => None,
        (Some(rule), None) | (None, Some(rule)) => Some(rule.clone()),
        (Some(high), Some(low)) => match (&high.action, &low.action) {
            (Action::Block | Action::Fulfill(_), _) => Some(high.clone()),
            (Action::Modify(_), Action::Block | Action::Fulfill(_)) => Some(low.clone()),
            (Action::Modify(hc), Action::Modify(lc)) => {
                Some(Rule::with(Action::Modify(compose_changes(hc, lc))))
            }
        },
    }
}

fn compose_changes(higher: &Changes, lower: &Changes) -> Changes {
    let mut set_headers: BTreeMap<String, String> = lower
        .set_headers
        .iter()
        .filter(|(name, _)| {
            !removed_header(higher, name)
                && !higher
                    .set_headers
                    .keys()
                    .any(|key| key.eq_ignore_ascii_case(name))
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    set_headers.extend(higher.set_headers.clone());

    let mut remove_headers = lower.remove_headers.clone();
    remove_headers.extend(higher.remove_headers.iter().cloned());
    let mut remove_header_prefixes = lower.remove_header_prefixes.clone();
    remove_header_prefixes.extend(higher.remove_header_prefixes.iter().cloned());

    Changes {
        set_headers,
        remove_headers,
        remove_header_prefixes,
        url: higher.url.clone().or_else(|| lower.url.clone()),
        method: higher.method.clone().or_else(|| lower.method.clone()),
        body: higher.body.clone().or_else(|| lower.body.clone()),
    }
}

fn removed_header(changes: &Changes, name: &str) -> bool {
    changes
        .remove_headers
        .iter()
        .any(|gone| gone.eq_ignore_ascii_case(name))
        || changes.remove_header_prefixes.iter().any(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
}

/// `changes` with the headers of `extra` set, except those `changes` sets or
/// removes itself.
fn with_extra(changes: &Changes, extra: &BTreeMap<String, String>) -> Changes {
    let mut merged = changes.clone();
    for (name, value) in extra {
        let decided = changes
            .set_headers
            .keys()
            .any(|own| own.eq_ignore_ascii_case(name))
            || removed_header(changes, name);
        if !decided {
            merged.set_headers.insert(name.clone(), value.clone());
        }
    }
    merged
}

fn fulfill_params(request_id: &str, response: &Response) -> Value {
    json!({
        "requestId": request_id,
        "responseCode": response.status,
        "responseHeaders": response
            .headers
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>(),
        "body": base64::engine::general_purpose::STANDARD.encode(&response.body),
    })
}

fn modify_params(request_id: &str, request: &Request, changes: &Changes) -> Value {
    // `continueRequest` replaces the header list, so start from the original.
    let mut headers: BTreeMap<String, String> = request
        .headers
        .iter()
        .filter(|(name, _)| {
            !changes
                .set_headers
                .keys()
                .any(|set| set.eq_ignore_ascii_case(name))
                && !removed_header(changes, name)
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    headers.extend(changes.set_headers.clone());

    let mut params = json!({
        "requestId": request_id,
        "headers": headers
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>(),
    });
    if let Some(url) = &changes.url {
        params["url"] = json!(url);
    }
    if let Some(method) = &changes.method {
        params["method"] = json!(method);
    }
    if let Some(body) = &changes.body {
        params["postData"] = json!(base64::engine::general_purpose::STANDARD.encode(body));
    }
    params
}

#[cfg(test)]
mod tests {
    use crate::sb_cdp::intercept_types::*;

    fn sent_headers(params: &Value) -> BTreeMap<String, String> {
        params["headers"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .map(|header| {
                (
                    header["name"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                    header["value"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn extra_headers_fill_in_but_never_undo_what_a_rule_decided() {
        let extra = BTreeMap::from([
            ("X-Plugin".to_owned(), "p".to_owned()),
            ("x-both".to_owned(), "p".to_owned()),
            ("X-Gone".to_owned(), "p".to_owned()),
        ]);
        let rule = Rule::modify()
            .set_header("X-Both", "u")
            .remove_header("x-gone");
        let page = request("https://a.test/", "GET", ResourceType::Fetch);

        let (method, params) = answer("R1", &page, Some(&rule), &extra);

        assert_eq!(method, "Fetch.continueRequest");
        assert_eq!(
            sent_headers(&params),
            BTreeMap::from([
                ("Accept".to_owned(), "*/*".to_owned()),
                ("X-Both".to_owned(), "u".to_owned()),
                ("X-Plugin".to_owned(), "p".to_owned()),
            ])
        );
    }

    #[test]
    fn a_request_with_no_rule_and_no_extra_headers_is_sent_on_as_it_is() {
        let page = request("https://a.test/", "GET", ResourceType::Fetch);

        let (method, params) = answer("R1", &page, None, &BTreeMap::new());
        assert_eq!(
            (method, params),
            ("Fetch.continueRequest", json!({ "requestId": "R1" }))
        );

        let extra = BTreeMap::from([("X-Run".to_owned(), "42".to_owned())]);
        let (_, params) = answer("R1", &page, None, &extra);
        assert_eq!(sent_headers(&params)["X-Run"], "42");
        assert_eq!(sent_headers(&params)["Accept"], "*/*");
    }

    #[test]
    fn a_rule_that_blocks_or_answers_ignores_the_extra_headers() {
        let page = request("https://a.test/", "GET", ResourceType::Fetch);
        let extra = BTreeMap::from([("X-Run".to_owned(), "42".to_owned())]);

        let (blocked, _) = answer("R1", &page, Some(&Rule::block()), &extra);
        let (answered, _) = answer(
            "R1",
            &page,
            Some(&Rule::fulfill(Response::new(204, ""))),
            &extra,
        );

        assert_eq!(
            (blocked, answered),
            ("Fetch.failRequest", "Fetch.fulfillRequest")
        );
    }

    fn request(url: &str, method: &str, kind: ResourceType) -> Request {
        Request {
            url: url.to_owned(),
            method: method.to_owned(),
            resource_type: kind,
            headers: BTreeMap::from([("Accept".to_owned(), "*/*".to_owned())]),
        }
    }

    #[test]
    fn globs_match_stars_questions_and_literals() {
        assert!(glob_match("*", ""));
        assert!(glob_match("*", "anything at all"));
        assert!(glob_match("https://a.test/*", "https://a.test/x/y.png"));
        assert!(glob_match("*.png", "https://a.test/x.png"));
        assert!(glob_match("*/api/*/items", "https://a.test/api/v2/items"));
        assert!(glob_match("a?c", "abc"));
        assert!(glob_match("*a*b*", "xxaYYbzz"));
        assert!(!glob_match("*.png", "https://a.test/x.png?v=1"));
        assert!(!glob_match("a?c", "ac"));
        assert!(!glob_match("abc", "abcd"));
        assert!(!glob_match("", "x"));
        assert!(glob_match("", ""));
    }

    #[test]
    fn a_glob_with_many_stars_does_not_blow_up() {
        let pattern = "*a".repeat(30) + "b";
        let text = "a".repeat(200);
        assert!(
            !glob_match(&pattern, &text),
            "must finish quickly and not match"
        );
    }

    #[test]
    fn a_rule_with_no_conditions_matches_everything() {
        let rule = Rule::block();
        assert!(rule.matches(&request("https://a.test/", "GET", ResourceType::Document)));
        assert!(rule.matches(&request("data:,", "POST", ResourceType::Other)));
    }

    #[test]
    fn conditions_combine_with_and_and_repeated_ones_with_or() {
        let rule = Rule::block()
            .url("https://a.test/*")
            .resource_type(ResourceType::Image)
            .resource_type(ResourceType::Font);
        assert!(rule.matches(&request("https://a.test/x", "GET", ResourceType::Image)));
        assert!(rule.matches(&request("https://a.test/x", "GET", ResourceType::Font)));
        assert!(!rule.matches(&request("https://a.test/x", "GET", ResourceType::Script)));
        assert!(!rule.matches(&request("https://b.test/x", "GET", ResourceType::Image)));
    }

    #[test]
    fn methods_match_case_insensitively() {
        let rule = Rule::block().method("post");
        assert!(rule.matches(&request("https://a.test/", "POST", ResourceType::Fetch)));
        assert!(!rule.matches(&request("https://a.test/", "GET", ResourceType::Fetch)));
    }

    #[test]
    fn resource_types_come_from_the_protocol_names() {
        for (name, kind) in [
            ("Document", ResourceType::Document),
            ("XHR", ResourceType::Xhr),
            ("Fetch", ResourceType::Fetch),
            ("Image", ResourceType::Image),
            ("Ping", ResourceType::Other),
            ("", ResourceType::Other),
        ] {
            assert_eq!(ResourceType::from_protocol(name), kind, "{name}");
        }
    }

    #[test]
    fn a_request_is_read_from_the_paused_event() {
        let parsed = parse_request(
            &json!({ "url": "https://a.test/x", "method": "PUT", "headers": { "X-A": "1", "Bad": 5 } }),
            &json!("XHR"),
        );
        assert_eq!(parsed.url, "https://a.test/x");
        assert_eq!(parsed.method, "PUT");
        assert_eq!(parsed.resource_type, ResourceType::Xhr);
        assert_eq!(
            parsed.headers.len(),
            1,
            "non-string header values are ignored"
        );
        assert_eq!(parse_request(&json!({}), &json!(null)).method, "GET");
    }

    #[test]
    fn a_fulfilled_response_carries_status_headers_and_a_base64_body() {
        let response = Response::json(201, &json!({"ok": true})).header("X-Mock", "1");
        let params = fulfill_params("R1", &response);
        assert_eq!(params["requestId"], "R1");
        assert_eq!(params["responseCode"], 201);
        let headers = params["responseHeaders"]
            .as_array()
            .expect("JSON value should be an array");
        assert!(
            headers
                .iter()
                .any(|h| h["name"] == "Content-Type" && h["value"] == "application/json")
        );
        assert!(headers.iter().any(|h| h["name"] == "X-Mock"));
        let body = base64::engine::general_purpose::STANDARD
            .decode(
                params["body"]
                    .as_str()
                    .expect("JSON value should be a string"),
            )
            .expect("decode payload");
        assert_eq!(body, br#"{"ok":true}"#);
    }

    #[test]
    fn modifying_keeps_the_original_headers_and_applies_the_changes() {
        let rule = Rule::modify()
            .set_header("accept", "text/plain")
            .set_header("X-New", "1")
            .remove_header("Cookie")
            .redirect_to("https://b.test/")
            .change_method("POST")
            .replace_body("hi");
        let Action::Modify(changes) = &rule.action else {
            panic!("a modify rule")
        };
        let mut original = request("https://a.test/", "GET", ResourceType::Fetch);
        original.headers.insert("Cookie".into(), "sid=1".into());
        original.headers.insert("Keep".into(), "yes".into());

        let params = modify_params("R2", &original, changes);

        let headers: BTreeMap<String, String> = params["headers"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .map(|h| {
                (
                    h["name"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                    h["value"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                )
            })
            .collect();
        assert_eq!(headers.get("Keep").map(String::as_str), Some("yes"));
        assert_eq!(
            headers.get("accept").map(String::as_str),
            Some("text/plain"),
            "set replaces, case-insensitively"
        );
        assert!(!headers.contains_key("Accept"));
        assert!(!headers.contains_key("Cookie"));
        assert_eq!(headers.get("X-New").map(String::as_str), Some("1"));
        assert_eq!(params["url"], "https://b.test/");
        assert_eq!(params["method"], "POST");
        assert_eq!(
            params["postData"],
            base64::engine::general_purpose::STANDARD.encode("hi")
        );
    }

    #[test]
    fn change_methods_do_nothing_on_other_kinds_of_rule() {
        let rule = Rule::block()
            .set_header("X", "1")
            .redirect_to("https://x.test/");
        assert_eq!(rule, Rule::block());
    }

    #[test]
    fn each_rule_reports_its_outcome() {
        assert_eq!(Rule::block().outcome(), Outcome::Blocked);
        assert_eq!(
            Rule::fulfill(Response::new(200, "")).outcome(),
            Outcome::Fulfilled
        );
        assert_eq!(Rule::modify().outcome(), Outcome::Modified);
    }

    #[test]
    fn remove_header_prefix_and_bulk_names_strip_client_hints_case_insensitively() {
        let mut req = request("https://a.test/", "GET", ResourceType::Document);
        req.headers.insert("Sec-CH-UA".into(), "\"Chrome\"".into());
        req.headers
            .insert("sec-ch-ua-platform".into(), "\"macOS\"".into());
        req.headers.insert("DPR".into(), "2".into());
        req.headers.insert("Viewport-Width".into(), "1440".into());
        req.headers.insert("RTT".into(), "50".into());

        let rule = Rule::modify()
            .remove_header_prefix("sec-ch-")
            .remove_headers(["dpr", "viewport-width", "rtt"]);

        let (method, params) = answer("R1", &req, Some(&rule), &BTreeMap::new());
        assert_eq!(method, "Fetch.continueRequest");
        assert_eq!(
            sent_headers(&params),
            BTreeMap::from([("Accept".to_owned(), "*/*".to_owned())])
        );
    }

    #[test]
    fn intercept_state_composes_tab_browser_launch_and_fallback_rules() {
        let state = InterceptState::new(
            vec![Rule::modify().set_header("X-Launch", "1")],
            vec![
                Rule::modify()
                    .remove_header_prefix("sec-ch-")
                    .remove_header("dpr"),
            ],
            true,
        );
        state.set_browser(vec![
            Rule::modify()
                .set_header("X-Browser", "b")
                .remove_header("rtt"),
        ]);
        let tab_rules = [Rule::modify()
            .set_header("Sec-CH-UA", "\"Custom\"")
            .set_header("X-Tab", "t")];

        let mut req = request("https://a.test/", "GET", ResourceType::Document);
        req.headers.insert("sec-ch-ua".into(), "\"Real\"".into());
        req.headers
            .insert("sec-ch-ua-platform".into(), "\"macOS\"".into());
        req.headers.insert("dpr".into(), "2".into());
        req.headers.insert("rtt".into(), "50".into());

        let (resolved, browser_entry) = state.effective_rule(Some(&tab_rules), true, &req);
        assert!(browser_entry.is_some());
        let extra = BTreeMap::from([
            ("sec-ch-ua-arch".to_owned(), "arm".to_owned()),
            ("X-Plugin".to_owned(), "p".to_owned()),
        ]);
        let (_, params) = answer("R1", &req, resolved.as_ref(), &extra);
        assert_eq!(
            sent_headers(&params),
            BTreeMap::from([
                ("Accept".to_owned(), "*/*".to_owned()),
                ("Sec-CH-UA".to_owned(), "\"Custom\"".to_owned()),
                ("X-Browser".to_owned(), "b".to_owned()),
                ("X-Launch".to_owned(), "1".to_owned()),
                ("X-Plugin".to_owned(), "p".to_owned()),
                ("X-Tab".to_owned(), "t".to_owned()),
            ])
        );

        let (skipped_browser, entry) = state.effective_rule(Some(&tab_rules), false, &req);
        assert!(entry.is_none());
        let (_, params) = answer("R2", &req, skipped_browser.as_ref(), &BTreeMap::new());
        assert_eq!(
            sent_headers(&params)
                .get("sec-ch-ua-platform")
                .map(String::as_str),
            Some("\"macOS\"")
        );
    }

    #[test]
    fn browser_block_survives_tab_modify_while_tab_fulfill_wins() {
        let state = InterceptState::new(Vec::new(), Vec::new(), true);
        state.set_browser(vec![Rule::block().url("*/ads/*")]);
        let req = request("https://a.test/ads/1", "GET", ResourceType::Script);

        let (with_modify, _) =
            state.effective_rule(Some(&[Rule::modify().set_header("X-Tab", "1")]), true, &req);
        assert_eq!(
            with_modify.as_ref().map(Rule::outcome),
            Some(Outcome::Blocked)
        );

        let (with_fulfill, _) =
            state.effective_rule(Some(&[Rule::fulfill(Response::new(204, ""))]), true, &req);
        assert_eq!(
            with_fulfill.as_ref().map(Rule::outcome),
            Some(Outcome::Fulfilled)
        );
    }

    #[test]
    fn site_and_origin_matchers_parse_urls_strictly() {
        let site_rule = Rule::block().site("Example.COM").site("cdn.other.test");
        assert!(site_rule.matches(&request(
            "https://example.com/a",
            "GET",
            ResourceType::Fetch
        )));
        assert!(site_rule.matches(&request(
            "http://api.example.com:8443/b?q=1",
            "GET",
            ResourceType::Fetch
        )));
        assert!(site_rule.matches(&request(
            "https://sub.cdn.other.test/asset.js",
            "GET",
            ResourceType::Script
        )));
        assert!(!site_rule.matches(&request(
            "https://notexample.com/",
            "GET",
            ResourceType::Fetch
        )));
        assert!(!site_rule.matches(&request(
            "https://evil.test/?next=example.com",
            "GET",
            ResourceType::Fetch
        )));

        let origin_rule = Rule::block().origin("https://example.com");
        assert!(origin_rule.matches(&request(
            "https://example.com/page",
            "GET",
            ResourceType::Document
        )));
        assert!(origin_rule.matches(&request(
            "https://example.com:443/page",
            "GET",
            ResourceType::Document
        )));
        assert!(!origin_rule.matches(&request(
            "http://example.com/page",
            "GET",
            ResourceType::Document
        )));
        assert!(!origin_rule.matches(&request(
            "https://sub.example.com/page",
            "GET",
            ResourceType::Document
        )));
        assert!(!origin_rule.matches(&request(
            "https://example.com:8443/page",
            "GET",
            ResourceType::Document
        )));
    }
}

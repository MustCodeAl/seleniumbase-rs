//! Deterministic offline HAR replay through [`Page::intercept`].

use std::path::Path;

use base64::Engine as _;

use super::super::browser::Browser;
use super::super::intercept::{BrowserInterception, Interception, Response, Rule, Seen};
use super::super::page::Page;
use super::model::{Har, HarEntry};
use crate::error::{ErrorKind, SeleniumBaseError};

/// How [`HarReplayer`] handles requests that do not match any entry in the HAR archive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HarUnmatchedPolicy {
    /// Let unmatched requests continue to the network untouched (default).
    #[default]
    Fallback,
    /// Abort unmatched requests with `BlockedByClient`.
    Abort,
    /// Answer unmatched requests with an HTTP 404 response.
    NotFound,
}

/// Configuration for [`Page::replay_har_with`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct HarReplayOptions {
    /// Policy for requests that do not match any HAR entry.
    pub unmatched: HarUnmatchedPolicy,
    /// When `true`, match entries by URL path/origin without query parameters.
    pub ignore_query: bool,
    /// Optional URL glob filter; only HAR entries matching this glob are loaded.
    pub url_filter: Option<String>,
}

impl HarReplayOptions {
    /// Default replay options: unmatched requests fall back to the network, query strings are matched.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets how unmatched requests are handled.
    #[must_use]
    pub fn unmatched(mut self, policy: HarUnmatchedPolicy) -> Self {
        self.unmatched = policy;
        self
    }

    /// When `true`, strips `?query` from HAR entry URLs and matches any query string.
    #[must_use]
    pub fn ignore_query(mut self, ignore: bool) -> Self {
        self.ignore_query = ignore;
        self
    }

    /// Restricts replayed HAR entries to those whose URL starts with or matches `prefix`.
    #[must_use]
    pub fn url_filter(mut self, filter: impl Into<String>) -> Self {
        self.url_filter = Some(filter.into());
        self
    }
}

#[derive(Debug)]
enum ReplayHandle {
    Tab(Interception),
    Browser(BrowserInterception),
}

/// An active HAR replay session on a [`Page`] or [`Browser`].
///
/// Stops replaying when [`stop`](Self::stop)ped or dropped.
#[derive(Debug)]
pub struct HarReplayer {
    handle: ReplayHandle,
    entry_count: usize,
}

impl HarReplayer {
    /// Number of HAR entries loaded as replay rules.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.entry_count
    }

    /// Snapshot of requests seen so far while replaying.
    #[must_use]
    pub fn log(&self) -> Vec<Seen> {
        match &self.handle {
            ReplayHandle::Tab(interception) => interception.log(),
            ReplayHandle::Browser(interception) => interception.log(),
        }
    }

    /// Stops HAR replay and detaches request interception.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if disabling Fetch fails.
    pub async fn stop(self) -> Result<(), SeleniumBaseError> {
        match self.handle {
            ReplayHandle::Tab(interception) => interception.stop().await,
            ReplayHandle::Browser(interception) => interception.stop().await,
        }
    }
}

impl Page {
    /// Replays recorded responses from `har` using [`HarReplayOptions::default`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling request interception fails.
    pub async fn replay_har(&self, har: &Har) -> Result<HarReplayer, SeleniumBaseError> {
        self.replay_har_with(har, HarReplayOptions::default()).await
    }

    /// Replays recorded responses from `har` with custom [`HarReplayOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling request interception fails.
    pub async fn replay_har_with(
        &self,
        har: &Har,
        options: HarReplayOptions,
    ) -> Result<HarReplayer, SeleniumBaseError> {
        let (rules, entry_count) = build_replay_rules_with_policy(har, &options)?;
        let interception = self.intercept(rules).await?;
        Ok(HarReplayer {
            handle: ReplayHandle::Tab(interception),
            entry_count,
        })
    }

    /// Loads a `.har` file from `path` and replays it with `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if reading `path` fails,
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if the file is not valid HAR JSON,
    /// [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling interception fails.
    pub async fn replay_har_file(
        &self,
        path: impl AsRef<Path>,
        options: HarReplayOptions,
    ) -> Result<HarReplayer, SeleniumBaseError> {
        let har = load_har_file(path).await?;
        self.replay_har_with(&har, options).await
    }
}

impl Browser {
    /// Replays recorded responses from `har` across all attached tabs (and
    /// newly opened / `target="_blank"` popups while
    /// [`intercept_new_tabs`](Self::intercept_new_tabs) is `true`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling request interception fails.
    pub async fn replay_har(&self, har: &Har) -> Result<HarReplayer, SeleniumBaseError> {
        self.replay_har_with(har, HarReplayOptions::default()).await
    }

    /// Replays recorded responses from `har` across the browser with custom
    /// [`HarReplayOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 HAR body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling request interception fails.
    pub async fn replay_har_with(
        &self,
        har: &Har,
        options: HarReplayOptions,
    ) -> Result<HarReplayer, SeleniumBaseError> {
        let (rules, entry_count) = build_replay_rules_with_policy(har, &options)?;
        let interception = self.intercept(rules).await?;
        Ok(HarReplayer {
            handle: ReplayHandle::Browser(interception),
            entry_count,
        })
    }

    /// Loads a `.har` file from `path` and replays it across the browser with `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if reading `path` fails,
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if the file is not valid HAR JSON,
    /// [`ErrorKind::Parse`](crate::ErrorKind::Parse) if a base64 body is malformed, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling interception fails.
    pub async fn replay_har_file(
        &self,
        path: impl AsRef<Path>,
        options: HarReplayOptions,
    ) -> Result<HarReplayer, SeleniumBaseError> {
        let har = load_har_file(path).await?;
        self.replay_har_with(&har, options).await
    }
}

async fn load_har_file(path: impl AsRef<Path>) -> Result<Har, SeleniumBaseError> {
    let raw = tokio::fs::read_to_string(path.as_ref()).await?;
    Har::from_json(&raw)
}

fn build_replay_rules_with_policy(
    har: &Har,
    options: &HarReplayOptions,
) -> Result<(Vec<Rule>, usize), SeleniumBaseError> {
    let (mut rules, entry_count) = build_replay_rules(har, options)?;
    match options.unmatched {
        HarUnmatchedPolicy::Fallback => {}
        HarUnmatchedPolicy::Abort => rules.push(Rule::block()),
        HarUnmatchedPolicy::NotFound => {
            rules.push(Rule::fulfill(Response::new(404, "Not Found")));
        }
    }
    Ok((rules, entry_count))
}

fn build_replay_rules(
    har: &Har,
    options: &HarReplayOptions,
) -> Result<(Vec<Rule>, usize), SeleniumBaseError> {
    let mut rules = Vec::new();
    let mut count = 0usize;
    for entry in &har.log.entries {
        if entry.response.status == 0 {
            continue;
        }
        if let Some(filter) = options.url_filter.as_deref()
            && !entry.request.url.contains(filter)
        {
            continue;
        }
        let rule = entry_to_rule(entry, options.ignore_query)?;
        rules.push(rule);
        count += 1;
    }
    Ok((rules, count))
}

fn entry_to_rule(entry: &HarEntry, ignore_query: bool) -> Result<Rule, SeleniumBaseError> {
    let body = decode_entry_body(entry)?;
    let mut response = Response::new(entry.response.status, body);
    for header in &entry.response.headers {
        if should_skip_header(&header.name) {
            continue;
        }
        response = response.header(&header.name, &header.value);
    }
    let url_pattern = if ignore_query {
        let base = entry
            .request
            .url
            .split('?')
            .next()
            .unwrap_or(&entry.request.url);
        format!("{base}*")
    } else {
        entry.request.url.clone()
    };
    Ok(Rule::fulfill(response)
        .url(url_pattern)
        .method(&entry.request.method))
}

fn decode_entry_body(entry: &HarEntry) -> Result<Vec<u8>, SeleniumBaseError> {
    let Some(text) = entry.response.content.text.as_deref() else {
        return Ok(Vec::new());
    };
    if entry
        .response
        .content
        .encoding
        .as_deref()
        .is_some_and(|enc| enc.eq_ignore_ascii_case("base64"))
    {
        base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(|err| {
                SeleniumBaseError::new(
                    ErrorKind::Parse {
                        input: entry.request.url.clone(),
                        expected: "valid base64 HAR response body".to_owned(),
                    },
                    err,
                )
            })
    } else {
        Ok(text.as_bytes().to_vec())
    }
}

fn should_skip_header(name: &str) -> bool {
    name.starts_with(':')
        || name.eq_ignore_ascii_case("content-encoding")
        || name.eq_ignore_ascii_case("content-length")
        || name.eq_ignore_ascii_case("transfer-encoding")
}

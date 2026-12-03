//! Response security header and cookie attribute assertions.
//!
//! Covers:
//! - [`SecurityHeaderPolicy`][]: `Content-Security-Policy`,
//!   `Strict-Transport-Security`, `X-Frame-Options`, `X-Content-Type-Options`,
//!   `Referrer-Policy`, `Permissions-Policy`, and custom required headers.
//! - [`CookieSecurityPolicy`][]: `Secure`, `HttpOnly`, `SameSite`, `Path`, and
//!   `Domain` attributes on browser cookies.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::page::Page;
use crate::cookie::{Cookie, SameSite};
use crate::error::SeleniumBaseError;

const FLAG_CSP: u8 = 1 << 0;
const FLAG_HSTS: u8 = 1 << 1;
const FLAG_X_FRAME_OPTIONS: u8 = 1 << 2;
const FLAG_X_CONTENT_TYPE_OPTIONS: u8 = 1 << 3;
const FLAG_REFERRER_POLICY: u8 = 1 << 4;
const FLAG_PERMISSIONS_POLICY: u8 = 1 << 5;
const FLAG_ALL_STRICT: u8 = FLAG_CSP
    | FLAG_HSTS
    | FLAG_X_FRAME_OPTIONS
    | FLAG_X_CONTENT_TYPE_OPTIONS
    | FLAG_REFERRER_POLICY
    | FLAG_PERMISSIONS_POLICY;
const FLAG_BASELINE: u8 = FLAG_CSP | FLAG_X_FRAME_OPTIONS | FLAG_X_CONTENT_TYPE_OPTIONS;

/// Policy describing required HTTP response security headers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SecurityHeaderPolicy {
    standard_flags: u8,
    /// Additional `(header_name, optional_expected_substring)` requirements.
    pub required_headers: Vec<(String, Option<String>)>,
}

impl SecurityHeaderPolicy {
    /// Creates an empty security header policy.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            standard_flags: 0,
            required_headers: Vec::new(),
        }
    }

    /// Creates a strict policy requiring all six standard security headers.
    #[must_use]
    pub const fn strict() -> Self {
        Self {
            standard_flags: FLAG_ALL_STRICT,
            required_headers: Vec::new(),
        }
    }

    /// Creates a baseline policy requiring CSP, `X-Frame-Options`, and
    /// `X-Content-Type-Options: nosniff`.
    #[must_use]
    pub const fn baseline() -> Self {
        Self {
            standard_flags: FLAG_BASELINE,
            required_headers: Vec::new(),
        }
    }

    const fn set_flag(mut self, flag: u8, enabled: bool) -> Self {
        if enabled {
            self.standard_flags |= flag;
        } else {
            self.standard_flags &= !flag;
        }
        self
    }

    const fn has_flag(&self, flag: u8) -> bool {
        (self.standard_flags & flag) != 0
    }

    /// Sets whether `Content-Security-Policy` is required.
    #[must_use]
    pub const fn require_csp(self, required: bool) -> Self {
        self.set_flag(FLAG_CSP, required)
    }

    /// Sets whether `Strict-Transport-Security` is required.
    #[must_use]
    pub const fn require_hsts(self, required: bool) -> Self {
        self.set_flag(FLAG_HSTS, required)
    }

    /// Sets whether `X-Frame-Options` is required.
    #[must_use]
    pub const fn require_x_frame_options(self, required: bool) -> Self {
        self.set_flag(FLAG_X_FRAME_OPTIONS, required)
    }

    /// Sets whether `X-Content-Type-Options: nosniff` is required.
    #[must_use]
    pub const fn require_x_content_type_options(self, required: bool) -> Self {
        self.set_flag(FLAG_X_CONTENT_TYPE_OPTIONS, required)
    }

    /// Sets whether `Referrer-Policy` is required.
    #[must_use]
    pub const fn require_referrer_policy(self, required: bool) -> Self {
        self.set_flag(FLAG_REFERRER_POLICY, required)
    }

    /// Sets whether `Permissions-Policy` is required.
    #[must_use]
    pub const fn require_permissions_policy(self, required: bool) -> Self {
        self.set_flag(FLAG_PERMISSIONS_POLICY, required)
    }

    /// Adds a custom required header with an optional expected substring.
    #[must_use]
    pub fn require_header(
        mut self,
        name: impl Into<String>,
        expected_substring: Option<String>,
    ) -> Self {
        self.required_headers
            .push((name.into(), expected_substring));
        self
    }

    /// Evaluates `headers` (case-insensitive keys) for `url` against this policy.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] with [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// when any required security header is missing or does not match.
    pub fn check(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
    ) -> Result<SecurityHeaderReport, SeleniumBaseError> {
        let normalized: BTreeMap<String, String> = headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
            .collect();
        let mut findings = Vec::new();

        if self.has_flag(FLAG_CSP) {
            check_header(&normalized, "content-security-policy", None, &mut findings);
        }
        if self.has_flag(FLAG_HSTS) {
            check_header(
                &normalized,
                "strict-transport-security",
                None,
                &mut findings,
            );
        }
        if self.has_flag(FLAG_X_FRAME_OPTIONS) {
            check_header(&normalized, "x-frame-options", None, &mut findings);
        }
        if self.has_flag(FLAG_X_CONTENT_TYPE_OPTIONS) {
            check_header(
                &normalized,
                "x-content-type-options",
                Some("nosniff"),
                &mut findings,
            );
        }
        if self.has_flag(FLAG_REFERRER_POLICY) {
            check_header(&normalized, "referrer-policy", None, &mut findings);
        }
        if self.has_flag(FLAG_PERMISSIONS_POLICY) {
            check_header(&normalized, "permissions-policy", None, &mut findings);
        }
        for (name, expected) in &self.required_headers {
            check_header(
                &normalized,
                &name.to_ascii_lowercase(),
                expected.as_deref(),
                &mut findings,
            );
        }

        let passed = findings.is_empty();
        let report = SecurityHeaderReport {
            url: url.to_owned(),
            headers: normalized,
            passed,
            findings,
        };
        if passed {
            return Ok(report);
        }
        let summary: Vec<String> = report.findings.iter().map(|f| f.message.clone()).collect();
        Err(SeleniumBaseError::assertion_failed(format!(
            "security header policy failed for {url}: {}",
            summary.join("; ")
        )))
    }
}

fn check_header(
    headers: &BTreeMap<String, String>,
    name: &str,
    expected_substring: Option<&str>,
    out: &mut Vec<SecurityHeaderFinding>,
) {
    match headers.get(name) {
        None => out.push(SecurityHeaderFinding {
            header: name.to_owned(),
            expected: expected_substring.unwrap_or("present").to_owned(),
            actual: None,
            message: format!("missing required header '{name}'"),
        }),
        Some(actual) if actual.trim().is_empty() => out.push(SecurityHeaderFinding {
            header: name.to_owned(),
            expected: expected_substring.unwrap_or("non-empty").to_owned(),
            actual: Some(actual.clone()),
            message: format!("header '{name}' is empty"),
        }),
        Some(actual) => {
            if let Some(substr) = expected_substring
                && !actual
                    .to_ascii_lowercase()
                    .contains(&substr.to_ascii_lowercase())
            {
                out.push(SecurityHeaderFinding {
                    header: name.to_owned(),
                    expected: substr.to_owned(),
                    actual: Some(actual.clone()),
                    message: format!("header '{name}' = '{actual}' does not contain '{substr}'"),
                });
            }
        }
    }
}

/// A single security header policy violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SecurityHeaderFinding {
    /// Lowercased header name.
    pub header: String,
    /// Expected presence or substring.
    pub expected: String,
    /// Observed header value, if present.
    pub actual: Option<String>,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Result of evaluating response headers against a [`SecurityHeaderPolicy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SecurityHeaderReport {
    /// Target URL evaluated.
    pub url: String,
    /// Normalized (lowercased) response headers observed.
    pub headers: BTreeMap<String, String>,
    /// Whether all policy requirements passed.
    pub passed: bool,
    /// Policy violations, empty when `passed` is `true`.
    pub findings: Vec<SecurityHeaderFinding>,
}

/// Policy describing required security attributes on browser cookies.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CookieSecurityPolicy {
    /// Require the `Secure` attribute on every checked cookie.
    pub require_secure: bool,
    /// Require the `HttpOnly` attribute on every checked cookie.
    pub require_http_only: bool,
    /// Allowed `SameSite` values (empty allows any `SameSite`).
    pub allowed_same_site: Vec<SameSite>,
    /// Required exact cookie `Path` (for example `"/"`).
    pub require_path: Option<String>,
    /// Required cookie `Domain` suffix or exact domain.
    pub expected_domain: Option<String>,
    /// Cookie names to exclude from checks.
    pub ignore_cookies: Vec<String>,
}

impl std::fmt::Debug for CookieSecurityPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookieSecurityPolicy")
            .field("require_secure", &self.require_secure)
            .field("require_http_only", &self.require_http_only)
            .field("allowed_same_site", &self.allowed_same_site)
            .field("require_path", &self.require_path)
            .field("expected_domain", &self.expected_domain)
            .field("ignore_cookies_count", &self.ignore_cookies.len())
            .finish()
    }
}

impl CookieSecurityPolicy {
    /// Creates an empty cookie security policy.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            require_secure: false,
            require_http_only: false,
            allowed_same_site: Vec::new(),
            require_path: None,
            expected_domain: None,
            ignore_cookies: Vec::new(),
        }
    }

    /// Creates a strict cookie policy requiring `Secure`, `HttpOnly`, and
    /// `SameSite` in `{Strict, Lax}`.
    #[must_use]
    pub fn strict() -> Self {
        Self {
            require_secure: true,
            require_http_only: true,
            allowed_same_site: vec![SameSite::Strict, SameSite::Lax],
            require_path: None,
            expected_domain: None,
            ignore_cookies: Vec::new(),
        }
    }

    /// Sets whether the `Secure` attribute is required.
    #[must_use]
    pub const fn require_secure(mut self, required: bool) -> Self {
        self.require_secure = required;
        self
    }

    /// Sets whether the `HttpOnly` attribute is required.
    #[must_use]
    pub const fn require_http_only(mut self, required: bool) -> Self {
        self.require_http_only = required;
        self
    }

    /// Restricts `SameSite` to the given allowed variants.
    #[must_use]
    pub fn allowed_same_site(mut self, allowed: Vec<SameSite>) -> Self {
        self.allowed_same_site = allowed;
        self
    }

    /// Requires cookies to use `path`.
    #[must_use]
    pub fn require_path(mut self, path: impl Into<String>) -> Self {
        self.require_path = Some(path.into());
        self
    }

    /// Requires cookies to match `domain` (exact or subdomain suffix).
    #[must_use]
    pub fn expected_domain(mut self, domain: impl Into<String>) -> Self {
        self.expected_domain = Some(domain.into());
        self
    }

    /// Excludes `cookie_name` from policy checks.
    #[must_use]
    pub fn ignore_cookie(mut self, cookie_name: impl Into<String>) -> Self {
        self.ignore_cookies.push(cookie_name.into());
        self
    }

    /// Evaluates `cookies` against this policy.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] with [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// when any non-ignored cookie violates the policy.
    pub fn check(&self, cookies: &[Cookie]) -> Result<CookieSecurityReport, SeleniumBaseError> {
        let mut findings = Vec::new();
        let mut checked_count = 0usize;

        for cookie in cookies {
            if self.ignore_cookies.iter().any(|name| name == &cookie.name) {
                continue;
            }
            checked_count += 1;
            self.check_single_cookie(cookie, &mut findings);
        }

        let passed = findings.is_empty();
        let report = CookieSecurityReport {
            checked_count,
            passed,
            findings,
        };
        if passed {
            return Ok(report);
        }
        let summary: Vec<String> = report
            .findings
            .iter()
            .map(|f| format!("{}: {}", f.cookie_name, f.issue))
            .collect();
        Err(SeleniumBaseError::assertion_failed(format!(
            "cookie security policy failed: {}",
            summary.join("; ")
        )))
    }

    fn check_single_cookie(&self, cookie: &Cookie, out: &mut Vec<CookieSecurityFinding>) {
        if self.require_secure && !cookie.secure {
            push_cookie_finding(cookie, "missing Secure flag", out);
        }
        if self.require_http_only && !cookie.http_only {
            push_cookie_finding(cookie, "missing HttpOnly flag", out);
        }
        if !self.allowed_same_site.is_empty() {
            let ok = cookie
                .same_site
                .is_some_and(|s| self.allowed_same_site.contains(&s));
            if !ok {
                push_cookie_finding(
                    cookie,
                    format!(
                        "SameSite {:?} not in allowed {:?}",
                        cookie.same_site, self.allowed_same_site
                    ),
                    out,
                );
            }
        }
        if let Some(expected_path) = &self.require_path
            && &cookie.path != expected_path
        {
            push_cookie_finding(
                cookie,
                format!("path '{}' != expected '{expected_path}'", cookie.path),
                out,
            );
        }
        if let Some(expected_domain) = &self.expected_domain {
            let actual = cookie.domain.trim_start_matches('.');
            let expected = expected_domain.trim_start_matches('.');
            let matches = actual.eq_ignore_ascii_case(expected)
                || actual
                    .to_ascii_lowercase()
                    .ends_with(&format!(".{}", expected.to_ascii_lowercase()));
            if !matches {
                push_cookie_finding(
                    cookie,
                    format!(
                        "domain '{}' does not match '{expected_domain}'",
                        cookie.domain
                    ),
                    out,
                );
            }
        }
    }
}

fn push_cookie_finding(
    cookie: &Cookie,
    issue: impl Into<String>,
    out: &mut Vec<CookieSecurityFinding>,
) {
    out.push(CookieSecurityFinding {
        cookie_name: cookie.name.clone(),
        domain: cookie.domain.clone(),
        issue: issue.into(),
    });
}

/// A single cookie attribute policy violation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CookieSecurityFinding {
    /// Name of the offending cookie.
    pub cookie_name: String,
    /// Domain of the cookie.
    pub domain: String,
    /// Description of the attribute violation.
    pub issue: String,
}

impl std::fmt::Debug for CookieSecurityFinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookieSecurityFinding")
            .field("cookie_name", &"<redacted>")
            .field("domain", &self.domain)
            .field("issue", &self.issue)
            .finish()
    }
}

/// Result of evaluating browser cookies against a [`CookieSecurityPolicy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CookieSecurityReport {
    /// Number of non-ignored cookies inspected.
    pub checked_count: usize,
    /// Whether all inspected cookies satisfied the policy.
    pub passed: bool,
    /// Policy violations, empty when `passed` is `true`.
    pub findings: Vec<CookieSecurityFinding>,
}

impl Page {
    /// Fetches the HTTP response headers for the current page URL using the
    /// active browser cookies.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading the current URL or fetching the
    /// response headers fails.
    pub async fn security_headers(&self) -> Result<BTreeMap<String, String>, SeleniumBaseError> {
        let url = self.url().await?;
        let resp = self.api().get(&url).await?;
        Ok(resp.into_headers())
    }

    /// Asserts that the current page's HTTP response headers satisfy `policy`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if fetching headers fails or any required
    /// security header is missing or invalid.
    pub async fn assert_security_headers(
        &self,
        policy: &SecurityHeaderPolicy,
    ) -> Result<SecurityHeaderReport, SeleniumBaseError> {
        let url = self.url().await?;
        let headers = self.api().get(&url).await?.into_headers();
        policy.check(&url, &headers)
    }

    /// Asserts that all cookies in the active browser session satisfy `policy`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading cookies fails or any cookie
    /// violates `policy`.
    pub async fn assert_cookie_security(
        &self,
        policy: &CookieSecurityPolicy,
    ) -> Result<CookieSecurityReport, SeleniumBaseError> {
        let cookies = self.cookies().all().await?;
        policy.check(&cookies)
    }
}

#[cfg(test)]
mod tests {
    use httpmock::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::sb_cdp::Browser;

    #[test]
    fn security_header_policy_reports_missing_and_mismatched_headers() {
        let mut headers = BTreeMap::new();
        headers.insert(
            "Content-Security-Policy".to_owned(),
            "default-src 'self'".to_owned(),
        );
        headers.insert(
            "Strict-Transport-Security".to_owned(),
            "max-age=63072000".to_owned(),
        );
        headers.insert("X-Frame-Options".to_owned(), "DENY".to_owned());
        headers.insert("X-Content-Type-Options".to_owned(), "nosniff".to_owned());
        headers.insert("Referrer-Policy".to_owned(), "no-referrer".to_owned());
        headers.insert("Permissions-Policy".to_owned(), "geolocation=()".to_owned());

        let report = SecurityHeaderPolicy::strict()
            .check("https://example.com", &headers)
            .expect("all strict headers present");
        assert!(report.passed);
        assert_eq!(report.findings, Vec::<SecurityHeaderFinding>::new());

        headers.insert("x-content-type-options".to_owned(), "invalid".to_owned());
        headers.remove("Permissions-Policy");
        let err = SecurityHeaderPolicy::strict()
            .check("https://example.com", &headers)
            .expect_err("missing/invalid headers fail");
        let msg = err.to_string();
        assert!(msg.contains("x-content-type-options"), "{msg}");
        assert!(msg.contains("permissions-policy"), "{msg}");
    }

    #[test]
    fn cookie_security_policy_checks_flags_and_ignores_allowlist() {
        let good = Cookie::new("sid", "xyz")
            .secure(true)
            .http_only(true)
            .same_site(SameSite::Strict)
            .domain("app.example.com")
            .path("/");
        let ignored = Cookie::new("prefs", "dark");

        let policy = CookieSecurityPolicy::strict()
            .require_path("/")
            .expected_domain("example.com")
            .ignore_cookie("prefs");
        let report = policy.check(&[good, ignored]).expect("valid cookies pass");
        assert!(report.passed);
        assert_eq!(report.checked_count, 1);

        let weak = Cookie::new("sid", "xyz").same_site(SameSite::None);
        let err = policy.check(&[weak]).expect_err("weak cookie fails");
        let msg = err.to_string();
        assert!(msg.contains("Secure"), "{msg}");
        assert!(msg.contains("HttpOnly"), "{msg}");
        assert!(msg.contains("SameSite"), "{msg}");
    }

    #[tokio::test]
    async fn page_assert_security_headers_against_httpmock() {
        let server = MockServer::start_async().await;
        let mock = server
            .mock_async(|when, then| {
                when.method(GET).path("/secure");
                then.status(200)
                    .header("Content-Security-Policy", "default-src 'self'")
                    .header("X-Frame-Options", "DENY")
                    .header("X-Content-Type-Options", "nosniff")
                    .body("ok");
            })
            .await;

        let target_url = format!("{}/secure", server.base_url());
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("mocked page");
        ctrl.reply(
            "Runtime.evaluate",
            json!({ "result": { "type": "string", "value": target_url } }),
        );

        let report = page
            .assert_security_headers(&SecurityHeaderPolicy::baseline())
            .await
            .expect("baseline headers pass");
        assert!(report.passed);
        mock.assert_async().await;
    }
}

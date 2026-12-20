//! Request validation gate: Host/Origin DNS-rebinding defense, bearer tokens, and path checks.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde_json::json;
use tracing::{debug, warn};
use url::Url;

use super::HttpOptions;
use crate::error::SeleniumBaseError;

/// The header that names the protocol version a request speaks.
const PROTOCOL_HEADER: &str = "mcp-protocol-version";

/// The first protocol version without sessions. The service answers a request
/// of that version on its own, with a new handler for it, so a browser one call
/// started would be gone for the next.
const FIRST_STATELESS_VERSION: &str = "2026-07-28";

/// The header that names an MCP session.
const SESSION_HEADER: &str = "mcp-session-id";

/// Why a request was turned away before it reached the MCP service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The path is not the endpoint's.
    NotFound,
    /// The `Host` header names somewhere this server is not.
    ForeignHost,
    /// The `Origin` header names a site that may not use this server.
    ForeignOrigin,
    /// The bearer token is missing or wrong.
    Unauthorized,
    /// The client speaks a protocol version without sessions, and a browser
    /// needs one.
    Stateless,
}

/// The checks made on every request, from its headers alone.
pub(super) struct Gate {
    path: String,
    token_digest: Option<[u8; 32]>,
    hosts: Vec<AllowedHost>,
    origins: Vec<String>,
}

/// A `Host` the server answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AllowedHost {
    name: String,
    port: Option<u16>,
}

impl Gate {
    /// The gate for `options`, for a server bound to `bound`.
    ///
    /// Entries of `options` that do not parse are left out: [`HttpOptions::validate`]
    /// refuses them before a server starts.
    pub(super) fn new(options: &HttpOptions, bound: SocketAddr) -> Self {
        let mut hosts = Vec::new();
        // A wildcard address names no host a client could put in `Host`.
        if !bound.ip().is_unspecified() {
            hosts.push(AllowedHost {
                name: bound.ip().to_canonical().to_string(),
                port: None,
            });
        }
        hosts.extend(
            options
                .allow_hosts
                .iter()
                .filter_map(|h| parse_authority(h)),
        );
        Self {
            path: options.path.clone(),
            token_digest: options.token.as_ref().map(|token| {
                use secrecy::ExposeSecret as _;
                digest(token.expose_secret())
            }),
            hosts,
            origins: options
                .allow_origins
                .iter()
                .filter_map(|origin| match parse_origin(origin) {
                    Ok(parsed) => Some(parsed.normalized),
                    Err(error) => {
                        tracing::warn!(%error, origin = %origin, "ignoring invalid allow_origins entry");
                        None
                    }
                })
                .collect(),
        }
    }

    /// Whether a request for `path` with these headers may go on to the MCP
    /// service. The checks run in this order: `Host`, `Origin`, token, path, protocol version. The
    /// two that guard against DNS rebinding come first, so a hostile page learns
    /// nothing, not even whether a token is needed.
    pub(super) fn check(&self, path: &str, headers: &HeaderMap) -> Result<(), Refusal> {
        let host_ok = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| self.host_allowed(value));
        if !host_ok {
            return Err(Refusal::ForeignHost);
        }
        if let Some(origin) = headers.get(header::ORIGIN) {
            let parsed = origin.to_str().ok().and_then(|value| match parse_origin(value) {
                Ok(parsed) => Some(parsed),
                Err(error) => {
                    tracing::debug!(%error, origin = %value, "rejecting malformed Origin header");
                    None
                }
            });
            let origin_ok = parsed
                .is_some_and(|origin| origin.loopback || self.origins.contains(&origin.normalized));
            if !origin_ok {
                return Err(Refusal::ForeignOrigin);
            }
        }
        if let Some(expected) = &self.token_digest {
            let token_ok = bearer(headers).is_some_and(|sent| same_digest(&digest(sent), expected));
            if !token_ok {
                return Err(Refusal::Unauthorized);
            }
        }
        if path != self.path {
            return Err(Refusal::NotFound);
        }
        let stateless = headers
            .get(PROTOCOL_HEADER)
            .and_then(|value| value.to_str().ok())
            .is_some_and(is_stateless_version);
        if stateless {
            return Err(Refusal::Stateless);
        }
        Ok(())
    }

    /// Whether `Host: value` names this machine or somewhere the operator allowed.
    fn host_allowed(&self, value: &str) -> bool {
        let Some(host) = parse_authority(value) else {
            return false;
        };
        is_loopback_name(&host.name)
            || self.hosts.iter().any(|allowed| {
                allowed.name == host.name && allowed.port.is_none_or(|port| host.port == Some(port))
            })
    }
}

/// An `initialize` request: the one that creates a session.
pub(super) fn starts_session(method: &Method, headers: &HeaderMap) -> bool {
    *method == Method::POST && !headers.contains_key(SESSION_HEADER)
}

/// Whether a protocol version header names a version without sessions.
fn is_stateless_version(version: &str) -> bool {
    // Versions are dates, so they sort as text.
    version.starts_with(|c: char| c.is_ascii_digit()) && version >= FIRST_STATELESS_VERSION
}

/// The answer to a request the gate turned away. It says what was wrong, never
/// what the right value is.
pub(super) fn refuse(refusal: Refusal, method: &Method) -> Response {
    let (status, message) = match refusal {
        Refusal::NotFound => (StatusCode::NOT_FOUND, "not found"),
        Refusal::ForeignHost => (StatusCode::FORBIDDEN, "forbidden: unexpected Host header"),
        Refusal::ForeignOrigin => (StatusCode::FORBIDDEN, "forbidden: unexpected Origin header"),
        Refusal::Stateless => (
            StatusCode::BAD_REQUEST,
            "unsupported MCP protocol version: this server keeps one browser per session, and \
             protocol versions from 2026-07-28 on have no sessions; send \
             MCP-Protocol-Version: 2025-11-25 or an earlier version",
        ),
        Refusal::Unauthorized => (
            StatusCode::UNAUTHORIZED,
            "unauthorized: send Authorization: Bearer <token>",
        ),
    };
    if refusal == Refusal::NotFound {
        debug!(%method, "an MCP HTTP request for another path");
    } else {
        warn!(?refusal, %method, "refused an MCP HTTP request");
    }
    let mut response = error_response(status, message);
    if refusal == Refusal::Unauthorized {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"sbrs-mcp\""),
        );
    }
    response
}

/// A JSON answer `{"error": message}` with this status.
pub(super) fn error_response(status: StatusCode, message: &str) -> Response {
    let mut response = Response::new(Body::from(json!({ "error": message }).to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// Whether `ip` is a loopback address, an IPv4-mapped one included.
pub(super) fn is_loopback_ip(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// Whether a host name from a header is this machine: `localhost` or a
/// loopback address. A name that merely ends in one (`localhost.evil.test`) is
/// not.
fn is_loopback_name(name: &str) -> bool {
    name == "localhost" || name.parse::<IpAddr>().is_ok_and(is_loopback_ip)
}

/// A `Host` header value, or an allowed host: a name or an IP, with an optional
/// port. IPv6 addresses are in brackets. `None` for anything else.
pub(super) fn parse_authority(text: &str) -> Option<AllowedHost> {
    if text.is_empty()
        || !text.bytes().all(|byte| byte.is_ascii_graphic())
        || text.contains(['/', '\\', '@', '?', '#'])
    {
        return None;
    }
    let (name, port) = if let Some(rest) = text.strip_prefix('[') {
        let (inside, after) = rest.split_once(']')?;
        let ip: Ipv6Addr = inside.parse().ok()?;
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':')?.parse::<u16>().ok()?)
        };
        (IpAddr::V6(ip).to_canonical().to_string(), port)
    } else {
        let (name, port) = match text.rsplit_once(':') {
            Some((name, port)) => (name, Some(port.parse::<u16>().ok()?)),
            None => (text, None),
        };
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._".contains(&byte);
        if name.is_empty() || !name.bytes().all(plain) {
            return None;
        }
        (name.to_ascii_lowercase(), port)
    };
    Some(AllowedHost { name, port })
}

/// An `Origin` header value or an allowed origin, in a form that can be compared.
pub(super) struct Origin {
    /// `scheme://host[:port]` in lower case without a default port, or `null`.
    pub(super) normalized: String,
    /// Whether it names this machine.
    pub(super) loopback: bool,
}

/// Reads `scheme://host[:port]` (http or https), or `null`.
pub(super) fn parse_origin(text: &str) -> Result<Origin, String> {
    if text == "null" {
        return Ok(Origin {
            normalized: "null".to_owned(),
            loopback: false,
        });
    }
    let url = Url::parse(text).map_err(|error| format!("{error:#}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("the scheme must be http or https".to_owned());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err("an origin is scheme://host[:port] with nothing after it".to_owned());
    }
    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => is_loopback_name(name),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => is_loopback_ip(IpAddr::V6(ip)),
        None => return Err("an origin needs a host".to_owned()),
    };
    Ok(Origin {
        normalized: url.origin().ascii_serialization(),
        loopback,
    })
}

/// Checks the URL path of the endpoint.
pub(super) fn check_path(path: &str) -> Result<(), SeleniumBaseError> {
    let bad = |reason: &str| {
        Err(SeleniumBaseError::invalid_config(format!(
            "the MCP path {path:?} {reason}"
        )))
    };
    if !path.starts_with('/') {
        return bad("must start with /");
    }
    if !path
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte))
    {
        return bad("may only hold letters, digits and - . _ ~ /");
    }
    if path == "/" {
        return Ok(());
    }
    if path.ends_with('/') {
        return bad("must not end with /");
    }
    if path
        .strip_prefix('/')
        .unwrap_or(path)
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return bad("must not have an empty, . or .. segment");
    }
    Ok(())
}

/// Checks that a token can travel in a header and be written to a file.
pub(super) fn check_token(token: &str) -> Result<(), SeleniumBaseError> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(SeleniumBaseError::invalid_config(
            "the MCP token must be one non-empty word of printable characters, with no spaces",
        ));
    }
    Ok(())
}

/// The SHA-256 of `text`. Tokens are compared by their digests, so the
/// comparison takes the same time whatever the token is and whatever its length.
pub(super) fn digest(text: &str) -> [u8; 32] {
    let hash = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    let mut out = [0_u8; 32];
    out.copy_from_slice(hash.as_ref());
    out
}

/// Whether two digests are equal, in time that does not depend on where they differ.
pub(super) fn same_digest(left: &[u8; 32], right: &[u8; 32]) -> bool {
    use subtle::ConstantTimeEq as _;

    left[..].ct_eq(&right[..]).into()
}

/// The credential of an `Authorization: Bearer` header.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}

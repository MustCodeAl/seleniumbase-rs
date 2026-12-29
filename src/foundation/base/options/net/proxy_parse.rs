//! Canonical proxy URL parsing, redaction, and formatting primitives.
//!
//! Shared by [`Proxy`](crate::base::net::Proxy),
//! [`ProxyAddress`](crate::base::options::ProxyAddress),
//! [`PacUrl`](crate::base::options::PacUrl), and credential redaction so the
//! crate maintains one scheme/login/host/port parser.

use crate::error::SeleniumBaseError;

/// How a browser talks to its proxy server.
///
/// The text before `://` in a proxy address; an address without one is an HTTP
/// proxy, as in Python SeleniumBase.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ProxyScheme {
    /// A plain HTTP proxy, the default.
    #[default]
    Http,
    /// An HTTP proxy that the browser reaches over TLS.
    Https,
    /// A SOCKS version 4 proxy.
    Socks4,
    /// A SOCKS version 5 proxy.
    Socks5,
    /// A SOCKS version 5 proxy that resolves host names itself.
    Socks5h,
}

impl ProxyScheme {
    /// The scheme as it is written in an address.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks4 => "socks4",
            Self::Socks5 => "socks5",
            Self::Socks5h => "socks5h",
        }
    }

    /// Whether it is one of the SOCKS schemes.
    #[must_use]
    pub const fn is_socks(self) -> bool {
        matches!(self, Self::Socks4 | Self::Socks5 | Self::Socks5h)
    }

    /// Parses a known proxy scheme name (case-insensitively).
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            "socks4" => Some(Self::Socks4),
            "socks5" => Some(Self::Socks5),
            "socks5h" => Some(Self::Socks5h),
            _ => None,
        }
    }
}

/// Splits the `user:password@` login off `text`, which is a proxy address or the
/// URL of a PAC file (`has_path`), and returns it with `text` without the login.
///
/// The login may come first (`user:pass@http://host/x.pac`, `user:pass@host:1`)
/// or sit in the authority of a URL (`http://user:pass@host/x.pac`).
pub(crate) fn split_login(text: &str, has_path: bool) -> (Option<&str>, String) {
    let scheme_end = text.find("://");
    if let (Some(at), Some(scheme)) = (text.find('@'), scheme_end)
        && at < scheme
    {
        return (Some(&text[..at]), text[at + 1..].to_owned());
    }
    let start = scheme_end.map_or(0, |scheme| scheme + 3);
    let end = if has_path {
        text[start..]
            .find('/')
            .map_or(text.len(), |slash| start + slash)
    } else {
        text.len()
    };
    match text[start..end].rfind('@') {
        Some(at) => {
            let at = start + at;
            (
                Some(&text[start..at]),
                format!("{}{}", &text[..start], &text[at + 1..]),
            )
        }
        None => (None, text.to_owned()),
    }
}

/// `text` with the password of its login hidden (`user:***@`), for an error
/// message or a log.
pub(crate) fn redact_login(text: &str, has_path: bool) -> String {
    let (login, rest) = split_login(text, has_path);
    let Some(login) = login else {
        return rest;
    };
    let shown = format!("{}:***@", login.split(':').next().unwrap_or_default());
    if text.starts_with(login) && text[login.len()..].starts_with('@') {
        return format!("{shown}{rest}");
    }
    match rest.split_once("://") {
        Some((scheme, host)) => format!("{scheme}://{shown}{host}"),
        None => format!("{shown}{rest}"),
    }
}

/// `url` with any `user:password@` removed, for showing in a log or to a
/// browser plugin.
pub(crate) fn without_credentials(url: &str) -> String {
    split_login(url, /* has_path = */ true).1
}

/// `user:password` as a strict pair (non-empty user, explicit `:`), or `None`.
pub(crate) fn parse_strict_credentials(login: &str) -> Option<(String, String)> {
    let (user, password) = login.split_once(':')?;
    (!user.is_empty()).then(|| (user.to_owned(), password.to_owned()))
}

/// `user[:password]` as a lenient pair (missing `:` becomes an empty password).
pub(crate) fn parse_lenient_credentials(login: &str) -> (String, String) {
    let (user, pass) = login.split_once(':').unwrap_or((login, ""));
    (user.to_owned(), pass.to_owned())
}

/// Validates and splits a `host:port` authority (plain hostname, IPv4, or
/// bracketed IPv6, with port `1..=65535`).
pub(crate) fn parse_host_port(address: &str) -> Option<(&str, u16)> {
    let address = address.strip_suffix('/').unwrap_or(address);
    let (host, port) = address.rsplit_once(':')?;
    let plain_host = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    let ipv6_host = host.len() > 2
        && host.starts_with('[')
        && host.ends_with(']')
        && host[1..host.len() - 1]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'));
    if !plain_host && !ipv6_host {
        return None;
    }
    let port = port
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| port.parse::<u16>().ok())
        .flatten()
        .filter(|port| *port != 0)?;
    Some((host, port))
}

/// Leniently splits `[scheme://][user[:pass]@]server` for [`Proxy`](crate::base::net::Proxy).
pub(crate) fn parse_lenient_proxy(
    spec: &str,
) -> Result<(String, Option<(String, String)>), SeleniumBaseError> {
    let (login, rest) = split_login(spec, /* has_path = */ false);
    let credentials = login.map(parse_lenient_credentials);
    let (scheme, host) = match rest.split_once("://") {
        Some((scheme, host)) => (Some(scheme), host),
        None => (None, rest.as_str()),
    };
    if host.trim().is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "a proxy needs a server, such as host:port",
        ));
    }
    let server = scheme.map_or_else(|| host.to_owned(), |scheme| format!("{scheme}://{host}"));
    Ok((server, credentials))
}

/// Formats `[scheme://][user[:pass]@]host:port` from a credential-free `server`
/// and optional credentials.
pub(crate) fn format_proxy_spec(server: &str, credentials: Option<(&str, &str)>) -> String {
    let Some((user, pass)) = credentials else {
        return server.to_owned();
    };
    let auth = if pass.is_empty() {
        user.to_owned()
    } else {
        format!("{user}:{pass}")
    };
    match server.split_once("://") {
        Some((scheme, host)) => format!("{scheme}://{auth}@{host}"),
        None => format!("{auth}@{server}"),
    }
}

//! The proxy a browser uses.

use serde::{Deserialize, Serialize};

use super::ProxyBypassList;
use crate::base::net::Proxy;
use crate::error::SeleniumBaseError;

/// The proxy of a browser: the server, a proxy auto-config script, and the hosts that skip
/// the proxy.
///
/// Both engines read it, so it belongs to the [`BrowserSettings`] they share.
///
/// [`BrowserSettings`]: super::BrowserSettings
#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProxySettings {
    /// The proxy server, written `[scheme://][user:password@]host:port` (`--proxy`,
    /// `SB_PROXY`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// A proxy auto-config script the browser fetches to choose its proxy
    /// (`--proxy-pac-url`, `SB_PROXY_PAC_URL`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pac_url: Option<String>,
    /// Hosts that skip the proxy (`--proxy-bypass-list`, `SB_PROXY_BYPASS_LIST`).
    #[serde(skip_serializing_if = "ProxyBypassList::is_empty")]
    pub bypass_list: ProxyBypassList,
}

impl ProxySettings {
    /// Creates settings targeting `proxy` with no PAC URL and an empty bypass list.
    #[must_use]
    pub fn from_proxy(proxy: &Proxy) -> Self {
        Self {
            server: Some(proxy.to_spec()),
            pac_url: None,
            bypass_list: ProxyBypassList::default(),
        }
    }

    /// Parses [`server`](Self::server) into the canonical [`Proxy`] value when set.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when
    /// `server` is set to an empty or unparseable proxy specification.
    pub fn parsed_server(&self) -> Result<Option<Proxy>, SeleniumBaseError> {
        self.server.as_deref().map(Proxy::parse).transpose()
    }
}

// Written by hand: the server and the script's address may carry a password.
impl std::fmt::Debug for ProxySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::base::options::without_credentials;
        f.debug_struct("ProxySettings")
            .field("server", &self.server.as_deref().map(without_credentials))
            .field("pac_url", &self.pac_url.as_deref().map(without_credentials))
            .field("bypass_list", &self.bypass_list)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_proxy_and_parsed_server_round_trip_with_redacted_debug() {
        let proxy = Proxy::parse("http://alice:s3cret@proxy.example.com:8080").unwrap();
        let settings = ProxySettings::from_proxy(&proxy);
        assert_eq!(settings.parsed_server().unwrap(), Some(proxy));
        assert!(!format!("{settings:?}").contains("s3cret"));

        let empty = ProxySettings::default();
        assert_eq!(empty.parsed_server().unwrap(), None);

        let invalid = ProxySettings {
            server: Some("user:pass@".to_owned()),
            ..ProxySettings::default()
        };
        assert!(invalid.parsed_server().is_err());
    }
}

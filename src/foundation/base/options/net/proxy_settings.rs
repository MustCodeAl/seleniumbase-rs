//! The proxy a browser uses.

use serde::{Deserialize, Serialize};

use super::proxy::{ProxyAddress, ProxyBypassList};
use super::tls::ProxyPreset;
use crate::base::net::Proxy;
use crate::error::SeleniumBaseError;

/// The proxy of a browser: the server, a proxy auto-config script, the hosts that skip
/// the proxy, and an optional intercepting proxy preset.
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
    /// Optional intercepting proxy preset (`--proxy-preset`, `SB_PROXY_PRESET`).
    ///
    /// Supplies the preset's default server when [`server`](Self::server) is unset and
    /// `<-loopback>` when [`bypass_list`](Self::bypass_list) is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<ProxyPreset>,
}

impl ProxySettings {
    /// Creates settings targeting `proxy` with no PAC URL and an empty bypass list.
    #[must_use]
    pub fn from_proxy(proxy: &Proxy) -> Self {
        Self {
            server: Some(proxy.to_spec()),
            pac_url: None,
            bypass_list: ProxyBypassList::default(),
            preset: None,
        }
    }

    /// Returns the effective proxy server specification: explicit [`server`](Self::server),
    /// or the default listener URL of [`preset`](Self::preset) when set.
    #[must_use]
    pub fn effective_server(&self) -> Option<&str> {
        self.server
            .as_deref()
            .or_else(|| self.preset.map(ProxyPreset::default_server))
    }

    /// Returns the effective Chromium `--proxy-bypass-list` value: explicit
    /// [`bypass_list`](Self::bypass_list), or `<-loopback>` when [`preset`](Self::preset) is set.
    #[must_use]
    pub fn effective_bypass_chrome_value(&self) -> Option<String> {
        self.bypass_list.to_chrome_value().or_else(|| {
            self.preset
                .map(|preset| preset.bypass_list_override().to_owned())
        })
    }

    /// Returns the effective [`ProxyBypassList`], falling back to the preset's `<-loopback>`
    /// override when [`bypass_list`](Self::bypass_list) is empty.
    #[must_use]
    pub fn effective_bypass_list(&self) -> ProxyBypassList {
        if !self.bypass_list.is_empty() {
            return self.bypass_list.clone();
        }
        self.preset
            .map(ProxyPreset::proxy_bypass_list)
            .unwrap_or_default()
    }

    /// Parses [`effective_server`](Self::effective_server) into the canonical [`Proxy`] value when set.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when
    /// `server` is set to an empty or unparseable proxy specification.
    pub fn parsed_server(&self) -> Result<Option<Proxy>, SeleniumBaseError> {
        self.effective_server().map(Proxy::parse).transpose()
    }

    /// Parses [`effective_server`](Self::effective_server) into a strictly validated
    /// [`ProxyAddress`] when set.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when
    /// the effective server fails [`ProxyAddress`] validation.
    pub fn parsed_address(&self) -> Result<Option<ProxyAddress>, SeleniumBaseError> {
        self.effective_server()
            .map(str::parse::<ProxyAddress>)
            .transpose()
    }
}

impl ProxyPreset {
    /// Returns [`ProxySettings`] preconfigured with this preset's server and loopback override.
    #[must_use]
    pub fn proxy_settings(self) -> ProxySettings {
        ProxySettings::from(self)
    }
}

impl From<ProxyPreset> for ProxySettings {
    fn from(preset: ProxyPreset) -> Self {
        Self {
            server: Some(preset.default_server().to_owned()),
            pac_url: None,
            bypass_list: preset.proxy_bypass_list(),
            preset: Some(preset),
        }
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
            .field("preset", &self.preset)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_proxy_and_parsed_server_round_trip_with_redacted_debug() {
        let proxy =
            Proxy::parse("http://alice:s3cret@proxy.example.com:8080").expect("valid proxy");
        let settings = ProxySettings::from_proxy(&proxy);
        assert_eq!(
            settings.parsed_server().expect("valid parsed server"),
            Some(proxy)
        );
        assert_eq!(
            settings
                .parsed_address()
                .expect("valid parsed address")
                .map(|address| address.chrome_server()),
            Some("proxy.example.com:8080".to_owned())
        );
        assert!(!format!("{settings:?}").contains("s3cret"));

        let empty = ProxySettings::default();
        assert_eq!(empty.parsed_server().expect("empty parsed server"), None);
        assert_eq!(empty.parsed_address().expect("empty parsed address"), None);

        let invalid = ProxySettings {
            server: Some("user:pass@".to_owned()),
            ..ProxySettings::default()
        };
        assert!(invalid.parsed_server().is_err());
    }
}

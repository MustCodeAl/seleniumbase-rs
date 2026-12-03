//! Isolated browser context options and routes.

#[cfg(not(feature = "plugins"))]
use crate::error::SeleniumBaseError;
#[cfg(feature = "plugins")]
use crate::error::{ErrorKind, SeleniumBaseError};

use super::launch::Proxy;

/// Builds [`ContextOptions`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextOptionsBuilder {
    proxy: Option<Proxy>,
    bypass: Vec<String>,
}

impl ContextOptionsBuilder {
    /// A builder with no proxy configured.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Routes every tab of the context through `proxy`.
    #[must_use]
    pub fn proxy(mut self, proxy: Proxy) -> Self {
        self.proxy = Some(proxy);
        self
    }

    /// Adds a host that skips the proxy, such as `*.internal.example.com`.
    #[must_use]
    pub fn bypass(mut self, host: impl Into<String>) -> Self {
        self.bypass.push(host.into());
        self
    }

    /// Checks the values and builds the [`ContextOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if the options are contradictory.
    pub fn build(self) -> Result<ContextOptions, SeleniumBaseError> {
        Ok(ContextOptions {
            proxy: self.proxy,
            bypass: self.bypass,
        })
    }
}

/// How a `BrowserContext` is set up.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::{ContextOptions, Proxy};
///
/// # fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let options = ContextOptions::new()
///     .proxy(Proxy::parse("alice:s3cret@proxy.example.com:8080")?)
///     .bypass("*.internal.example.com");
/// assert!(!format!("{options:?}").contains("s3cret"));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextOptions {
    proxy: Option<Proxy>,
    bypass: Vec<String>,
}

impl ContextOptions {
    /// Default options: no proxy.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a [`ContextOptionsBuilder`] starting with no proxy or bypass hosts.
    #[must_use]
    pub fn builder() -> ContextOptionsBuilder {
        ContextOptionsBuilder::default()
    }

    /// Converts these options into a builder for modification.
    #[must_use]
    pub fn into_builder(self) -> ContextOptionsBuilder {
        ContextOptionsBuilder {
            proxy: self.proxy,
            bypass: self.bypass,
        }
    }

    /// Routes every tab of the context through `proxy`, whatever the rest of
    /// the browser uses. A proxy with a username and password is answered
    /// automatically, for this context's tabs only.
    #[must_use]
    pub fn proxy(mut self, proxy: Proxy) -> Self {
        self.proxy = Some(proxy);
        self
    }

    /// Hosts that skip the proxy, such as `*.internal.example.com`. Repeat for
    /// several.
    #[must_use]
    pub fn bypass(mut self, host: impl Into<String>) -> Self {
        self.bypass.push(host.into());
        self
    }

    /// Returns the proxy server address, if configured.
    #[must_use]
    pub fn proxy_server(&self) -> Option<&str> {
        self.proxy.as_ref().map(Proxy::server)
    }

    /// Returns the full proxy configuration (with credentials), if any.
    pub(crate) fn proxy_config(&self) -> Option<&Proxy> {
        self.proxy.as_ref()
    }

    /// Returns the list of hosts that bypass the proxy.
    #[must_use]
    pub fn bypass_hosts(&self) -> &[String] {
        &self.bypass
    }
}

/// How plugins see the options of a context (feature `plugins`).
#[cfg(feature = "plugins")]
impl ContextOptions {
    /// The settings `before_context` shows the plugins: the proxy as its server
    /// only, so a password in the options is not shown to them.
    pub(super) fn settings(&self) -> seleniumbase_rs_plugin::ContextSettings {
        let mut settings = seleniumbase_rs_plugin::ContextSettings::new();
        settings.proxy = self.proxy.as_ref().map(|proxy| proxy.server().to_owned());
        settings.bypass.clone_from(&self.bypass);
        settings
    }

    /// These options with the settings the plugins returned. A proxy they left
    /// as it was keeps its password.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when a plugin set a proxy that
    /// cannot be parsed.
    pub(super) fn with_settings(
        mut self,
        settings: seleniumbase_rs_plugin::ContextSettings,
    ) -> Result<Self, SeleniumBaseError> {
        if settings.proxy.as_deref() != self.proxy.as_ref().map(Proxy::server) {
            self.proxy = settings
                .proxy
                .as_deref()
                .map(Proxy::parse)
                .transpose()
                .map_err(|error| {
                    // The proxy itself is not shown: it may carry a password.
                    SeleniumBaseError::new(
                        ErrorKind::InvalidConfig(format!(
                            "the proxy a plugin set for a context is not valid ({error:#})"
                        )),
                        error,
                    )
                })?;
        }
        self.bypass = settings.bypass;
        Ok(self)
    }

    /// The options for a context a plugin asked a browser handle to make.
    ///
    /// # Errors
    ///
    /// As [`with_settings`](Self::with_settings).
    pub(super) fn from_settings(
        settings: seleniumbase_rs_plugin::ContextSettings,
    ) -> Result<Self, SeleniumBaseError> {
        Self::default().with_settings(settings)
    }
}

/// The proxy a context routes its tabs through, and the hosts that skip it.
///
/// Kept by the browser so that plain HTTP requests made on behalf of a tab can
/// take the same route. Its `Debug` output never shows the credentials.
#[derive(Debug, Clone)]
pub struct ContextRoute {
    /// The proxy the context's tabs go through.
    pub proxy: Proxy,
    /// The hosts that skip the proxy.
    pub bypass: Vec<String>,
}

#[cfg(all(test, feature = "plugins"))]
mod settings_tests {
    use seleniumbase_rs_plugin::ContextSettings;

    use crate::sb_cdp::context_options::*;

    fn with_password() -> ContextOptions {
        ContextOptions::new()
            .proxy(Proxy::parse("alice:s3cret@proxy.example:8080").expect("a valid proxy"))
            .bypass("*.internal.example")
    }

    #[test]
    fn plugins_see_the_proxy_server_and_never_its_password() {
        let settings = with_password().settings();

        assert_eq!(settings.proxy.as_deref(), Some("proxy.example:8080"));
        assert_eq!(settings.bypass, ["*.internal.example"]);
        assert!(!format!("{settings:?}").contains("s3cret"));
    }

    #[test]
    fn settings_left_alone_keep_the_proxys_password() {
        let options = with_password();

        let back = options
            .clone()
            .with_settings(options.settings())
            .expect("unchanged settings");

        assert_eq!(back, options);
        assert!(back.proxy.as_ref().is_some_and(Proxy::has_credentials));
    }

    #[test]
    fn a_proxy_a_plugin_sets_replaces_the_options_and_a_broken_one_is_an_error() {
        let settings = ContextSettings::new()
            .proxy("socks5://bob:pw@10.0.0.1:1080")
            .bypass(["a.example"]);

        let options = ContextOptions::from_settings(settings).expect("a valid proxy");

        let proxy = options.proxy.as_ref().expect("the proxy");
        assert_eq!(proxy.server(), "socks5://10.0.0.1:1080");
        assert_eq!(proxy.credentials(), Some(("bob", "pw")));
        assert_eq!(options.bypass, ["a.example"]);

        let error = ContextOptions::from_settings(ContextSettings::new().proxy("user:pass@"))
            .expect_err("a proxy that cannot be parsed");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{error:?}"
        );
    }

    #[test]
    fn a_plugin_can_remove_the_proxy() {
        let mut settings = with_password().settings();
        settings.proxy = None;

        let options = with_password().with_settings(settings).expect("no proxy");

        assert!(options.proxy.is_none());
    }
}

#[cfg(test)]
mod builder_tests {
    use crate::sb_cdp::context_options::*;

    #[test]
    fn context_options_builder_defaults() {
        let options = ContextOptionsBuilder::new().build().expect("valid");
        assert!(options.proxy_server().is_none());
        assert_eq!(options.bypass_hosts(), [] as [String; 0]);
    }
}

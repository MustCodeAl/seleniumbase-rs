//! Logging in to a proxy from a WebDriver session.
//!
//! Chrome and Edge read no login from `--proxy-server`, and chromedriver has no
//! command to answer a proxy's password prompt. Python SeleniumBase solves it
//! with a generated browser extension, which Chrome now refuses to load from
//! the command line. This crate answers the prompt over the browser's DevTools
//! endpoint instead: the session's capabilities name it
//! (`goog:chromeOptions.debuggerAddress`, `ms:edgeOptions.debuggerAddress`),
//! and a [`ProxyAuthSidecar`] attaches to it, turns `Fetch` on in every tab and
//! answers the proxy's `407` with the login (`sb_cdp::Browser::connect_answering_proxy`).
//! The credentials go to a prompt that says it comes from a proxy and to nothing
//! else: a website's own `401` is left alone.
//!
//! A remote WebDriver server does not share its browser's DevTools endpoint, so
//! a proxy with a login is refused there before anything starts.

use std::net::IpAddr;

use futures_util::StreamExt as _;
use serde::Serialize;
use serde_json::Value;
use thirtyfour::bidi::events::AuthRequired;
use thirtyfour::bidi::modules::network::{
    AuthAction, AuthCredentials, InterceptGuard, InterceptPhase,
};
use thirtyfour::bidi::{BiDi, BidiCommand, Empty, RequestId};
use tokio::task::JoinHandle;

use crate::base::config::BrowserConfig;
use crate::base::kind::Browser;
use crate::base::options::{PacUrl, ProxyAddress};
use crate::error::SeleniumBaseError;
use crate::sb_cdp;

/// W3C BiDi `network.continueWithAuth` wire command with `camelCase` action
/// tagging (`"provideCredentials"`), working around thirtyfour 0.38.3's
/// `rename_all = "lowercase"` serialization bug (`"providecredentials"`).
#[derive(Clone, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(crate) enum AuthActionWire {
    ProvideCredentials { credentials: AuthCredentials },
    Cancel,
    Default,
}

impl std::fmt::Debug for AuthActionWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProvideCredentials { .. } => f
                .debug_struct("ProvideCredentials")
                .field("credentials", &"<redacted>")
                .finish(),
            Self::Cancel => f.write_str("Cancel"),
            Self::Default => f.write_str("Default"),
        }
    }
}

impl From<AuthAction> for AuthActionWire {
    fn from(action: AuthAction) -> Self {
        match action {
            AuthAction::ProvideCredentials { credentials } => {
                Self::ProvideCredentials { credentials }
            }
            AuthAction::Cancel => Self::Cancel,
            AuthAction::Default => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ContinueWithAuthWire {
    pub(crate) request: RequestId,
    #[serde(flatten)]
    pub(crate) action: AuthActionWire,
}

impl BidiCommand for ContinueWithAuthWire {
    const METHOD: &'static str = "network.continueWithAuth";
    type Returns = Empty;
}

/// The proxy's user name and password.
pub(crate) type Credentials = (String, String);

/// Why a remote grid cannot be given a proxy with a login.
pub(crate) const REMOTE_GRID_LOGIN: &str = "a proxy with a username and password needs a browser \
     this machine starts: a remote WebDriver server does not share the browser's DevTools \
     endpoint; use the grid's proxy capability (--cap-string) or a proxy without a login";

/// The capability keys under which a Chromium driver reports the DevTools
/// address of the browser it started: Chrome's (shared by Brave, Opera,
/// Vivaldi, Comet, Chromium, `cft`, `chs`) and Edge's.
const OPTION_KEYS: [&str; 2] = ["goog:chromeOptions", "ms:edgeOptions"];

/// The proxy login a session of `config` has to answer, or `None` when it
/// needs none.
///
/// Only Chromium browsers (over DevTools) and Firefox (over WebDriver BiDi)
/// take it, from the proxy address, else from the PAC URL.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when the proxy or the PAC URL is not
/// valid, or when the WebDriver server is not on this machine: the message
/// never shows the password.
pub(crate) fn login_for(config: &BrowserConfig) -> Result<Option<Credentials>, SeleniumBaseError> {
    if !config.browser.kind.is_chromium_based() && config.browser.kind != Browser::Firefox {
        return Ok(None);
    }
    let own = |(user, password): (&str, &str)| (user.to_owned(), password.to_owned());
    let proxy = config
        .browser
        .proxy
        .server
        .as_deref()
        .map(str::parse::<ProxyAddress>)
        .transpose()?
        .and_then(|proxy| proxy.credentials().map(own));
    let credentials = match proxy {
        Some(credentials) => Some(credentials),
        None => config
            .browser
            .proxy
            .pac_url
            .as_deref()
            .map(str::parse::<PacUrl>)
            .transpose()?
            .and_then(|pac| pac.credentials().map(own)),
    };
    let Some(credentials) = credentials else {
        return Ok(None);
    };
    if config.is_default_webdriver_url() || server_is_local(&config.session.webdriver_url()) {
        Ok(Some(credentials))
    } else {
        Err(SeleniumBaseError::invalid_config(REMOTE_GRID_LOGIN))
    }
}

/// Whether a WebDriver server at `url` runs on this machine, and so shares its
/// browser's DevTools endpoint.
fn server_is_local(url: &str) -> bool {
    let parsed = reqwest::Url::parse(url)
        .ok()
        .filter(|parsed| parsed.host_str().is_some())
        // `localhost:4444` has no scheme: the parser takes `localhost` for one.
        .or_else(|| reqwest::Url::parse(&format!("http://{url}")).ok());
    let Some(host) = parsed.as_ref().and_then(reqwest::Url::host_str) else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The `host:port` of the browser's DevTools endpoint, from the capabilities
/// the driver reported for the new session.
pub(crate) fn debugger_address(capabilities: &Value) -> Option<String> {
    OPTION_KEYS.iter().find_map(|key| {
        capabilities[key]["debuggerAddress"]
            .as_str()
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
    })
}

/// `host` and `port` of a `host:port` address (an IPv6 host may be in
/// brackets).
fn split_address(address: &str) -> Option<(&str, u16)> {
    let address = address
        .trim()
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let (host, port) = address.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty()).then_some(())?;
    Some((host, port.parse().ok()?))
}

enum ProxyAuthBackend {
    Cdp(sb_cdp::Browser),
    Bidi {
        intercept: InterceptGuard,
        task: JoinHandle<()>,
    },
}

/// A DevTools or WebDriver BiDi client attached beside a WebDriver session,
/// which answers the browser's proxy prompts (`407`) for as long as it lives.
///
/// Every request of every tab passes through the client while it is attached,
/// so it is closed with the session ([`close`](Self::close)); dropping it
/// closes its connection too, and the browser lets the requests it held go.
pub(crate) struct ProxyAuthSidecar {
    backend: ProxyAuthBackend,
}

impl ProxyAuthSidecar {
    /// Attaches to the browser at `debugger_address` and answers its proxy
    /// prompts with `credentials`.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) when the address is not `host:port` or
    /// the browser does not answer there. The message never shows the
    /// credentials.
    pub(crate) async fn attach(
        debugger_address: &str,
        credentials: Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        let Some((host, port)) = split_address(debugger_address) else {
            return Err(SeleniumBaseError::cdp_driver(format!(
                "the browser's DevTools address {debugger_address:?} is not host:port, so its \
                 proxy cannot be logged in to"
            )));
        };
        let browser = sb_cdp::Browser::connect_answering_proxy(host, port, credentials)
            .await
            .map_err(|error| {
                SeleniumBaseError::cdp_driver(format!(
                    "the proxy login could not use the browser's DevTools endpoint at \
                     {debugger_address}: {error:#}"
                ))
                .with_source(error)
            })?;
        Ok(Self {
            backend: ProxyAuthBackend::Cdp(browser),
        })
    }

    /// Subscribes to WebDriver BiDi `network.authRequired` events and answers
    /// proxy challenges (`407`) via `network.continueWithAuth` without leaking
    /// credentials to origin `401` challenges.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) /
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if subscribing or
    /// registering the auth intercept fails. The message never shows the
    /// credentials.
    pub(crate) async fn attach_bidi(
        bidi: BiDi,
        credentials: Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        // Subscribe before adding the intercept so early 407 challenges are never missed.
        let mut events = bidi.subscribe::<AuthRequired>().await?;
        let intercept = bidi
            .network()
            .add_intercept(vec![InterceptPhase::AuthRequired], None)
            .await?;
        let worker_bidi = bidi;
        let (username, password) = credentials;
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if !event.is_blocked {
                    continue;
                }
                let action = if event.response.status == 407 {
                    AuthActionWire::ProvideCredentials {
                        credentials: AuthCredentials::basic(username.clone(), password.clone()),
                    }
                } else {
                    // Never send proxy credentials to an origin 401 challenge.
                    AuthActionWire::Default
                };
                if let Err(error) = worker_bidi
                    .send(ContinueWithAuthWire {
                        request: event.request.id,
                        action,
                    })
                    .await
                {
                    tracing::debug!(%error, status = event.response.status, "BiDi continueWithAuth failed");
                }
            }
        });
        Ok(Self {
            backend: ProxyAuthBackend::Bidi { intercept, task },
        })
    }

    /// Detaches from the browser. Says so in the log when the connection had
    /// ended before the session did, since the proxy was not answered after
    /// that.
    pub(crate) async fn close(self) {
        match self.backend {
            ProxyAuthBackend::Cdp(browser) => {
                if !browser.is_connected() {
                    tracing::warn!(
                        "the proxy login lost its connection to the browser before the session ended; \
                         the proxy's password prompts were not answered after that"
                    );
                }
                // Only a connection is closed: the browser is chromedriver's.
                if let Err(error) = browser.close().await {
                    tracing::debug!(%error, "proxy auth CDP connection close failed");
                }
            }
            ProxyAuthBackend::Bidi { intercept, task } => {
                task.abort();
                if let Err(error) = intercept.remove().await {
                    tracing::debug!(%error, "proxy auth BiDi intercept removal failed");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::base::kind::Browser;

    const PASSWORD: &str = "s3cret-proxy-password";

    fn login() -> BrowserConfig {
        BrowserConfig::builder()
            .proxy(format!("alice:{PASSWORD}@proxy.test:8080"))
            .build()
            .expect("a valid config")
    }

    #[test]
    fn the_address_is_read_from_chrome_options() {
        let capabilities = json!({
            "browserName": "chrome",
            "goog:chromeOptions": { "debuggerAddress": "localhost:51234" },
        });
        assert_eq!(
            debugger_address(&capabilities).as_deref(),
            Some("localhost:51234")
        );
    }

    #[test]
    fn the_address_is_read_from_edge_options() {
        let capabilities = json!({
            "browserName": "MicrosoftEdge",
            "ms:edgeOptions": { "debuggerAddress": "localhost:9333" },
        });
        assert_eq!(
            debugger_address(&capabilities).as_deref(),
            Some("localhost:9333")
        );
    }

    #[test]
    fn opera_uses_chromium_proxy_auth_and_goog_chrome_options_debugger_address() {
        let opera = login()
            .into_builder()
            .browser(Browser::Opera)
            .build()
            .expect("a valid opera config");
        assert_eq!(
            login_for(&opera).expect("valid"),
            Some(("alice".to_owned(), PASSWORD.to_owned()))
        );
        let capabilities = json!({
            "browserName": "chrome",
            "goog:chromeOptions": { "debuggerAddress": "127.0.0.1:49200" },
        });
        assert_eq!(
            debugger_address(&capabilities).as_deref(),
            Some("127.0.0.1:49200")
        );
    }

    #[test]
    fn a_driver_that_names_no_address_gives_none() {
        assert_eq!(debugger_address(&json!({})), None);
        assert_eq!(debugger_address(&json!({ "goog:chromeOptions": {} })), None);
        assert_eq!(
            debugger_address(&json!({ "goog:chromeOptions": { "debuggerAddress": "" } })),
            None
        );
        assert_eq!(
            debugger_address(&json!({ "goog:chromeOptions": { "debuggerAddress": 9222 } })),
            None
        );
        assert_eq!(debugger_address(&Value::Null), None);
    }

    #[test]
    fn addresses_split_into_host_and_port() {
        assert_eq!(split_address("localhost:9222"), Some(("localhost", 9222)));
        assert_eq!(split_address("127.0.0.1:1"), Some(("127.0.0.1", 1)));
        assert_eq!(split_address("[::1]:9222"), Some(("::1", 9222)));
        assert_eq!(
            split_address("http://localhost:9222/"),
            Some(("localhost", 9222))
        );
        assert_eq!(split_address("localhost"), None);
        assert_eq!(split_address("localhost:port"), None);
        assert_eq!(split_address(":9222"), None);
        assert_eq!(split_address("localhost:70000"), None);
    }

    #[test]
    fn a_chromium_session_with_a_proxy_login_wants_the_sidecar() {
        for browser in [Browser::Chrome, Browser::Edge, Browser::Brave] {
            let mut config = login();
            config.browser.kind = browser;
            assert_eq!(
                login_for(&config).expect("valid"),
                Some(("alice".to_owned(), PASSWORD.to_owned())),
                "{browser}"
            );
        }
    }

    #[test]
    fn a_pac_file_with_a_login_counts_too() {
        let config = BrowserConfig::builder()
            .proxy_pac_url("pac-user:pac-pass@http://pac.test/p.pac")
            .build()
            .expect("a valid config");
        assert_eq!(
            login_for(&config).expect("valid"),
            Some(("pac-user".to_owned(), "pac-pass".to_owned()))
        );
    }

    #[test]
    fn the_proxys_login_wins_over_the_pac_files() {
        let config = login()
            .into_builder()
            .proxy_pac_url("pac-user:pac-pass@http://pac.test/p.pac")
            .build()
            .expect("a valid config");
        assert_eq!(
            login_for(&config).expect("valid").map(|(user, _)| user),
            Some("alice".to_owned())
        );
    }

    #[test]
    fn a_proxy_without_a_login_or_no_proxy_wants_nothing() {
        assert_eq!(login_for(&BrowserConfig::default()).expect("valid"), None);
        let plain = BrowserConfig::builder()
            .proxy("proxy.test:8080")
            .build()
            .expect("a valid config");
        assert_eq!(login_for(&plain).expect("valid"), None);
        let pac = BrowserConfig::builder()
            .proxy_pac_url("http://pac.test/p.pac")
            .build()
            .expect("a valid config");
        assert_eq!(login_for(&pac).expect("valid"), None);
    }

    #[test]
    fn firefox_with_a_proxy_login_wants_the_sidecar_and_other_non_chromium_browsers_do_not() {
        let mut firefox = login();
        firefox.browser.kind = Browser::Firefox;
        assert_eq!(
            login_for(&firefox).expect("valid"),
            Some(("alice".to_owned(), PASSWORD.to_owned()))
        );
        for browser in [Browser::Safari, Browser::InternetExplorer, Browser::Remote] {
            let mut config = login();
            config.browser.kind = browser;
            assert_eq!(login_for(&config).expect("valid"), None, "{browser}");
        }
    }

    #[test]
    fn a_remote_grid_with_a_login_is_refused_without_the_password() {
        let config = login()
            .into_builder()
            .webdriver_url("http://USER:KEY@hub.browserstack.com/wd/hub")
            .build()
            .expect("a valid config");
        let error = login_for(&config).expect_err("refused").to_string();
        assert!(
            error.contains("needs a browser this machine starts"),
            "{error}"
        );
        assert!(error.contains("--cap-string"), "{error}");
        assert!(
            !error.contains(PASSWORD) && !error.contains("KEY"),
            "{error}"
        );
    }

    #[test]
    fn a_remote_grid_without_a_login_is_fine() {
        let config = BrowserConfig::builder()
            .proxy("proxy.test:8080")
            .webdriver_url("http://hub.example.com:4444/wd/hub")
            .build()
            .expect("a valid config");
        assert_eq!(login_for(&config).expect("valid"), None);
    }

    #[test]
    fn servers_on_this_machine_are_local() {
        for url in [
            "http://localhost:4444",
            "http://localhost:9515/wd/hub",
            "http://127.0.0.1:4444",
            "http://127.0.0.5:4444",
            "http://[::1]:4444",
            "localhost:4444",
            "http://LOCALHOST:4444",
            "http://grid.localhost:4444",
        ] {
            assert!(server_is_local(url), "{url}");
        }
    }

    #[test]
    fn other_servers_are_remote() {
        for url in [
            "http://hub.browserstack.com/wd/hub",
            "https://USER:KEY@ondemand.saucelabs.com:443/wd/hub",
            "http://192.168.1.20:4444",
            "http://localhost.example.com:4444",
            "http://[2001:db8::1]:4444",
            "hub.example.com:4444",
        ] {
            assert!(!server_is_local(url), "{url}");
        }
    }

    #[test]
    fn a_local_server_on_another_port_may_be_given_the_login() {
        let config = login()
            .into_builder()
            .webdriver_url("http://localhost:9515")
            .build()
            .expect("a valid config");
        assert!(login_for(&config).expect("valid").is_some());
    }

    #[test]
    fn an_invalid_proxy_is_refused_without_the_password() {
        let config = BrowserConfig::builder()
            .proxy(format!("alice:{PASSWORD}@proxy.test"))
            .build()
            .expect("a valid config");
        let error = login_for(&config).expect_err("no port").to_string();
        assert!(!error.contains(PASSWORD), "{error}");
    }

    #[tokio::test]
    async fn a_browser_that_does_not_answer_is_an_error_without_the_password() {
        let attached =
            ProxyAuthSidecar::attach("127.0.0.1:1", ("alice".to_owned(), PASSWORD.to_owned()))
                .await;
        let Err(error) = attached else {
            panic!("nothing listens on port 1");
        };
        let message = error.to_string();
        assert!(message.contains("127.0.0.1:1"), "{message}");
        assert!(!message.contains(PASSWORD), "{message}");
    }

    #[tokio::test]
    async fn an_address_that_is_not_host_and_port_is_an_error() {
        let attached =
            ProxyAuthSidecar::attach("nonsense", ("alice".to_owned(), PASSWORD.to_owned())).await;
        let Err(error) = attached else {
            panic!("not an address");
        };
        assert!(error.to_string().contains("not host:port"), "{error}");
    }
}

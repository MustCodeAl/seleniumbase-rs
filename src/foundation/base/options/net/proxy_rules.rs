//! Proxy bypass lists and PAC file URLs.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::base::proxy_parse::{parse_strict_credentials, redact_login, split_login};
use crate::error::SeleniumBaseError;

/// Chromium `--proxy-bypass-list` token that routes loopback traffic through the proxy.
pub const LOOPBACK_BYPASS_OVERRIDE: &str = "<-loopback>";

/// Hosts that the browser reaches directly instead of through the proxy.
///
/// Python SeleniumBase takes it as `--proxy-bypass-list="*.foo.com;localhost"`:
/// host patterns separated by semicolons. Chrome understands the same patterns
/// (`*.foo.com`, `.foo.com`, `10.0.0.0/8`, `<local>` for names without a dot).
/// It only applies to a proxy named with
/// [`proxy`](crate::BrowserConfigBuilder::proxy); a PAC file decides for
/// itself which hosts skip the proxy.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::ProxyBypassList;
///
/// let list: ProxyBypassList = "*.example.com; localhost".parse()?;
/// assert_eq!(list.hosts(), ["*.example.com", "localhost"]);
/// assert_eq!(list.to_chrome_value().as_deref(), Some("*.example.com;localhost"));
/// assert!(ProxyBypassList::default().to_chrome_value().is_none());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ProxyBypassList(Vec<String>);

impl ProxyBypassList {
    /// A list of `hosts`. Each is trimmed and empty ones are dropped.
    ///
    /// # Errors
    ///
    /// Returns an error if a host contains a semicolon, a comma or whitespace,
    /// which Chrome would read as two entries.
    pub fn try_new(
        hosts: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, SeleniumBaseError> {
        let mut list = Vec::new();
        for host in hosts {
            let host = host.as_ref().trim();
            if host.is_empty() {
                continue;
            }
            if host.contains([';', ',']) || host.contains(char::is_whitespace) {
                return Err(SeleniumBaseError::parse(
                    host,
                    "one host pattern without semicolons, commas or spaces",
                ));
            }
            list.push(host.to_owned());
        }
        Ok(Self(list))
    }

    /// Creates a bypass list containing Chrome's `<-loopback>` override so loopback traffic
    /// (`127.0.0.1`, `localhost`, `[::1]`) is routed through the configured proxy.
    #[must_use]
    pub fn from_loopback_override() -> Self {
        Self(vec![LOOPBACK_BYPASS_OVERRIDE.to_owned()])
    }

    /// The host patterns.
    #[must_use]
    pub fn hosts(&self) -> &[String] {
        &self.0
    }

    /// Whether no host skips the proxy.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value of Chrome's `--proxy-bypass-list`, or `None` for an empty list.
    #[must_use]
    pub fn to_chrome_value(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| self.0.join(";"))
    }
}

impl fmt::Display for ProxyBypassList {
    /// Formats as the semicolon-separated text Python takes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(";"))
    }
}

impl FromStr for ProxyBypassList {
    type Err = SeleniumBaseError;

    /// Reads patterns separated by semicolons or commas.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::try_new(text.split([';', ',']))
    }
}

/// The URL of a proxy auto-config (PAC) file, written `[user:password@]URL`.
///
/// Python SeleniumBase takes it as `--proxy-pac-url`. The URL must end in
/// `.pac`; a missing scheme means `http://`. A login may come first
/// (`user:pass@http://host/proxy.pac`) or sit in the URL
/// (`http://user:pass@host/proxy.pac`); either way [`url`](Self::url) has none,
/// since a browser is never given it, and [`Debug`](fmt::Debug) and
/// [`Display`](fmt::Display) hide the password.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::PacUrl;
///
/// let pac: PacUrl = "user:secret@http://pac.example/proxy.pac".parse()?;
/// assert_eq!(pac.url(), "http://pac.example/proxy.pac");
/// assert_eq!(pac.credentials(), Some(("user", "secret")));
/// assert!("http://pac.example/proxy.js".parse::<PacUrl>().is_err());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Eq, PartialEq)]
pub struct PacUrl {
    url: String,
    credentials: Option<(String, String)>,
}

impl PacUrl {
    /// The URL of the PAC file, without a login.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The user name and password, when the address has them.
    #[must_use]
    pub fn credentials(&self) -> Option<(&str, &str)> {
        self.credentials
            .as_ref()
            .map(|(user, password)| (user.as_str(), password.as_str()))
    }

    /// The `network.proxy.*` preferences that make Firefox use the file.
    #[must_use]
    pub fn firefox_preferences(&self) -> Map<String, Value> {
        let mut prefs = Map::new();
        prefs.insert("network.proxy.type".into(), json!(2));
        prefs.insert("network.proxy.autoconfig_url".into(), json!(self.url));
        prefs
    }
}

impl FromStr for PacUrl {
    type Err = SeleniumBaseError;

    /// Reads `[user:password@]URL`.
    ///
    /// # Errors
    ///
    /// Returns an error when the URL does not end in `.pac` (any letter case),
    /// has a scheme other than `http`, `https` or `file`, or the login is not
    /// `user:password`. The password is never part of the message.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let invalid = || {
            SeleniumBaseError::invalid_config(format!(
                "The proxy PAC URL must end with \".pac\": {}",
                redact_login(text, true)
            ))
        };
        let (login, rest) = split_login(text, /* has_path = */ true);
        let credentials = match login {
            Some(login) => Some(parse_strict_credentials(login).ok_or_else(invalid)?),
            None => None,
        };
        let url = if rest.contains("://") {
            rest
        } else {
            format!("http://{rest}")
        };
        let scheme_ok = url.split_once("://").is_some_and(|(scheme, _)| {
            ["http", "https", "file"]
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known))
        });
        if !scheme_ok || !url.to_ascii_lowercase().ends_with(".pac") {
            return Err(invalid());
        }
        Ok(Self { url, credentials })
    }
}

impl fmt::Display for PacUrl {
    /// Writes the URL with `user:***@` in front when there is a login.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((user, _)) = &self.credentials {
            write!(f, "{user}:***@")?;
        }
        f.write_str(&self.url)
    }
}

impl fmt::Debug for PacUrl {
    // By hand: the password must not reach a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PacUrl")
            .field(&format_args!("{self}"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pac_url_is_read_with_or_without_a_login() {
        let cases = [
            (
                "http://pac.example/proxy.pac",
                "http://pac.example/proxy.pac",
                None,
            ),
            (
                "pac.example/proxy.pac",
                "http://pac.example/proxy.pac",
                None,
            ),
            (
                "https://pac.example/a/B.PAC",
                "https://pac.example/a/B.PAC",
                None,
            ),
            ("file:///tmp/proxy.pac", "file:///tmp/proxy.pac", None),
            (
                "user:secret@http://pac.example/proxy.pac",
                "http://pac.example/proxy.pac",
                Some(("user", "secret")),
            ),
            (
                "http://user:secret@pac.example/proxy.pac",
                "http://pac.example/proxy.pac",
                Some(("user", "secret")),
            ),
            (
                "user:secret@pac.example/proxy.pac",
                "http://pac.example/proxy.pac",
                Some(("user", "secret")),
            ),
        ];
        for (text, url, credentials) in cases {
            let pac: PacUrl = text.parse().expect("valid PAC URL");
            assert_eq!(pac.url(), url, "{text}");
            assert_eq!(pac.credentials(), credentials, "{text}");
        }
    }

    #[test]
    fn a_pac_url_must_end_in_pac_and_the_message_hides_the_password() {
        for text in [
            "http://pac.example/proxy.js",
            "http://pac.example/",
            "ftp://pac.example/proxy.pac",
            "user:hunter2@http://pac.example/proxy.js",
            "http://user:hunter2@pac.example/proxy.js",
            "justauser@http://pac.example/proxy.pac",
        ] {
            let error = text
                .parse::<PacUrl>()
                .expect_err("invalid PAC URL must fail")
                .to_string();
            assert!(
                error.contains("The proxy PAC URL must end with \".pac\": "),
                "{text}: {error}"
            );
            assert!(!error.contains("hunter2"), "{error}");
        }
        let error = "user:hunter2@http://pac.example/proxy.js"
            .parse::<PacUrl>()
            .expect_err("non-.pac URL must fail")
            .to_string();
        assert!(
            error.ends_with("user:***@http://pac.example/proxy.js"),
            "{error}"
        );
        let pac: PacUrl = "user:hunter2@pac.example/proxy.pac"
            .parse()
            .expect("valid PAC URL");
        assert!(!format!("{pac:?} {pac}").contains("hunter2"));
    }

    #[test]
    fn firefox_reads_a_pac_file_through_its_autoconfig_url() {
        let pac: PacUrl = "http://pac.example/proxy.pac"
            .parse()
            .expect("valid PAC URL");
        assert_eq!(
            Value::Object(pac.firefox_preferences()),
            json!({
                "network.proxy.type": 2,
                "network.proxy.autoconfig_url": "http://pac.example/proxy.pac",
            })
        );
    }

    #[test]
    fn patterns_split_on_semicolons_and_commas_and_are_trimmed() {
        let list: ProxyBypassList = "*.foo.com; localhost,10.0.0.0/8;;"
            .parse()
            .expect("valid bypass list");
        assert_eq!(list.hosts(), ["*.foo.com", "localhost", "10.0.0.0/8"]);
        assert_eq!(list.to_string(), "*.foo.com;localhost;10.0.0.0/8");
    }

    #[test]
    fn an_empty_list_passes_no_flag() {
        assert!(ProxyBypassList::default().to_chrome_value().is_none());
        assert!(
            "".parse::<ProxyBypassList>()
                .expect("empty bypass list")
                .is_empty()
        );
        assert!(
            " ; "
                .parse::<ProxyBypassList>()
                .expect("blank bypass list")
                .is_empty()
        );
    }

    #[test]
    fn a_pattern_chrome_would_split_in_two_is_refused() {
        assert!(ProxyBypassList::try_new(["a;b"]).is_err());
        assert!(ProxyBypassList::try_new(["a,b"]).is_err());
        assert!(ProxyBypassList::try_new(["a b"]).is_err());
        assert!(ProxyBypassList::try_new(["a", "<local>"]).is_ok());
    }

    #[test]
    fn it_is_written_as_a_plain_list() {
        let list = ProxyBypassList::try_new(["a.com", "b.com"]).expect("valid bypass list");
        assert_eq!(
            serde_json::to_string(&list).expect("serialize bypass list"),
            r#"["a.com","b.com"]"#
        );
        assert_eq!(
            serde_json::from_str::<ProxyBypassList>(r#"["a.com","b.com"]"#)
                .expect("deserialize bypass list"),
            list
        );
    }
}

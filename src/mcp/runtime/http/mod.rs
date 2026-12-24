//! The MCP servers over streamable HTTP, next to stdio.
//!
//! [`serve_http`] runs one of the servers of this crate as an HTTP endpoint, the
//! way `sbrs-mcp --listen ADDR` does. A client connects with the URL the server
//! prints, for example `http://127.0.0.1:8931/mcp`, and speaks MCP's streamable
//! HTTP transport (POST for requests, GET for the server's stream, DELETE to end
//! a session).
//!
//! Three decisions matter more than the rest:
//!
//! - **One browser per MCP session.** Every `initialize` request makes a new
//!   [`Host`], so two clients never share a page, and a session's browser is
//!   closed when the session ends (`DELETE`, the idle timeout or shutdown).
//!   [`HttpOptions::max_sessions`] caps the browsers; over the cap an
//!   `initialize` is answered with HTTP 503.
//! - **Loopback by default, and checked.** A browser on the same machine can be
//!   made to talk to a local server by DNS rebinding, so the `Host` and `Origin`
//!   headers are validated on every request. Listening on another address needs
//!   a bearer token ([`HttpOptions::token`]); a server that is reachable from the
//!   network without one is refused at start.
//! - **The token never travels in argv.** The command line reads it from
//!   `SB_MCP_TOKEN` or a file, and nothing here prints it.

mod gate;
mod server;
mod session;
#[cfg(test)]
mod tests;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

#[cfg(doc)]
use super::host::Host;
use crate::error::SeleniumBaseError;
use gate::{check_path, check_token, is_loopback_ip, parse_authority, parse_origin};

pub use server::{HttpServer, serve_http};

/// The address the server listens on unless told otherwise.
pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8931);

/// The URL path the MCP endpoint is mounted at unless told otherwise.
pub const DEFAULT_PATH: &str = "/mcp";

/// How many MCP sessions, and so browsers, the server holds unless told otherwise.
pub const DEFAULT_MAX_SESSIONS: usize = 4;

/// How long a session may stay silent before the server ends it.
pub const DEFAULT_IDLE: Duration = Duration::from_mins(15);

/// The environment variable `sbrs-mcp` reads the bearer token from.
pub const TOKEN_VAR: &str = "SB_MCP_TOKEN";

/// How the HTTP server listens and whom it lets in.
///
/// The defaults are the safe ones: loopback, a token required, no extra origins.
/// [`validate`](Self::validate) says whether a value may be served at all.
///
/// The token is never written by `Debug`.
#[derive(Clone)]
#[non_exhaustive]
pub struct HttpOptions {
    /// Where to listen. Port 0 picks a free port; see [`HttpServer::local_addr`].
    pub listen: SocketAddr,
    /// The URL path of the endpoint, such as `/mcp`.
    pub path: String,
    /// The bearer token every request must carry, if any. Required when
    /// `listen` is not a loopback address. Held as a secret: `Debug` never
    /// shows it, and its memory is wiped when it is dropped.
    pub token: Option<secrecy::SecretString>,
    /// Origins, besides the loopback ones, that may send requests, written
    /// `scheme://host[:port]` (or `null`). A request with no `Origin` header is
    /// always let in: only browsers send one.
    pub allow_origins: Vec<String>,
    /// `Host` header values, besides loopback names and the listen address, that
    /// are accepted: a name, optionally with `:port`. A server reached by a
    /// name needs it here.
    pub allow_hosts: Vec<String>,
    /// The most MCP sessions, and so browsers, at one time.
    pub max_sessions: usize,
    /// How long a session may stay silent before it is ended.
    pub idle: Duration,
    /// Whether a loopback listener may run without a bearer token. Off by
    /// default: a token is required on every address, and `sbrs-mcp` makes one
    /// for a loopback listener given none. Only the operator's explicit opt-out
    /// ([`no_token`](HttpOptionsBuilder::no_token)) turns it on, and never for an
    /// address other machines can reach.
    pub allow_no_token: bool,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            listen: DEFAULT_LISTEN,
            path: DEFAULT_PATH.to_owned(),
            token: None,
            allow_origins: Vec::new(),
            allow_hosts: Vec::new(),
            max_sessions: DEFAULT_MAX_SESSIONS,
            idle: DEFAULT_IDLE,
            allow_no_token: false,
        }
    }
}

impl fmt::Debug for HttpOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpOptions")
            .field("listen", &self.listen)
            .field("path", &self.path)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("allow_origins", &self.allow_origins)
            .field("allow_hosts", &self.allow_hosts)
            .field("max_sessions", &self.max_sessions)
            .field("idle", &self.idle)
            .field("allow_no_token", &self.allow_no_token)
            .finish()
    }
}

impl HttpOptions {
    /// Starts building options from the defaults: loopback on port 8931, the
    /// path `/mcp`, no token, four sessions and an idle time of fifteen minutes.
    /// [`build`](HttpOptionsBuilder::build) checks them.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::mcp::HttpOptions;
    ///
    /// let options = HttpOptions::builder()
    ///     .listen("127.0.0.1:0".parse()?)
    ///     .token("s3cret")
    ///     .max_sessions(2)
    ///     .build()?;
    /// assert_eq!(options.max_sessions, 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn builder() -> HttpOptionsBuilder {
        HttpOptionsBuilder::default()
    }

    /// Starts building from these options, to change some of them.
    pub fn into_builder(self) -> HttpOptionsBuilder {
        HttpOptionsBuilder { options: self }
    }

    /// Checks that these options may be served.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) (exit status 2) for a path
    /// that is not an absolute URL path, a session cap of 0, an idle time of 0,
    /// an empty token or one with spaces, an origin or host that does not
    /// parse, a `listen` address that is not loopback while no token is set, and no token at all unless [`no_token`](HttpOptionsBuilder::no_token) was called.
    pub fn validate(&self) -> Result<(), SeleniumBaseError> {
        if self.max_sessions == 0 {
            return Err(SeleniumBaseError::invalid_config(
                "the MCP session cap (max_sessions) must be at least 1",
            ));
        }
        if self.idle.is_zero() {
            return Err(SeleniumBaseError::invalid_config(
                "the MCP session idle time (idle) must be longer than 0",
            ));
        }
        check_path(&self.path)?;
        if let Some(token) = &self.token {
            use secrecy::ExposeSecret as _;
            check_token(token.expose_secret())?;
        }
        for origin in &self.allow_origins {
            if let Err(reason) = parse_origin(origin) {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "bad allowed origin {origin:?}: {reason}"
                )));
            }
        }
        for host in &self.allow_hosts {
            parse_authority(host).ok_or_else(|| {
                SeleniumBaseError::invalid_config(format!(
                    "bad allowed host {host:?}: expected a name, optionally followed by :port"
                ))
            })?;
        }
        if self.token.is_none() {
            if !is_loopback_ip(self.listen.ip()) {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "refusing to listen on {} without a token: set {TOKEN_VAR} or pass --token-file, \
                                 or listen on a loopback address",
                    self.listen
                )));
            }
            if !self.allow_no_token {
                return Err(SeleniumBaseError::invalid_config(
                    "refusing to serve without a bearer token: set SB_MCP_TOKEN or pass --token-file, \
                             let sbrs-mcp make one, or pass --no-token for a loopback listener you trust",
                ));
            }
        }
        Ok(())
    }

    /// What to tell the operator when the server can be reached from other
    /// machines, or `None` for a loopback address.
    #[must_use]
    pub fn exposure_warning(&self) -> Option<String> {
        if is_loopback_ip(self.listen.ip()) {
            return None;
        }
        Some(format!(
            "listening on {}, so the browser tools are reachable from other machines; \
                     this server speaks plain HTTP, so keep the token secret and put TLS in front of it",
            self.listen
        ))
    }
}

/// Builds [`HttpOptions`].
///
/// [`HttpOptions::builder`] starts from the defaults,
/// [`HttpOptions::into_builder`] from options you hold. A setter takes the
/// builder and gives it back; [`build`](Self::build) checks the options with
/// [`HttpOptions::validate`] and returns them.
///
/// The token is never written by `Debug`.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::mcp::HttpOptions;
///
/// // A listener other machines can reach needs a token.
/// let refused = HttpOptions::builder()
///     .listen("0.0.0.0:8931".parse()?)
///     .build();
/// assert!(refused.is_err());
///
/// let options = HttpOptions::builder()
///     .listen("0.0.0.0:8931".parse()?)
///     .token("s3cret")
///     .allow_host("mcp.example.com")
///     .build()?;
/// assert_eq!(options.allow_hosts, ["mcp.example.com"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default)]
#[must_use = "a builder does nothing until `build` is called"]
pub struct HttpOptionsBuilder {
    options: HttpOptions,
}

impl HttpOptionsBuilder {
    /// Listens on `listen`. Port 0 picks a free port.
    pub fn listen(mut self, listen: SocketAddr) -> Self {
        self.options.listen = listen;
        self
    }

    /// Mounts the endpoint at `path`.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.options.path = path.into();
        self
    }

    /// Requires `Authorization: Bearer <token>` on every request.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.options.token = Some(secrecy::SecretString::from(token.into()));
        self
    }

    /// Lets requests from `origin` (`scheme://host[:port]`) in, besides the
    /// ones already allowed.
    pub fn allow_origin(mut self, origin: impl Into<String>) -> Self {
        self.options.allow_origins.push(origin.into());
        self
    }

    /// Accepts `host` (a name, optionally with `:port`) in the `Host` header,
    /// besides the ones already accepted.
    pub fn allow_host(mut self, host: impl Into<String>) -> Self {
        self.options.allow_hosts.push(host.into());
        self
    }

    /// Holds at most `max_sessions` sessions.
    pub fn max_sessions(mut self, max_sessions: usize) -> Self {
        self.options.max_sessions = max_sessions;
        self
    }

    /// Ends a session after `idle` of silence.
    pub fn idle(mut self, idle: Duration) -> Self {
        self.options.idle = idle;
        self
    }

    /// Serves a loopback listener without a bearer token: the operator's
    /// explicit opt-out, for a machine they trust every local process on. An
    /// address other machines can reach still needs a token.
    pub fn no_token(mut self) -> Self {
        self.options.allow_no_token = true;
        self
    }

    /// The options, after [`HttpOptions::validate`] has checked them.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) (exit status 2) for the
    /// reasons [`HttpOptions::validate`] lists.
    pub fn build(self) -> Result<HttpOptions, SeleniumBaseError> {
        self.options.validate()?;
        Ok(self.options)
    }
}

/// A fresh bearer token: 32 random bytes from the system's CSPRNG, as 64 hex
/// digits. `sbrs-mcp` makes one for a loopback listener that was given none.
///
/// # Errors
///
/// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if the system gives no random bytes.
pub fn generate_token() -> Result<secrecy::SecretString, SeleniumBaseError> {
    use ring::rand::SecureRandom;
    use std::fmt::Write as _;
    let mut bytes = [0u8; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_unspecified| {
            SeleniumBaseError::mcp("http", "the system gave no random bytes for a token")
        })?;
    Ok(secrecy::SecretString::from(bytes.iter().fold(
        String::with_capacity(64),
        |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        },
    )))
}

use axum::http::{HeaderMap, HeaderName, HeaderValue, Method};

use super::gate::{Gate, Refusal, digest, same_digest, starts_session};
use super::session::Registry;
use super::*;
use crate::mcp::host::Host;
use crate::mcp::{Closeable, Settings};

const LOCAL: &str = "127.0.0.1:8931";

fn addr(text: &str) -> SocketAddr {
    text.parse().expect("a socket address")
}

fn options() -> HttpOptionsBuilder {
    // The operator's opt-out: these tests are about the other checks; the
    // token policy has tests of its own.
    HttpOptions::builder().no_token()
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(
            HeaderName::from_bytes(name.as_bytes()).expect("a header name"),
            HeaderValue::from_str(value).expect("a header value"),
        );
    }
    map
}

fn gate(options: &HttpOptions) -> Gate {
    Gate::new(options, options.listen)
}

/// The options of `builder`, which must pass the checks.
fn built(builder: HttpOptionsBuilder) -> HttpOptions {
    builder.build().expect("these options are valid")
}

/// The gate's answer for a `POST /mcp` with these headers.
fn check(gate: &Gate, pairs: &[(&str, &str)]) -> Result<(), Refusal> {
    gate.check("/mcp", &headers(pairs))
}

#[test]
fn a_listener_needs_a_token_unless_the_operator_opts_out_on_loopback() {
    let error = HttpOptions::default()
        .validate()
        .expect_err("validate should fail")
        .to_string();
    assert!(error.contains("without a bearer token"), "{error}");
    options()
        .no_token()
        .build()
        .expect("the opt-out serves loopback");
    options().token("t0ken").build().expect("a token serves");
    let exposed = options().listen(addr("0.0.0.0:8931")).no_token();
    let error = exposed.build().expect_err("build should fail").to_string();
    assert!(
        error.contains("refusing to listen on 0.0.0.0:8931 without a token"),
        "{error}"
    );
}

#[test]
fn a_made_token_is_long_random_hex() {
    use secrecy::ExposeSecret as _;
    let first = generate_token().expect("random bytes");
    let second = generate_token().expect("random bytes");
    assert_eq!(first.expose_secret().len(), 64);
    assert!(
        first.expose_secret().chars().all(|c| c.is_ascii_hexdigit()),
        "{}",
        first.expose_secret()
    );
    assert_ne!(first.expose_secret(), second.expose_secret());
}

fn refused(builder: HttpOptionsBuilder) -> String {
    let error = builder.build().expect_err("these options are refused");
    assert_eq!(error.exit_code(), 2, "an operator mistake exits 2: {error}");
    error.to_string()
}

#[test]
fn the_defaults_are_servable_and_loopback() {
    let defaults = built(options());
    defaults.validate().expect("the defaults are valid");
    assert_eq!(defaults.listen, addr(LOCAL));
    assert_eq!(defaults.path, "/mcp");
    assert_eq!(defaults.max_sessions, 4);
    assert_eq!(defaults.idle, Duration::from_mins(15));
    assert_eq!(defaults.exposure_warning(), None);
    assert!(
        !HttpOptions::default().allow_no_token,
        "a token is required unless the operator opts out"
    );
}

#[test]
fn an_address_others_can_reach_needs_a_token() {
    for listen in [
        "0.0.0.0:8931",
        "[::]:8931",
        "192.168.1.5:8931",
        "10.0.0.2:0",
    ] {
        let message = refused(options().listen(addr(listen)));
        assert!(
            message.contains("refusing to listen on") && message.contains(listen),
            "{message}"
        );
        assert!(message.contains("token"), "{message}");
        options()
            .listen(addr(listen))
            .token("s3cret")
            .build()
            .expect("a token makes it servable");
    }
}

#[test]
fn every_loopback_address_is_servable_with_the_opt_out() {
    for listen in [
        "127.0.0.1:0",
        "127.0.0.2:8931",
        "[::1]:8931",
        "[::ffff:127.0.0.1]:8931",
    ] {
        options()
            .listen(addr(listen))
            .build()
            .unwrap_or_else(|e| panic!("{listen}: {e}"));
    }
}

#[test]
fn a_path_is_an_absolute_plain_url_path() {
    for path in ["/", "/mcp", "/a-b_c.d/e~f"] {
        options()
            .path(path)
            .build()
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    for path in [
        "", "mcp", "/mcp/", "/a//b", "/a/../b", "/a/./b", "/mcp?x=1", "/mcp#top", "/m cp", "/mcp\n",
    ] {
        let message = refused(options().path(path));
        assert!(message.contains("path"), "{path:?}: {message}");
    }
}

#[test]
fn a_session_cap_or_an_idle_time_of_zero_is_refused() {
    assert!(refused(options().max_sessions(0)).contains("max"));
    assert!(refused(options().idle(Duration::ZERO)).contains("idle"));
    options().max_sessions(1).build().expect("one is fine");
}

#[test]
fn a_token_is_one_non_empty_word() {
    for token in ["", " ", "a b", "a\tb", "a\nb", "tok\r\n"] {
        assert!(
            refused(options().token(token)).contains("token"),
            "{token:?}"
        );
    }
    options()
        .token("s3cret-_.~+/=")
        .build()
        .expect("a plain token");
}

#[test]
fn an_allowed_origin_is_a_scheme_a_host_and_maybe_a_port() {
    for origin in ["https://app.example.com", "http://localhost:3000", "null"] {
        options()
            .allow_origin(origin)
            .build()
            .unwrap_or_else(|e| panic!("{origin}: {e}"));
    }
    for origin in [
        "",
        "evil.test",
        "ftp://x.test",
        "https://app.example.com/path",
        "https://u:p@app.example.com",
        "https://app.example.com?x=1",
    ] {
        let message = refused(options().allow_origin(origin));
        assert!(message.contains("origin"), "{origin:?}: {message}");
    }
}

#[test]
fn an_allowed_host_is_a_name_with_an_optional_port() {
    for host in ["mcp.example.com", "mcp.example.com:8443", "[::1]:80"] {
        options()
            .allow_host(host)
            .build()
            .unwrap_or_else(|e| panic!("{host}: {e}"));
    }
    for host in ["", "a b", "a/b", "host:notaport", "http://host", "u@host"] {
        let message = refused(options().allow_host(host));
        assert!(message.contains("host"), "{host:?}: {message}");
    }
}

#[test]
fn only_an_address_others_can_reach_gets_an_exposure_warning() {
    for listen in ["0.0.0.0:8931", "192.168.1.5:8931", "[::]:8931"] {
        let warning = built(options().listen(addr(listen)).token("s3cret"))
            .exposure_warning()
            .unwrap_or_else(|| panic!("{listen} is reachable"));
        assert!(warning.contains(listen), "{warning}");
        assert!(!warning.contains("s3cret"), "{warning}");
    }
    for listen in ["127.0.0.1:8931", "[::1]:8931"] {
        assert_eq!(
            built(options().listen(addr(listen))).exposure_warning(),
            None
        );
    }
}

#[test]
fn debug_never_shows_the_token() {
    let shown = format!("{:?}", built(options().token("hunter2-hunter2")));
    let building = format!("{:?}", options().token("hunter2-hunter2"));
    assert!(!building.contains("hunter2"), "{building}");
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(shown.contains("redacted"), "{shown}");
}

#[test]
fn loopback_hosts_are_accepted_on_any_port() {
    let gate = gate(&built(options()));
    for host in [
        "127.0.0.1:8931",
        "127.0.0.1",
        "localhost",
        "LOCALHOST:3000",
        "[::1]:8931",
        "127.0.0.9:80",
    ] {
        assert_eq!(check(&gate, &[("host", host)]), Ok(()), "{host}");
    }
}

#[test]
fn a_host_that_only_looks_like_loopback_is_refused() {
    // The shape of a DNS rebinding attack: the page's own name resolves to
    // the loopback address, so the browser sends that name in `Host`.
    let gate = gate(&built(options()));
    for host in [
        "evil.test",
        "evil.test:8931",
        "localhost.evil.test",
        "127.0.0.1.evil.test",
        "evil.test:127.0.0.1",
        "0.0.0.0:8931",
        "",
        "local host",
    ] {
        assert_eq!(
            check(&gate, &[("host", host)]),
            Err(Refusal::ForeignHost),
            "{host:?}"
        );
    }
}

#[test]
fn a_request_without_a_host_is_refused() {
    assert_eq!(
        check(&gate(&built(options())), &[]),
        Err(Refusal::ForeignHost)
    );
}

#[test]
fn the_listen_address_and_the_allowed_hosts_are_accepted() {
    let options = built(
        options()
            .listen(addr("192.168.1.5:8931"))
            .token("s3cret")
            .allow_host("mcp.example.com")
            .allow_host("other.example.com:9000"),
    );
    let gate = gate(&options);
    let token = ("authorization", "Bearer s3cret");
    for host in [
        "192.168.1.5:8931",
        "mcp.example.com",
        "MCP.example.com:1234",
        "other.example.com:9000",
        "localhost",
    ] {
        assert_eq!(check(&gate, &[("host", host), token]), Ok(()), "{host}");
    }
    for host in ["other.example.com:9001", "other.example.com", "192.168.1.6"] {
        assert_eq!(
            check(&gate, &[("host", host), token]),
            Err(Refusal::ForeignHost),
            "{host}"
        );
    }
}

#[test]
fn a_request_without_an_origin_and_loopback_origins_get_in() {
    let gate = gate(&built(options()));
    let host = ("host", LOCAL);
    assert_eq!(check(&gate, &[host]), Ok(()));
    for origin in [
        "http://localhost:3000",
        "https://127.0.0.1",
        "http://[::1]:5173",
        "http://LOCALHOST",
    ] {
        assert_eq!(
            check(&gate, &[host, ("origin", origin)]),
            Ok(()),
            "{origin}"
        );
    }
}

#[test]
fn a_foreign_origin_is_refused() {
    let gate = gate(&built(options()));
    for origin in [
        "https://evil.test",
        "http://localhost.evil.test",
        "http://127.0.0.1.evil.test",
        "null",
        "file://",
        "not an origin",
        "",
    ] {
        assert_eq!(
            check(&gate, &[("host", LOCAL), ("origin", origin)]),
            Err(Refusal::ForeignOrigin),
            "{origin:?}"
        );
    }
}

#[test]
fn an_allowed_origin_matches_on_scheme_host_and_port() {
    let options = built(
        options()
            .allow_origin("https://app.example.com")
            .allow_origin("http://tool.example.com:8080"),
    );
    let gate = gate(&options);
    let ok = |origin| check(&gate, &[("host", LOCAL), ("origin", origin)]);
    assert_eq!(ok("https://app.example.com"), Ok(()));
    assert_eq!(
        ok("HTTPS://APP.EXAMPLE.COM:443"),
        Ok(()),
        "the default port"
    );
    assert_eq!(ok("http://tool.example.com:8080"), Ok(()));
    assert_eq!(ok("http://app.example.com"), Err(Refusal::ForeignOrigin));
    assert_eq!(
        ok("https://app.example.com:8443"),
        Err(Refusal::ForeignOrigin)
    );
    assert_eq!(ok("http://tool.example.com"), Err(Refusal::ForeignOrigin));
}

#[test]
fn the_token_is_a_bearer_credential_and_must_match_exactly() {
    let gate = gate(&built(options().token("s3cret")));
    let host = ("host", LOCAL);
    let with = |value| check(&gate, &[host, ("authorization", value)]);
    assert_eq!(check(&gate, &[host]), Err(Refusal::Unauthorized));
    assert_eq!(with("Bearer s3cret"), Ok(()));
    assert_eq!(
        with("bearer s3cret"),
        Ok(()),
        "the scheme is case-insensitive"
    );
    for value in [
        "Bearer wrong",
        "Bearer s3cre",
        "Bearer s3cret2",
        "Bearer s3cret ",
        "Bearer  s3cret",
        "s3cret",
        "Basic czNjcmV0",
        "Bearer",
        "",
    ] {
        assert_eq!(with(value), Err(Refusal::Unauthorized), "{value:?}");
    }
}

#[test]
fn equal_digests_are_the_same_and_one_changed_byte_is_not() {
    let token = digest("s3cret");
    assert!(same_digest(&token, &digest("s3cret")));
    for at in [0, 15, 31] {
        let mut other = token;
        other[at] ^= 1;
        assert!(!same_digest(&token, &other), "byte {at}");
    }
}

#[test]
fn without_a_token_an_authorization_header_is_ignored() {
    let gate = gate(&built(options()));
    assert_eq!(
        check(&gate, &[("host", LOCAL), ("authorization", "Bearer x")]),
        Ok(())
    );
}

#[test]
fn host_and_origin_are_checked_before_the_token() {
    let gate = gate(&built(options().token("s3cret")));
    assert_eq!(
        check(&gate, &[("host", LOCAL), ("origin", "https://evil.test")]),
        Err(Refusal::ForeignOrigin),
        "a rebinding page learns nothing about the token"
    );
    assert_eq!(
        check(&gate, &[("host", "evil.test")]),
        Err(Refusal::ForeignHost)
    );
}

#[test]
fn only_the_endpoint_path_is_served() {
    let gate = gate(&built(options().path("/sbrs")));
    let host = headers(&[("host", LOCAL)]);
    assert_eq!(gate.check("/sbrs", &host), Ok(()));
    for path in ["/", "/mcp", "/sbrs/", "/sbrs/x", "/SBRS"] {
        assert_eq!(gate.check(path, &host), Err(Refusal::NotFound), "{path}");
    }
}

#[test]
fn a_post_without_a_session_id_starts_a_session() {
    let with_id = headers(&[("mcp-session-id", "abc")]);
    let without = headers(&[]);
    assert!(starts_session(&Method::POST, &without));
    assert!(!starts_session(&Method::POST, &with_id));
    assert!(!starts_session(&Method::GET, &without));
    assert!(!starts_session(&Method::DELETE, &without));
}

#[derive(Debug)]
struct Nothing;

impl Closeable for Nothing {
    async fn close(self) {}
}

fn host() -> Host<Nothing> {
    Host::new("test", "", Vec::new(), Settings::new("out"))
}

#[test]
fn a_protocol_version_without_sessions_is_refused() {
    let gate = gate(&built(options()));
    let with = |version| check(&gate, &[("host", LOCAL), ("mcp-protocol-version", version)]);
    for version in [
        "2025-03-26",
        "2025-06-18",
        "2025-11-25",
        "2026-07-27",
        "latest",
    ] {
        assert_eq!(with(version), Ok(()), "{version}");
    }
    for version in ["2026-07-28", "2026-12-01", "2027-01-01"] {
        assert_eq!(with(version), Err(Refusal::Stateless), "{version}");
    }
    assert_eq!(
        check(&gate, &[("host", LOCAL)]),
        Ok(()),
        "no header is the oldest version"
    );
}

#[test]
fn the_registry_stops_at_the_cap_and_frees_a_slot_when_a_session_ends() {
    let registry = Registry::new(2, Duration::from_secs(1));
    let first = registry.admit(host()).expect("room for one");
    let second = registry.admit(host()).expect("room for two");
    assert_ne!(first, second);
    assert!(registry.is_full());
    assert!(registry.admit(host()).is_none(), "over the cap");
    assert_eq!(registry.live(), 2);

    assert!(registry.release(first).is_some());
    assert!(registry.release(first).is_none(), "released once");
    assert!(!registry.is_full());
    assert!(registry.admit(host()).is_some(), "the slot is free again");
}

#[test]
fn draining_takes_every_session_so_each_ends_up_closed_once() {
    let registry = Registry::new(4, Duration::from_secs(1));
    let ids: Vec<_> = (0..3)
        .map(|_| registry.admit(host()).expect("admit should succeed"))
        .collect();
    assert_eq!(registry.drain().len(), 3);
    assert_eq!(registry.live(), 0);
    for id in ids {
        assert!(registry.release(id).is_none(), "shutdown already took it");
    }
}

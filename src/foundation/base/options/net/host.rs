//! Shared host and IP classification helpers.
//!
//! Consolidates loopback-host detection and public-IP classification across
//! `seleniumbase-rs` and downstream crates (`web`, `plugins`, `tauri`).

use std::net::IpAddr;

/// RFC 6598 Carrier-Grade NAT (`100.64.0.0/10`) and IPv6 ULA (`fc00::/7`) / link-local (`fe80::/10`).
const CGNAT_FIRST_OCTET: u8 = 100;
const CGNAT_SECOND_OCTET_START: u8 = 64;
const CGNAT_SECOND_OCTET_END: u8 = 128;
const IPV6_ULA_MASK: u16 = 0xfe00;
const IPV6_ULA_PREFIX: u16 = 0xfc00;
const IPV6_LINK_LOCAL_MASK: u16 = 0xffc0;
const IPV6_LINK_LOCAL_PREFIX: u16 = 0xfe80;

/// Returns `true` when `ip` is a loopback address, including IPv4-mapped IPv6
/// loopback addresses (`::ffff:127.0.0.1`).
#[must_use]
pub fn is_loopback_ip(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// Returns `true` when `host` resolves strictly to the local loopback
/// interface.
///
/// Recognizes `localhost` (case-insensitively), RFC 6761 `*.localhost`
/// subdomains, loopback IPv4/IPv6 addresses (`127.0.0.0/8`, `::1`,
/// `::ffff:127.0.0.0/104`), and bracketed IPv6 literals (`[::1]`). Rejects
/// non-loopback look-alikes such as `localhost.evil.test` and `0.0.0.0`.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim();
    let bare = trimmed
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(trimmed);
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let suffix = ".localhost";
    if bare.len() > suffix.len()
        && bare.as_bytes()[bare.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
        && !bare.starts_with('.')
    {
        return true;
    }
    bare.parse::<IpAddr>().is_ok_and(is_loopback_ip)
}

/// Returns `true` when `word` is an IP literal representing loopback or
/// unspecified (`0.0.0.0`, `::`, `127.0.0.1`, `::1`, `0:0:0:0:0:0:0:0`).
#[must_use]
pub(crate) fn is_loopback_or_unspecified_ip(word: &str) -> bool {
    word.parse::<IpAddr>()
        .is_ok_and(|ip| is_loopback_ip(ip) || ip.is_unspecified())
}

/// Returns `true` when `ip` is globally routable rather than private/local.
///
/// Classifies RFC 1918 private IPv4, loopback, link-local, unspecified,
/// RFC 6598 CGNAT (`100.64.0.0/10`), IPv6 ULA (`fc00::/7`), IPv6 link-local
/// (`fe80::/10`), and their IPv4-mapped IPv6 forms as non-public (`false`).
#[must_use]
pub fn is_public_ip(ip: IpAddr) -> bool {
    let non_public = match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [first_octet, second_octet, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (first_octet == CGNAT_FIRST_OCTET
                    && (CGNAT_SECOND_OCTET_START..CGNAT_SECOND_OCTET_END).contains(&second_octet))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & IPV6_ULA_MASK) == IPV6_ULA_PREFIX
                || (first & IPV6_LINK_LOCAL_MASK) == IPV6_LINK_LOCAL_PREFIX
        }
    };
    !non_public
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_accept_localhost_subdomains_and_loopback_ips() {
        for host in [
            "localhost",
            "LOCALHOST",
            "app.localhost",
            "127.0.0.1",
            "127.0.0.9",
            "::1",
            "[::1]",
            "::ffff:127.0.0.1",
            "[::ffff:127.0.0.1]",
        ] {
            assert!(is_loopback_host(host), "{host:?} must be loopback");
        }
    }

    #[test]
    fn non_loopback_and_lookalike_hosts_are_rejected() {
        for host in [
            "",
            ".localhost",
            "localhost.evil.test",
            "127.0.0.1.evil.test",
            "0.0.0.0",
            "::",
            "192.168.1.1",
            "8.8.8.8",
            "example.com",
        ] {
            assert!(!is_loopback_host(host), "{host:?} must not be loopback");
        }
    }

    #[test]
    fn loopback_hosts_handle_multibyte_utf8_without_panicking() {
        for host in ["é.localhost", "test.LOCALHOST", "🦀.LOCALHOST"] {
            assert!(is_loopback_host(host), "{host:?} must be loopback");
        }
        for host in ["🦀🦀🦀", "[🦀🦀🦀]", "éééééé", "🦀.localhost.evil.test"] {
            assert!(!is_loopback_host(host), "{host:?} must not be loopback");
        }
    }

    #[test]
    fn loopback_or_unspecified_ips_match_hosts_file_entries() {
        for word in ["0.0.0.0", "127.0.0.1", "::", "::1", "0:0:0:0:0:0:0:0"] {
            assert!(
                is_loopback_or_unspecified_ip(word),
                "{word:?} must match hosts-file sinkhole IP"
            );
        }
        assert!(!is_loopback_or_unspecified_ip("localhost"));
        assert!(!is_loopback_or_unspecified_ip("8.8.8.8"));
    }

    #[test]
    fn public_and_private_ips_are_classified() {
        for (text, public) in [
            ("10.1.2.3", false),
            ("172.16.0.9", false),
            ("172.32.0.9", true),
            ("192.168.0.1", false),
            ("127.0.0.1", false),
            ("169.254.10.10", false),
            ("100.64.0.1", false),
            ("100.128.0.1", true),
            ("8.8.8.8", true),
            ("::1", false),
            ("::", false),
            ("fe80::1", false),
            ("fd12:3456::1", false),
            ("::ffff:10.0.0.1", false),
            ("::ffff:8.8.8.8", true),
            ("2001:db8::1", true),
        ] {
            let ip: IpAddr = text.parse().expect("valid IP literal");
            assert_eq!(is_public_ip(ip), public, "{text}");
        }
    }
}

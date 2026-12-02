//! Credential redaction for URLs shown in debug output and logs.

/// `url` with any `user:password@` removed, for showing in a log or to a
/// browser plugin.
pub(crate) fn without_credentials(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").map_or(("", url), |(s, r)| (s, r));
    let host_start = rest.rfind('@').map_or(0, |at| at + 1);
    let rest = &rest[host_start..];
    if scheme.is_empty() {
        rest.to_owned()
    } else {
        format!("{scheme}://{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::without_credentials;

    #[test]
    fn credentials_are_cut_from_urls_for_logs() {
        assert_eq!(without_credentials("socks5://a:b@h:1"), "socks5://h:1");
        assert_eq!(without_credentials("h:1"), "h:1");
        assert_eq!(without_credentials("a:b@h:1"), "h:1");
        // A password that itself contains an `@`.
        assert_eq!(without_credentials("http://a:p@ss@h:1"), "http://h:1");
    }
}

//! Credential redaction for URLs shown in debug output and logs.

/// `url` with any `user:password@` removed, for showing in a log or to a
/// browser plugin.
pub(crate) fn without_credentials(url: &str) -> String {
    crate::base::proxy_parse::without_credentials(url)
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

mod host_tests {
    use std::sync::Arc;

    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::client::Client;
    use crate::sb_cdp::core::{LOCAL_HOST, devtools_authority};
    use crate::sb_cdp::launch::LaunchOptions;
    use crate::sb_cdp::mock::MockCtrl;

    fn attached_to(host: &str, port: u16) -> Browser {
        Browser::from_parts(
            Arc::new(Client::mocked(MockCtrl::new())),
            None,
            None,
            None,
            (host.to_owned(), port),
            format!("ws://{host}:{port}/devtools/browser/x"),
            LaunchOptions::default(),
        )
    }

    #[test]
    fn a_browser_attached_on_another_machine_reports_that_machine() {
        let browser = attached_to("10.0.0.5", 9222);

        assert_eq!(browser.debugging_host(), "10.0.0.5");
        assert_eq!(browser.debugging_port(), 9222);
        assert_eq!(browser.devtools_port(), 9222);
        assert_eq!(browser.http_url(), "http://10.0.0.5:9222");
    }

    #[test]
    fn an_ipv6_host_is_bracketed_in_the_url() {
        assert_eq!(devtools_authority("::1", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("[::1]", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("localhost", 9222), "localhost:9222");
        assert_eq!(attached_to("::1", 9222).http_url(), "http://[::1]:9222");
    }

    #[test]
    fn the_devtools_endpoint_names_the_browsers_own_addresses() {
        let endpoint = attached_to("127.0.0.1", 9333).devtools_endpoint();

        assert_eq!(endpoint.http_url(), "http://127.0.0.1:9333");
        assert_eq!(
            endpoint.websocket_url(),
            "ws://127.0.0.1:9333/devtools/browser/x"
        );
        assert_eq!(
            endpoint.chrome_devtools_mcp_args()[2],
            "--browserUrl=http://127.0.0.1:9333"
        );
    }

    #[test]
    fn a_mocked_browser_is_local() {
        let (browser, _mock) = Browser::new_mocked();

        assert_eq!(browser.debugging_host(), LOCAL_HOST);
    }
}

mod blocked_tests {
    use serde_json::json;

    use crate::sb_cdp::core::add_blocked;

    #[test]
    fn blocklists_add_up_without_repeats() {
        let mut blocked = Vec::new();
        add_blocked(&mut blocked, &json!({ "urls": ["a", "b"] }));
        add_blocked(&mut blocked, &json!({ "urls": ["b", "c", 3] }));
        add_blocked(&mut blocked, &json!({}));
        assert_eq!(blocked, ["a", "b", "c"]);
    }
}

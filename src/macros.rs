//! Convenience macros for writing SeleniumBase Rust tests.
//!
//! These macros reduce boilerplate for common patterns such as constructing a
//! selector or running a [`BaseCase`](crate::BaseCase) test. They are
//! intended to be used inside `async` test functions (for example those created
//! with [`sb_test!`](crate::sb_test)).

/// Builds a [`SelectorRef`](crate::SelectorRef) variant at compile time.
///
/// # Examples
///
/// ```ignore
/// use seleniumbase_rs::{selector, SelectorRef};
///
/// let s = selector!(css, "#login");
/// assert_eq!(s, SelectorRef::auto("#login"));
///
/// let s = selector!(xpath, "//button[text()='Go']");
/// let s = selector!(id, "username");
/// let s = selector!(name, "email");
/// let s = selector!(tag, "button");
/// let s = selector!(class, "btn-primary");
/// let s = selector!(link, "Click here");
/// let s = selector!(partial_link, "here");
/// ```
#[macro_export]
macro_rules! selector {
    (css, $value:expr) => {
        $crate::SelectorRef::auto($value)
    };
    (xpath, $value:expr) => {
        $crate::SelectorRef::XPath($value)
    };
    (id, $value:expr) => {
        $crate::SelectorRef::Id($value)
    };
    (name, $value:expr) => {
        $crate::SelectorRef::Name($value)
    };
    (tag, $value:expr) => {
        $crate::SelectorRef::TagName($value)
    };
    (tag_name, $value:expr) => {
        $crate::SelectorRef::TagName($value)
    };
    (class, $value:expr) => {
        $crate::SelectorRef::ClassName($value)
    };
    (class_name, $value:expr) => {
        $crate::SelectorRef::ClassName($value)
    };
    (link, $value:expr) => {
        $crate::SelectorRef::LinkText($value)
    };
    (link_text, $value:expr) => {
        $crate::SelectorRef::LinkText($value)
    };
    (partial_link, $value:expr) => {
        $crate::SelectorRef::PartialLinkText($value)
    };
    (partial_link_text, $value:expr) => {
        $crate::SelectorRef::PartialLinkText($value)
    };
}

/// Declares an async browser test with automatic `BaseCase` setup and teardown.
///
/// The macro expands to a `#[tokio::test]` async function that runs the body
/// with [`run_browser_test`](crate::run_browser_test): it creates a
/// [`BaseCase`](crate::BaseCase) from the supplied [`BrowserConfig`](crate::BrowserConfig),
/// runs the body, and finally calls [`quit`](crate::BaseCase::quit) even when
/// assertions fail or the body panics. A body that ends with
/// [`skip_test`](crate::BaseCase::skip_test) passes, as it does there. The
/// body is a block that returns a [`Result`](crate::Result); `sb` is a
/// `&mut BaseCase`.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::{sb_test, BrowserConfig};
///
/// sb_test!(login_flow, BrowserConfig::default(), |sb| {
///     sb.open("https://example.com/login").await?;
///     sb.type_text("#user", "alice").await?;
///     sb.click("#submit").await?;
///     Ok(())
/// });
/// ```
#[macro_export]
macro_rules! sb_test {
    ($name:ident, $config:expr, |$sb:ident| $body:expr) => {
        #[tokio::test]
        async fn $name() {
            $crate::run_browser_test(
                $config,
                async |$sb: &mut $crate::BaseCase| -> $crate::Result<()> {
                    // The test's path names its `check_window` baselines, so
                    // tests of the same name in other modules do not share them.
                    $sb.set_test_name(concat!(module_path!(), "::", stringify!($name)));
                    $body
                },
            )
            .await
            .expect("test failed");
        }
    };
}

#[cfg(test)]
mod tests {
    use crate::SelectorRef;

    #[test]
    fn selector_macro_css() {
        assert_eq!(selector!(css, "#id"), SelectorRef::auto("#id"));
    }

    #[test]
    fn selector_macro_xpath() {
        assert_eq!(
            selector!(xpath, "//div[@class='x']"),
            SelectorRef::XPath("//div[@class='x']")
        );
    }

    #[test]
    fn selector_macro_link_text() {
        assert_eq!(selector!(link, "Home"), SelectorRef::LinkText("Home"));
    }

    #[test]
    fn selector_macro_partial_link_text() {
        assert_eq!(
            selector!(partial_link, "Hom"),
            SelectorRef::PartialLinkText("Hom")
        );
    }

    #[test]
    fn selector_macro_id() {
        assert_eq!(selector!(id, "user"), SelectorRef::Id("user"));
    }
}

//! Raw Selenium WebDriver Python (`driver.*`, `self.driver.*`, `By.*`) translation.
//!
//! Handles `driver.get`, navigation (`back`, `forward`, `refresh`, `maximize_window`),
//! `driver.find_element(By.<STRATEGY>, ...)` element variables and chained actions
//! (`click`, `clear`, `submit`, `send_keys`, `text`, `get_attribute`), and `driver.title`
//! assertions directly on the parsed Python AST.

use std::alloc::Allocator;
use std::borrow::Cow;
use std::collections::HashSet;

use super::ast::{Arg, BinOp, Expr};
use super::tr::{Rendered, SeleniumLocator, Skip, TResult, Tr, Ty, py_repr, quote};
use crate::utils::selectors::is_xpath_selector;

fn is_driver_expr<A: Allocator>(
    receivers: &HashSet<String>,
    driver_names: &HashSet<String>,
    expr: &Expr<'_, A>,
) -> bool {
    match expr {
        Expr::Name(name) => *name == "driver" || driver_names.contains(*name),
        Expr::Attr(inner, "driver") => {
            matches!(&**inner, Expr::Name(name) if receivers.contains(*name))
        }
        _ => false,
    }
}

fn is_driver_title<A: Allocator>(
    receivers: &HashSet<String>,
    driver_names: &HashSet<String>,
    expr: &Expr<'_, A>,
) -> bool {
    matches!(expr, Expr::Attr(base, "title") if is_driver_expr(receivers, driver_names, base))
}

fn find_element_args<'a, 'src, A: Allocator>(
    receivers: &HashSet<String>,
    driver_names: &HashSet<String>,
    expr: &'a Expr<'src, A>,
) -> Option<&'a [Arg<'src, A>]> {
    let Expr::Call(func, args) = expr else {
        return None;
    };
    let Expr::Attr(base, "find_element") = &**func else {
        return None;
    };
    is_driver_expr(receivers, driver_names, base).then_some(args.as_slice())
}

fn parse_locator<A: Allocator>(args: &[Arg<'_, A>]) -> TResult<SeleniumLocator> {
    let [Arg::Pos(strategy_expr), Arg::Pos(value_expr)] = args else {
        return Err(Skip::error(
            "find_element() must contain a By strategy and string literal",
        ));
    };
    let Expr::Str(raw) = value_expr else {
        return Err(Skip::error(
            "dynamic Selenium locators need manual migration",
        ));
    };
    let value = raw.as_ref().to_owned();
    let strategy = match strategy_expr {
        Expr::Attr(_, name) | Expr::Name(name) => *name,
        _ => "",
    };
    match strategy {
        "CSS_SELECTOR" => Ok(SeleniumLocator::Selector(value)),
        "ID" => Ok(SeleniumLocator::Selector(format!(
            r#"[id="{}"]"#,
            css_escape(&value)
        ))),
        "NAME" => Ok(SeleniumLocator::Selector(format!(
            r#"[name="{}"]"#,
            css_escape(&value)
        ))),
        "CLASS_NAME" if !value.chars().any(char::is_whitespace) => Ok(SeleniumLocator::Selector(
            format!(".{}", css_escape(&value)),
        )),
        "TAG_NAME" => Ok(SeleniumLocator::Selector(value)),
        "XPATH" if is_xpath_selector(&value) => Ok(SeleniumLocator::Selector(value)),
        "XPATH" => Err(Skip::error(format!(
            "XPath '{value}' does not start with '/', './', '../' or '(', so BaseCase would read it as CSS"
        ))),
        "LINK_TEXT" => Ok(SeleniumLocator::LinkText(value)),
        "PARTIAL_LINK_TEXT" => Ok(SeleniumLocator::PartialLinkText(value)),
        _ => Err(Skip::error(format!(
            "unsupported Selenium locator strategy '{}'",
            py_repr(strategy_expr)
        ))),
    }
}

fn render_element_method<A: Allocator>(
    locator: &SeleniumLocator,
    method: &str,
    args: &[Arg<'_, A>],
) -> TResult<Rendered> {
    match (locator, method) {
        (SeleniumLocator::Selector(css), "click") if args.is_empty() => Ok(Rendered::awaiting(
            format!("sb.click({}).await?", quote(css)),
            Ty::Unit,
        )),
        (SeleniumLocator::LinkText(text), "click") if args.is_empty() => Ok(Rendered::awaiting(
            format!("sb.click_link_text({}).await?", quote(text)),
            Ty::Unit,
        )),
        (SeleniumLocator::PartialLinkText(text), "click") if args.is_empty() => {
            Ok(Rendered::awaiting(
                format!("sb.click_partial_link_text({}).await?", quote(text)),
                Ty::Unit,
            ))
        }
        (SeleniumLocator::Selector(css), "clear") if args.is_empty() => Ok(Rendered::awaiting(
            format!("sb.clear({}).await?", quote(css)),
            Ty::Unit,
        )),
        (SeleniumLocator::Selector(css), "submit") if args.is_empty() => Ok(Rendered::awaiting(
            format!("sb.submit({}).await?", quote(css)),
            Ty::Unit,
        )),
        // Selenium's `send_keys` appends to the field without clearing.
        (SeleniumLocator::Selector(css), "send_keys") => match args {
            [Arg::Pos(Expr::Str(text))] => Ok(Rendered::awaiting(
                format!("sb.add_text({}, {}).await?", quote(css), quote(text)),
                Ty::Unit,
            )),
            _ => Err(Skip::error(
                "send_keys() requires a string literal; key chords need manual migration",
            )),
        },
        (SeleniumLocator::Selector(css), "get_attribute") => match args {
            [Arg::Pos(Expr::Str(attr))] => Ok(Rendered::awaiting(
                format!("sb.attribute({}, {}).await?", quote(css), quote(attr)),
                Ty::String,
            )),
            _ => Err(Skip::error(
                "get_attribute() requires a string literal attribute name",
            )),
        },
        (_, action) => Err(Skip::warn(format!(
            "locator is not supported for Selenium action '{action}'"
        ))),
    }
}

fn css_escape(value: &str) -> Cow<'_, str> {
    if !value.contains(['\\', '"']) {
        return Cow::Borrowed(value);
    }
    let mut escaped = String::with_capacity(value.len() + 4);
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str(r"\\"),
            '"' => escaped.push_str(r#"\""#),
            other => escaped.push(other),
        }
    }
    Cow::Owned(escaped)
}

/// Returns `true` when `expr` constructs a Selenium WebDriver (`webdriver.Chrome()`,
/// `webdriver.Firefox()`, `webdriver.Edge()`, `webdriver.Safari()`).
fn is_webdriver_constructor<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    matches!(
        expr,
        Expr::Call(func, _)
            if matches!(
                &**func,
                Expr::Attr(base, cls)
                    if matches!(&**base, Expr::Name("webdriver"))
                        && matches!(*cls, "Chrome" | "Firefox" | "Edge" | "Safari" | "Remote")
            )
    )
}

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// Handles `driver = webdriver.Chrome(...)` (absorbed by the `sb: Sb` fixture)
    /// and `el = driver.find_element(By.<STRATEGY>, <literal>)`, storing the
    /// locator for subsequent `el.click()`, `el.send_keys(...)`, `el.text`, etc.
    ///
    /// Returns `None` when `value` is not a Selenium WebDriver constructor or
    /// `find_element` call, or `Some(Ok(()))` / `Some(Err(skip))` when handled.
    pub(super) fn try_selenium_assign(
        &mut self,
        name: &str,
        value: &Expr<'src, A>,
    ) -> Option<TResult<()>> {
        if is_webdriver_constructor(value) {
            self.failed.remove(name);
            self.selenium_drivers.insert(name.to_owned());
            return Some(Ok(()));
        }
        let args = find_element_args(&self.receivers, &self.selenium_drivers, value)?;
        match parse_locator(args) {
            Ok(locator) => {
                self.failed.remove(name);
                self.selenium_elements.insert(name.to_owned(), locator);
                Some(Ok(()))
            }
            Err(skip) => {
                self.failed.insert(name.to_owned());
                Some(Err(skip))
            }
        }
    }

    /// Handles `assert "x" in driver.title` and `assert driver.title == "x"`.
    ///
    /// Returns `None` when `test` does not target `driver.title`.
    pub(super) fn try_selenium_assert(&mut self, test: &Expr<'src, A>) -> Option<TResult<()>> {
        match test {
            Expr::Binary(left, BinOp::In, right)
                if is_driver_title(&self.receivers, &self.selenium_drivers, right) =>
            {
                if let Expr::Str(value) = &**left {
                    self.emit(format!(
                        "sb.assert_title_contains({}).await?;",
                        quote(value)
                    ));
                    Some(Ok(()))
                } else {
                    Some(Err(Skip::error(
                        "title assertion must use a string literal",
                    )))
                }
            }
            Expr::Binary(left, BinOp::Eq, right)
                if is_driver_title(&self.receivers, &self.selenium_drivers, left) =>
            {
                if let Expr::Str(value) = &**right {
                    self.emit(format!("sb.assert_title({}).await?;", quote(value)));
                    Some(Ok(()))
                } else {
                    Some(Err(Skip::error(
                        "title assertion must use a string literal",
                    )))
                }
            }
            Expr::Binary(left, BinOp::Eq, right)
                if is_driver_title(&self.receivers, &self.selenium_drivers, right) =>
            {
                if let Expr::Str(value) = &**left {
                    self.emit(format!("sb.assert_title({}).await?;", quote(value)));
                    Some(Ok(()))
                } else {
                    Some(Err(Skip::error(
                        "title assertion must use a string literal",
                    )))
                }
            }
            _ => None,
        }
    }

    /// Handles raw Selenium calls on `driver` / `self.driver`, chained
    /// `driver.find_element(...).action(...)`, and bound element variable calls.
    pub(super) fn try_selenium_call(
        &mut self,
        func: &Expr<'src, A>,
        args: &[Arg<'src, A>],
    ) -> Option<TResult<Rendered>> {
        let Expr::Attr(base, method) = func else {
            return None;
        };
        if is_driver_expr(&self.receivers, &self.selenium_drivers, base) {
            return Some(match *method {
                "get" => match args {
                    [Arg::Pos(Expr::Str(url))] => Ok(Rendered::awaiting(
                        format!("sb.open({}).await?", quote(url)),
                        Ty::Unit,
                    )),
                    _ => Err(Skip::error("driver.get() requires a string literal URL")),
                },
                "maximize_window" if args.is_empty() => {
                    Ok(Rendered::awaiting("sb.maximize_window().await?", Ty::Unit))
                }
                "back" if args.is_empty() => {
                    Ok(Rendered::awaiting("sb.go_back().await?", Ty::Unit))
                }
                "forward" if args.is_empty() => {
                    Ok(Rendered::awaiting("sb.go_forward().await?", Ty::Unit))
                }
                "refresh" if args.is_empty() => {
                    Ok(Rendered::awaiting("sb.refresh().await?", Ty::Unit))
                }
                "quit" | "close" => Ok(Rendered::plain("", Ty::Unit)),
                other => Err(Skip::warn(format!(
                    "unsupported Selenium call 'driver.{other}'"
                ))),
            });
        }
        if let Some(locator_args) = find_element_args(&self.receivers, &self.selenium_drivers, base)
        {
            return Some(match parse_locator(locator_args) {
                Ok(locator) => render_element_method(&locator, method, args),
                Err(skip) => Err(skip),
            });
        }
        if let Expr::Name(var) = &**base
            && let Some(locator) = self.selenium_elements.get(*var).cloned()
        {
            return Some(render_element_method(&locator, method, args));
        }
        None
    }

    /// Whether `func` targets a raw Selenium driver/element call that awaits.
    pub(super) fn is_selenium_await_call(&self, func: &Expr<'src, A>) -> bool {
        let Expr::Attr(base, _) = func else {
            return false;
        };
        is_driver_expr(&self.receivers, &self.selenium_drivers, base)
            || find_element_args(&self.receivers, &self.selenium_drivers, base).is_some()
            || matches!(&**base, Expr::Name(var) if self.selenium_elements.contains_key(*var))
    }

    /// Handles `el.text` on a Selenium element variable and `driver.title` reads.
    pub(super) fn try_selenium_attr(
        &self,
        base: &Expr<'src, A>,
        attr: &str,
    ) -> Option<TResult<Rendered>> {
        if is_driver_expr(&self.receivers, &self.selenium_drivers, base) && attr == "title" {
            return Some(Ok(Rendered::awaiting("sb.title().await?", Ty::String)));
        }
        if let Expr::Name(var) = base
            && let Some(locator) = self.selenium_elements.get(*var)
        {
            return Some(match (locator, attr) {
                (SeleniumLocator::Selector(css), "text") => Ok(Rendered::awaiting(
                    format!("sb.text({}).await?", quote(css)),
                    Ty::String,
                )),
                _ => Err(Skip::warn(
                    "this read operation is only supported for element variables with a CSS or XPath locator",
                )),
            });
        }
        None
    }
}

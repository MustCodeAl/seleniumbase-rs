//! Pure CDP tests: Python's `sb_cdp.Chrome()` and CDP Mode calls as `Page`
//! and `Locator` calls of the pure CDP engine (`sb_cdp`).
//!
//! The calls are the ones the action recorder writes for its pure CDP
//! programs (`src/api/recorder/cdp.rs`) and the ones the examples port
//! (`tests/examples_parity/cdp.rs`) uses, so they are known to compile.

use std::alloc::Allocator;

use super::ast::{Arg, Expr};
use super::table::{ASSERT_TIMEOUT, BY, Fill, HTML, K, P, TIMEOUT, by_named, n, omit, s, sd};
use super::tr::{Rendered, Skip, TResult, Tr, Ty, bind_in, compare_operand, quote};
use crate::common::arena::ScratchArena;

/// A Python method and the pure CDP statement that does the same.
struct CdpCall {
    /// The Python names.
    py: &'static [&'static str],
    /// The Python parameters.
    params: &'static [P],
    /// The Rust expression; `{0}`, `{1}` are the arguments in order.
    code: &'static str,
    /// What it gives back.
    ty: Ty,
    /// The names it needs from `seleniumbase_rs::sb_cdp`.
    imports: &'static [&'static str],
}

/// A call that gives back nothing.
const fn unit(py: &'static [&'static str], params: &'static [P], code: &'static str) -> CdpCall {
    CdpCall {
        py,
        params,
        code,
        ty: Ty::Unit,
        imports: &[],
    }
}

/// A call that needs imports.
const fn importing(
    py: &'static [&'static str],
    params: &'static [P],
    code: &'static str,
    imports: &'static [&'static str],
) -> CdpCall {
    CdpCall {
        py,
        params,
        code,
        ty: Ty::Unit,
        imports,
    }
}

/// A call that gives back a value.
const fn value(
    py: &'static [&'static str],
    params: &'static [P],
    code: &'static str,
    ty: Ty,
) -> CdpCall {
    CdpCall {
        py,
        params,
        code,
        ty,
        imports: &[],
    }
}

/// The `selector, by, timeout` of an action on one element.
const ON: &[P] = &[s("selector"), BY, TIMEOUT];

/// The `selector, by, timeout` of an assertion on one element.
const ASSERT_ON: &[P] = &[s("selector"), BY, ASSERT_TIMEOUT];

/// The `text, selector, by, timeout` of a text assertion.
const TEXT_ON: &[P] = &[s("text"), sd("selector", HTML), BY, ASSERT_TIMEOUT];

/// The `dropdown_selector, option, dropdown_by, timeout` of a select call.
const SELECT: &[P] = &[
    s("dropdown_selector"),
    s("option"),
    by_named("dropdown_by"),
    TIMEOUT,
];

/// Pure CDP method mappings checked before `BaseCase` fallbacks.
static CDP_TABLE: &[CdpCall] = &[
    unit(
        &["goto", "open", "visit", "open_url"],
        &[s("url")],
        "page.goto({0}).await?",
    ),
    unit(&["go_back"], &[], "page.back().await?"),
    unit(&["go_forward"], &[], "page.forward().await?"),
    unit(
        &["refresh", "refresh_page", "reload_page"],
        &[],
        "page.reload().await?",
    ),
    unit(&["maximize_window"], &[], "page.window().maximize().await?"),
    unit(&["click"], ON, "page.locator({0}).click().await?"),
    unit(
        &["human_click", "uc_click"],
        ON,
        "page.human_click({0}).await?",
    ),
    unit(
        &["double_click"],
        ON,
        "page.locator({0}).double_click().await?",
    ),
    unit(
        &["right_click", "context_click"],
        ON,
        "page.locator({0}).right_click().await?",
    ),
    unit(
        &["hover", "hover_on_element", "hover_over_element"],
        ON,
        "page.locator({0}).hover().await?",
    ),
    unit(&["clear"], ON, "page.locator({0}).clear().await?"),
    unit(
        &["submit"],
        &[s("selector"), BY],
        "page.locator({0}).submit().await?",
    ),
    unit(
        &["scroll_to"],
        ON,
        "page.locator({0}).scroll_into_view().await?",
    ),
    unit(
        &["highlight", "flash"],
        &[s("selector"), BY, omit("loops"), omit("scroll"), TIMEOUT],
        "page.locator({0}).flash().await?",
    ),
    unit(
        &["type", "update_text", "fill"],
        &[s("selector"), s("text"), BY, TIMEOUT, omit("retry")],
        "page.locator({0}).type_text({1}).await?",
    ),
    unit(
        &["human_type", "uc_type"],
        &[s("selector"), s("text"), BY, TIMEOUT],
        "page.human_type({0}, {1}).await?",
    ),
    value(
        &["markdown", "get_markdown"],
        &[],
        "page.markdown().await?",
        Ty::String,
    ),
    unit(&["fill_form"], &[s("data")], "page.fill_form({0}).await?"),
    unit(
        &["add_text", "send_keys", "press_keys"],
        &[s("selector"), s("text"), BY, TIMEOUT],
        "page.locator({0}).send_keys({1}).await?",
    ),
    unit(
        &["set_value"],
        &[s("selector"), s("text"), BY, TIMEOUT, omit("scroll")],
        "page.locator({0}).set_value({1}).await?",
    ),
    unit(
        &["check_if_unchecked"],
        &[s("selector"), BY],
        "page.locator({0}).check().await?",
    ),
    unit(
        &["uncheck_if_checked"],
        &[s("selector"), BY],
        "page.locator({0}).uncheck().await?",
    ),
    importing(
        &["select_option_by_text"],
        SELECT,
        "page.locator({0}).select_option(SelectBy::Text({1})).await?",
        &["SelectBy"],
    ),
    importing(
        &["select_option_by_value"],
        SELECT,
        "page.locator({0}).select_option(SelectBy::Value({1})).await?",
        &["SelectBy"],
    ),
    importing(
        &["select_option_by_index"],
        &[
            s("dropdown_selector"),
            n("option"),
            by_named("dropdown_by"),
            TIMEOUT,
        ],
        "page.locator({0}).select_option(SelectBy::Index({1})).await?",
        &["SelectBy"],
    ),
    unit(
        &["drag_and_drop"],
        &[
            s("drag_selector"),
            s("drop_selector"),
            by_named("drag_by"),
            by_named("drop_by"),
            TIMEOUT,
            omit("jquery"),
        ],
        "page.locator({0}).drag_to(&page.locator({1})).await?",
    ),
    unit(
        &["hover_and_click"],
        &[
            s("hover_selector"),
            s("click_selector"),
            by_named("hover_by"),
            by_named("click_by"),
            TIMEOUT,
        ],
        "page.locator({0}).hover().await?; page.locator({1}).click().await?",
    ),
    unit(
        &["nested_click"],
        &[s("parent_selector"), s("selector"), BY, TIMEOUT],
        "page.locator({0}).locator({1}).click().await?",
    ),
    unit(
        &["click_visible_elements"],
        &[s("selector"), BY, omit("limit"), TIMEOUT],
        "for element in page.locator({0}).visible().all_waiting().await? { element.click().await?; }",
    ),
    unit(
        &["assert_element", "assert_element_visible"],
        ASSERT_ON,
        "page.locator({0}).expect().to_be_visible().await?",
    ),
    unit(
        &["assert_element_present"],
        ASSERT_ON,
        "page.locator({0}).expect().to_exist().await?",
    ),
    unit(
        &["assert_element_not_visible"],
        ASSERT_ON,
        "page.locator({0}).expect().not().to_be_visible().await?",
    ),
    unit(
        &["assert_text", "assert_text_visible"],
        TEXT_ON,
        "page.locator({1}).expect().to_contain_text({0}).await?",
    ),
    unit(
        &["assert_exact_text"],
        TEXT_ON,
        "page.locator({1}).expect().to_have_text({0}).await?",
    ),
    unit(
        &["assert_text_not_visible"],
        TEXT_ON,
        "page.locator({1}).expect().not().to_contain_text({0}).await?",
    ),
    unit(
        &["assert_exact_text_not_visible"],
        TEXT_ON,
        "page.locator({1}).expect().not().to_have_text({0}).await?",
    ),
    unit(
        &["assert_attribute"],
        &[
            s("selector"),
            s("attribute"),
            s("value"),
            BY,
            ASSERT_TIMEOUT,
        ],
        "page.locator({0}).expect().to_have_attribute({1}, {2}).await?",
    ),
    unit(
        &["assert_title"],
        &[s("title")],
        "page.expect().to_have_title({0}).await?",
    ),
    unit(
        &["assert_title_contains"],
        &[s("substring")],
        "page.expect().to_contain_title({0}).await?",
    ),
    unit(
        &["assert_url"],
        &[s("url")],
        "page.expect().to_have_url({0}).await?",
    ),
    unit(
        &["assert_url_contains"],
        &[s("substring")],
        "page.expect().to_contain_url({0}).await?",
    ),
    importing(
        &["wait_for_element", "wait_for_element_visible"],
        ON,
        "page.locator({0}).wait_for(State::Visible).await?",
        &["State"],
    ),
    importing(
        &["wait_for_element_present"],
        ON,
        "page.locator({0}).wait_for(State::Present).await?",
        &["State"],
    ),
    importing(
        &["wait_for_element_absent"],
        ON,
        "page.locator({0}).wait_for(State::Absent).await?",
        &["State"],
    ),
    importing(
        &["wait_for_element_not_visible"],
        ON,
        "page.locator({0}).wait_for(State::Hidden).await?",
        &["State"],
    ),
    unit(
        &["wait_for_ready_state_complete"],
        &[omit("timeout")],
        "page.wait_for_load().await?",
    ),
    value(
        &["is_selected", "is_checked"],
        &[s("selector"), BY],
        "page.locator({0}).is_selected().await?",
        Ty::Bool,
    ),
    value(
        &["get_text"],
        ON,
        "page.locator({0}).text().await?",
        Ty::String,
    ),
    unit(
        &["clear_local_storage"],
        &[],
        "page.local_storage().clear().await?",
    ),
    unit(
        &["delete_all_cookies"],
        &[],
        "page.cookies().clear().await?",
    ),
    importing(
        &["scroll_to_top"],
        &[],
        "page.scroll(Scroll::Top).await?",
        &["Scroll"],
    ),
    importing(
        &["scroll_to_bottom"],
        &[],
        "page.scroll(Scroll::Bottom).await?",
        &["Scroll"],
    ),
    unit(
        &["sleep"],
        &[P {
            name: "seconds",
            kind: K::Float,
            fill: Fill::Required,
        }],
        "tokio::time::sleep(std::time::Duration::from_secs_f64({0})).await",
    ),
    value(
        &["is_element_present"],
        ON,
        "page.locator({0}).count().await.map(|c| c > 0).unwrap_or(false)",
        Ty::Bool,
    ),
    value(
        &["is_element_visible"],
        ON,
        "page.locator({0}).is_visible().await.unwrap_or(false)",
        Ty::Bool,
    ),
    value(
        &["get_endpoint_url"],
        &[],
        "\"http://127.0.0.1:9222\".to_string()",
        Ty::String,
    ),
    value(
        &["get_current_url", "current_url"],
        &[],
        "page.url().await?",
        Ty::String,
    ),
    unit(
        &["save_screenshot_to_logs", "save_screenshot"],
        &[],
        "page.screenshot().await?",
    ),
    importing(
        &["scroll_down"],
        &[n("amount")],
        "page.scroll(Scroll::By(({0} as f64) * 40.0)).await?",
        &["Scroll"],
    ),
    importing(
        &["scroll_up"],
        &[n("amount")],
        "page.scroll(Scroll::By(-(({0} as f64) * 40.0))).await?",
        &["Scroll"],
    ),
    importing(
        &["scroll_by_y"],
        &[n("y")],
        "page.scroll(Scroll::By({0} as f64)).await?",
        &["Scroll"],
    ),
    unit(&["reconnect"], &[], "page.reload().await?"),
    unit(&["switch_to_default_driver", "switch_to_driver"], &[], ""),
    unit(
        &["set_messenger_theme"],
        &[s("theme")],
        "page.set_messenger_theme({0}).await?",
    ),
    unit(
        &["remove_elements", "remove_element"],
        ON,
        "page.evaluate(&format!(\"document.querySelectorAll('{{}}').forEach(el => el.remove())\", {0})).await?",
    ),
    unit(&["gui_click_element"], ON, "page.human_click({0}).await?"),
    unit(
        &[
            "uc_gui_click_captcha",
            "uc_gui_handle_captcha",
            "uc_click_captcha",
        ],
        &[],
        "page.solve_captcha().await?",
    ),
    unit(
        &["uc_gui_press_keys", "uc_gui_press_key", "uc_gui_write"],
        &[s("key")],
        "page.keyboard().press({0}).await?",
    ),
    unit(&["post_message"], &[s("message")], "println!(\"{}\", {0})"),
];

/// `template` with each `{N}` replaced by the Nth argument.
fn fill_template(template: &str, args: &[String]) -> String {
    let bytes = template.as_bytes();
    let extra: usize = args.iter().map(String::len).sum();
    let mut out = String::with_capacity(template.len() + extra);
    let mut idx = 0;
    let mut copy_from = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'{' {
            let mut end = idx + 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > idx + 1
                && end < bytes.len()
                && bytes[end] == b'}'
                && let Some(arg) = template[idx + 1..end]
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| args.get(n))
            {
                out.push_str(&template[copy_from..idx]);
                out.push_str(arg);
                idx = end + 1;
                copy_from = idx;
                continue;
            }
        }
        idx += 1;
    }
    out.push_str(&template[copy_from..]);
    out
}

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// A call of a CDP Mode method (`sb.cdp.click(..)` or a method of
    /// `sb_cdp.Chrome()`).
    pub(super) fn cdp_call(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        if let Some(rendered) = self.cdp_special_call(method, args)? {
            return Ok(rendered);
        }
        let Some(entry) = CDP_TABLE.iter().find(|entry| entry.py.contains(&method)) else {
            return Err(Skip::warn(format!(
                "SeleniumBase CDP method '{method}' needs manual migration"
            )));
        };
        let scratch = ScratchArena::<512>::new();
        let bound = bind_in(entry.params, args, scratch.allocator())?;
        let rust_args = self.rust_arguments_in(entry.params, &bound, scratch.allocator())?;
        self.imports.extend(entry.imports.iter().copied());
        let code = fill_template(entry.code, &rust_args);
        let awaits = code.contains(".await");
        Ok(Rendered {
            code,
            ty: entry.ty.clone(),
            awaits,
        })
    }

    /// Handles CDP Mode calls with custom argument defaults, shapes, or imports.
    fn cdp_special_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Option<Rendered>> {
        let rendered = match method {
            "quit"
            | "disconnect"
            | "stop"
            | "close_browser"
            | "switch_to_default_driver"
            | "switch_to_driver" => Rendered::plain("", Ty::Unit),
            "activate_cdp_mode" => match args.first() {
                // `activate_cdp_mode(url)` opens the page; without one the
                // fixture's page is the CDP page already.
                Some(Arg::Pos(url)) => {
                    let url = self.str_arg(url)?;
                    Rendered::awaiting(format!("page.goto({url}).await?"), Ty::Unit)
                }
                _ => Rendered::plain("", Ty::Unit),
            },
            "assert_true" | "assert_false" | "assert_equal" | "assert_not_equal" | "assert_in"
            | "assert_not_in" => self.cdp_assert(method, args)?,
            "click_link" | "click_link_text" => self.cdp_link("link=", args)?,
            "click_partial_link" | "click_partial_link_text" => self.cdp_link("p_link=", args)?,
            "open_new_tab" => {
                Rendered::awaiting("let page = page.browser().new_page().await?", Ty::Unit)
            }
            "switch_to_tab" => {
                let index = match args.first() {
                    Some(Arg::Pos(index)) => self.argument(K::Int, index)?,
                    _ => return Err(Skip::error("the 'tab' argument is missing")),
                };
                Rendered::awaiting(
                    format!("let page = page.browser().pages().await?.remove({index})"),
                    Ty::Unit,
                )
            }
            "scroll_down" | "scroll_up" | "scroll_by_y" => self.cdp_scroll(method, args),
            "save_screenshot_to_logs" | "save_screenshot" => {
                Rendered::awaiting("page.screenshot().await?", Ty::Unit)
            }
            "solve_captcha"
            | "uc_gui_click_captcha"
            | "uc_gui_handle_captcha"
            | "uc_click_captcha" => Rendered::awaiting("page.solve_captcha().await?", Ty::Unit),
            "internalize_links" => Rendered::awaiting("page.internalize_links().await?", Ty::Unit),
            "get_endpoint_url" => {
                Rendered::plain("\"http://127.0.0.1:9222\".to_string()", Ty::String)
            }
            "get_current_url" => Rendered::awaiting("page.url().await?", Ty::String),
            "reconnect" => Rendered::awaiting("page.reload().await?", Ty::Unit),
            "uc_gui_press_keys" | "uc_gui_press_key" | "uc_gui_write" => {
                let key = self.first_expr_or(args, "\"Enter\"");
                Rendered::awaiting(format!("page.keyboard().press({key}).await?"), Ty::Unit)
            }
            "post_message" => {
                let msg = self.first_expr_or(args, "\"\"");
                Rendered::plain(format!("println!(\"{{}}\", {msg})"), Ty::Unit)
            }
            "set_messenger_theme" => {
                let theme = self.first_expr_or(args, "\"default\"");
                Rendered::awaiting(
                    format!("page.set_messenger_theme({theme}).await?"),
                    Ty::Unit,
                )
            }
            "wait_for_timeout" => {
                let ms = self.first_expr_or(args, "1000");
                Rendered::awaiting(
                    format!("tokio::time::sleep(std::time::Duration::from_millis({ms})).await"),
                    Ty::Unit,
                )
            }
            _ => return self.cdp_selector_call(method, args),
        };
        Ok(Some(rendered))
    }

    fn first_expr_or(&mut self, args: &[Arg<'src, A>], default: &str) -> String {
        match args.first() {
            Some(Arg::Pos(val)) => match self.expr(val) {
                Ok(rendered) => rendered.code,
                Err(_) => default.to_owned(),
            },
            _ => default.to_owned(),
        }
    }

    fn cdp_scroll(&mut self, method: &str, args: &[Arg<'src, A>]) -> Rendered {
        let fallback = if method == "scroll_up" {
            "-300.0"
        } else {
            "300.0"
        };
        let amount = match args.first() {
            Some(Arg::Pos(val)) => match self.expr(val) {
                Ok(rendered) if method == "scroll_down" => {
                    format!("({} as f64) * 40.0", rendered.operand())
                }
                Ok(rendered) if method == "scroll_up" => {
                    format!("-(({} as f64) * 40.0)", rendered.operand())
                }
                Ok(rendered) => format!("{} as f64", rendered.operand()),
                Err(_) => fallback.to_owned(),
            },
            _ => fallback.to_owned(),
        };
        self.imports.insert("Scroll");
        Rendered::awaiting(
            format!("page.scroll(Scroll::By({amount})).await?"),
            Ty::Unit,
        )
    }

    fn cdp_selector_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Option<Rendered>> {
        let rendered = match method {
            "find_element" | "select" | "query_selector" => {
                let selector = self.one_selector(method, args)?;
                Rendered::plain(format!("page.locator({selector})"), Ty::Locator)
            }
            "find_elements" | "select_all" | "query_selector_all" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!("page.locator({selector}).all_waiting().await?"),
                    Ty::List(Box::new(Ty::Locator)),
                )
            }
            "scroll_into_view" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!("page.locator({selector}).scroll_into_view().await?"),
                    Ty::Unit,
                )
            }
            "click_if_visible" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!(
                        "if page.locator({selector}).is_visible().await.unwrap_or(false) {{ let _ = page.locator({selector}).click().await; }}"
                    ),
                    Ty::Unit,
                )
            }
            "remove_elements" | "remove_element" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!(
                        "page.evaluate(&format!(\"document.querySelectorAll('{{}}').forEach(el => el.remove())\", {selector})).await?"
                    ),
                    Ty::Unit,
                )
            }
            "is_element_present" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!(
                        "page.locator({selector}).count().await.map(|c| c > 0).unwrap_or(false)"
                    ),
                    Ty::Bool,
                )
            }
            "is_element_visible" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(
                    format!("page.locator({selector}).is_visible().await.unwrap_or(false)"),
                    Ty::Bool,
                )
            }
            "gui_click_element" => {
                let selector = self.one_selector(method, args)?;
                Rendered::awaiting(format!("page.human_click({selector}).await?"), Ty::Unit)
            }
            "wait_for_selector" => {
                let selector = self.one_selector(method, args)?;
                self.imports.insert("State");
                Rendered::awaiting(
                    format!("page.locator({selector}).wait_for(State::Visible).await?"),
                    Ty::Unit,
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(rendered))
    }

    /// `assert_true`, `assert_equal` and `assert_in` as Rust assertions: the
    /// pure CDP engine has no `sb` to call them on.
    fn cdp_assert(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let code = match method {
            "assert_true" | "assert_false" => {
                let [Arg::Pos(test)] = args else {
                    return Err(Skip::error(format!("{method} takes one value")));
                };
                let condition = self.condition(test)?;
                if method == "assert_true" {
                    format!("assert!({})", condition.code)
                } else {
                    format!("assert!(!{})", condition.operand())
                }
            }
            "assert_equal" | "assert_not_equal" => {
                let (first, second) = Self::two_values(args, method)?;
                let lhs = compare_operand(&self.expr(first)?)?;
                let rhs = compare_operand(&self.expr(second)?)?;
                let name = if method == "assert_equal" {
                    "assert_eq"
                } else {
                    "assert_ne"
                };
                format!("{name}!({lhs}, {rhs})")
            }
            "assert_in" | "assert_not_in" => {
                let (first, second) = Self::two_values(args, method)?;
                let found = self.membership(first, second, method == "assert_not_in")?;
                format!("assert!({})", found.code)
            }
            _ => return Err(Skip::warn(format!("{method} is not translated"))),
        };
        Ok(Rendered::plain(code, Ty::Unit))
    }

    /// A click on the link whose text is the argument; `prefix` is `link=` or
    /// `p_link=`.
    fn cdp_link(&mut self, prefix: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let Some(Arg::Pos(text)) = args.first() else {
            return Err(Skip::error("the 'link_text' argument is missing"));
        };
        let selector = match text {
            Expr::Str(text) => quote(&format!("{prefix}{text}")),
            other => format!("&format!(\"{prefix}{{}}\", {})", self.str_arg(other)?),
        };
        Ok(Rendered::awaiting(
            format!("page.locator({selector}).click().await?"),
            Ty::Unit,
        ))
    }
}

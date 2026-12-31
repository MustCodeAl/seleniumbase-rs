//! Pure CDP tests: Python's `sb_cdp.Chrome()` and CDP Mode calls as `Page`
//! and `Locator` calls of the pure CDP engine (`sb_cdp`).
//!
//! The calls are the ones the action recorder writes for its pure CDP
//! programs (`src/api/recorder/cdp.rs`) and the ones the examples port
//! (`tests/examples_parity/cdp.rs`) uses, so they are known to compile.

use std::alloc::Allocator;

use super::ast::{Arg, Expr};
use super::expr::map_color_scheme_variant;
use super::table::{
    ASSERT_TIMEOUT, BY, Fill, HTML, K, P, TIMEOUT, WAIT_TIMEOUT, by_named, drop, n, omit, s, sd,
};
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
    unit(&["minimize_window"], &[], "page.window().minimize().await?"),
    unit(
        &["set_window_size"],
        &[n("width"), n("height")],
        "page.window().set_bounds(0, 0, {0}, {1}).await?",
    ),
    unit(
        &["set_window_position"],
        &[n("x"), n("y")],
        "{ let bounds = page.window().bounds().await?; page.window().set_bounds({0}, {1}, bounds.width, bounds.height).await?; }",
    ),
    unit(
        &["bring_active_window_to_front"],
        &[],
        "page.bring_to_front().await?",
    ),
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
        &["assert_element_absent", "assert_element_not_present"],
        ASSERT_ON,
        "page.locator({0}).expect().not().to_exist().await?",
    ),
    unit(
        &["assert_downloaded_file"],
        &[s("file"), WAIT_TIMEOUT, drop("browser")],
        "page.assert_downloaded_file({0}, {1}).await?",
    ),
    unit(
        &["assert_no_js_errors"],
        &[omit("exclude")],
        "page.assert_no_js_errors().await?",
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
        &["wait_for_text"],
        TEXT_ON,
        "page.locator({1}).expect().to_contain_text({0}).await?",
    ),
    unit(
        &["wait_for_exact_text"],
        TEXT_ON,
        "page.locator({1}).expect().to_have_text({0}).await?",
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
    value(
        &["get_attribute"],
        &[
            s("selector"),
            s("attribute"),
            BY,
            TIMEOUT,
            omit("hard_fail"),
        ],
        "page.locator({0}).attribute({1}).await?.unwrap_or_default()",
        Ty::String,
    ),
    unit(
        &["set_attribute"],
        &[s("selector"), s("attribute"), s("value"), BY, TIMEOUT],
        "page.locator({0}).set_attribute({1}, {2}).await?",
    ),
    value(
        &["is_element_enabled", "is_enabled"],
        &[s("selector"), BY],
        "page.locator({0}).is_enabled().await.unwrap_or(false)",
        Ty::Bool,
    ),
    value(
        &["get_title", "get_page_title"],
        &[],
        "page.title().await?",
        Ty::String,
    ),
    value(
        &["get_page_source"],
        &[],
        "page.content().await?",
        Ty::String,
    ),
    value(
        &["execute_script", "evaluate"],
        &[s("script")],
        "page.evaluate({0}).await?",
        Ty::Unknown,
    ),
    value(
        &["get_user_agent"],
        &[],
        "page.user_agent().await?",
        Ty::String,
    ),
    value(
        &["get_locale_code"],
        &[],
        "page.locale_code().await?",
        Ty::String,
    ),
    value(&["get_origin"], &[], "page.origin().await?", Ty::String),
    value(&["is_online"], &[], "page.is_online().await?", Ty::Bool),
    value(
        &["get_gui_element_rect"],
        ON,
        "page.locator({0}).screen_rect().await?",
        Ty::Unknown,
    ),
    value(
        &["get_screen_rect"],
        &[],
        "page.screen_rect().await?",
        Ty::Unknown,
    ),
    unit(
        &["clear_local_storage"],
        &[],
        "page.local_storage().clear().await?",
    ),
    unit(
        &["clear_session_storage"],
        &[],
        "page.session_storage().clear().await?",
    ),
    value(
        &["get_local_storage_item"],
        &[s("key")],
        "page.local_storage().get({0}).await?.unwrap_or_default()",
        Ty::String,
    ),
    unit(
        &["set_local_storage_item"],
        &[s("key"), s("value")],
        "page.local_storage().set({0}, {1}).await?",
    ),
    unit(
        &["remove_local_storage_item"],
        &[s("key")],
        "page.local_storage().remove({0}).await?",
    ),
    value(
        &["get_session_storage_item"],
        &[s("key")],
        "page.session_storage().get({0}).await?.unwrap_or_default()",
        Ty::String,
    ),
    unit(
        &["set_session_storage_item"],
        &[s("key"), s("value")],
        "page.session_storage().set({0}, {1}).await?",
    ),
    unit(
        &["remove_session_storage_item"],
        &[s("key")],
        "page.session_storage().remove({0}).await?",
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
    unit(
        &["save_as_pdf_to_logs", "save_as_pdf", "print_to_pdf"],
        &[omit("name")],
        "page.pdf().await?",
    ),
    unit(
        &[
            "save_page_source_to_logs",
            "save_page_source",
            "save_as_html_to_logs",
        ],
        &[omit("name")],
        "page.content().await?",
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
    importing(
        &["set_messenger_theme"],
        &[s("theme")],
        "page.set_messenger_theme({0}.parse::<MessengerTheme>()?).await?",
        &["MessengerTheme"],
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
        &[s("text")],
        "page.keyboard().type_text({0}).await?",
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

fn lookup_cdp_entry(method: &str) -> Option<&'static CdpCall> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let mut map = HashMap::with_capacity(CDP_TABLE.len() * 2);
        for (pos, entry) in CDP_TABLE.iter().enumerate() {
            for &alias in entry.py {
                map.entry(alias).or_insert(pos);
            }
        }
        map
    });
    index.get(method).and_then(|&pos| CDP_TABLE.get(pos))
}

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// A call of a CDP Mode method (`sb.cdp.click(..)` or a method of
    /// `sb_cdp.Chrome()`).
    pub(super) fn cdp_call(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        if let Some(rendered) = self.cdp_special_call(method, args)? {
            return Ok(rendered);
        }
        let Some(entry) = lookup_cdp_entry(method) else {
            return Err(Skip::warn(format!(
                "SeleniumBase CDP method '{method}' needs manual migration"
            )));
        };
        let scratch = ScratchArena::<512>::new();
        let bound = bind_in(entry.params, args, scratch.allocator())?;
        let rust_args = self.rust_arguments_in(entry.params, &bound, scratch.allocator())?;
        self.imports.extend(entry.imports.iter().copied());
        let code = self.scope_cdp_locator(&fill_template(entry.code, &rust_args));
        let awaits = code.contains(".await");
        Ok(Rendered {
            code,
            ty: entry.ty.clone(),
            awaits,
        })
    }

    /// Formats `page.locator(target)` scoped inside `self.active_frame` when active.
    fn cdp_locator_expr(&self, target: &str) -> String {
        match &self.active_frame {
            Some(frame) => format!("page.locator({frame}).locator({target})"),
            None => format!("page.locator({target})"),
        }
    }

    /// Scopes `page.locator(` occurrences inside a template-rendered CDP snippet when `active_frame` is set.
    fn scope_cdp_locator(&self, code: &str) -> String {
        match &self.active_frame {
            Some(frame) => {
                code.replace("page.locator(", &format!("page.locator({frame}).locator("))
            }
            None => code.to_owned(),
        }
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
            "save_as_pdf_to_logs" | "save_as_pdf" | "print_to_pdf" => {
                Rendered::awaiting("page.pdf().await?", Ty::Unit)
            }
            "save_page_source_to_logs" | "save_page_source" | "save_as_html_to_logs" => {
                Rendered::awaiting("page.content().await?", Ty::Unit)
            }
            "save_data_to_logs" => {
                let data = match args.first() {
                    Some(Arg::Pos(expr)) => self.str_arg(expr)?,
                    _ => return Err(Skip::error("save_data_to_logs expects a data string")),
                };
                Rendered::plain(format!("page.save_data_to_logs({data})?"), Ty::Unit)
            }
            "append_data_to_logs" => {
                let data = match args.first() {
                    Some(Arg::Pos(expr)) => self.str_arg(expr)?,
                    _ => return Err(Skip::error("append_data_to_logs expects a data string")),
                };
                Rendered::plain(format!("page.append_data_to_logs({data})?"), Ty::Unit)
            }
            "switch_to_frame" | "set_content_to_frame" => {
                let selector = self.one_selector(method, args)?;
                self.active_frame = Some(selector);
                Rendered::plain("", Ty::Unit)
            }
            "switch_to_default_content"
            | "switch_to_parent_frame"
            | "set_content_to_default"
            | "set_content_to_parent" => {
                self.active_frame = None;
                Rendered::plain("", Ty::Unit)
            }
            "gui_drag_drop_points" => self.cdp_drag_drop_points(args)?,
            "js_errors" | "get_js_errors" => {
                Rendered::awaiting("page.js_errors().await?", Ty::List(Box::new(Ty::String)))
            }
            "bring_to_front" => {
                if args.is_empty() {
                    Rendered::awaiting("page.bring_to_front().await?", Ty::Unit)
                } else {
                    let selector = self.one_selector(method, args)?;
                    let loc = self.cdp_locator_expr(&selector);
                    Rendered::awaiting(format!("{loc}.scroll_into_view().await?"), Ty::Unit)
                }
            }
            "add_init_script" => {
                let script = match args.first() {
                    Some(Arg::Pos(expr)) => self.str_arg(expr)?,
                    _ => return Err(Skip::error("add_init_script expects a script string")),
                };
                Rendered::awaiting(
                    format!("page.add_init_script({script}).await?"),
                    Ty::Unknown,
                )
            }
            _ => {
                if let Some(rendered) = self.cdp_emulation_and_ui_call(method, args)? {
                    return Ok(Some(rendered));
                }
                return self.cdp_selector_call(method, args);
            }
        };
        Ok(Some(rendered))
    }

    fn cdp_emulation_and_ui_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Option<Rendered>> {
        let rendered = match method {
            "emulate_color_scheme" => {
                let variant = match args.first() {
                    Some(Arg::Pos(Expr::Str(scheme))) => map_color_scheme_variant(scheme.as_ref())?,
                    _ => {
                        return Err(Skip::warn(
                            "emulate_color_scheme with a non-literal scheme needs manual migration",
                        ));
                    }
                };
                self.imports.insert("ColorScheme");
                Rendered::awaiting(
                    format!("page.emulation().color_scheme(ColorScheme::{variant}).await?"),
                    Ty::Unit,
                )
            }
            "set_network_state" => {
                let method = match args.first() {
                    Some(Arg::Pos(Expr::Str(state))) => {
                        match state.trim().to_ascii_lowercase().as_str() {
                            "offline" => "go_offline",
                            "online" => "go_online",
                            other => {
                                return Err(Skip::warn(format!(
                                    "unknown network state {other:?} in set_network_state"
                                )));
                            }
                        }
                    }
                    Some(Arg::Pos(expr)) => {
                        return Err(Skip::warn(format!(
                            "set_network_state({}) needs manual migration",
                            super::tr::py_repr(expr)
                        )));
                    }
                    Some(Arg::Kw(_, _) | Arg::Spread(_)) => {
                        return Err(Skip::warn(
                            "set_network_state with keyword or spread arguments needs manual migration",
                        ));
                    }
                    None => return Err(Skip::error("set_network_state expects a state")),
                };
                Rendered::awaiting(format!("page.emulation().{method}().await?"), Ty::Unit)
            }
            "set_offline" | "set_offline_mode" => {
                let offline = match args.first() {
                    Some(Arg::Pos(expr)) => self.argument(K::Bool, expr)?,
                    _ => return Err(Skip::error("set_offline expects a boolean argument")),
                };
                let code = match offline.as_str() {
                    "true" => "page.emulation().go_offline().await?".to_owned(),
                    "false" => "page.emulation().go_online().await?".to_owned(),
                    _ => format!(
                        "page.emulation().set_network_state(if {offline} {{ seleniumbase_rs::NetworkState::Offline }} else {{ seleniumbase_rs::NetworkState::Online }}).await?"
                    ),
                };
                Rendered::awaiting(code, Ty::Unit)
            }
            "grant_permissions" => {
                let variants = self.permission_variants_from_args(args)?;
                self.imports.insert("Permission");
                let items: Vec<String> = variants
                    .into_iter()
                    .map(|v| format!("Permission::{v}"))
                    .collect();
                Rendered::awaiting(
                    format!(
                        "page.browser().grant_permissions(&[{}]).await?",
                        items.join(", ")
                    ),
                    Ty::Unit,
                )
            }
            "reset_permissions" => {
                Rendered::awaiting("page.browser().reset_permissions().await?", Ty::Unit)
            }
            "solve_captcha"
            | "uc_gui_click_captcha"
            | "uc_gui_handle_captcha"
            | "uc_click_captcha" => Rendered::awaiting("page.solve_captcha().await?", Ty::Unit),
            "internalize_links" => Rendered::awaiting(
                "page.evaluate(\"document.querySelectorAll('a[target=\\\"_blank\\\"]').forEach(a => a.removeAttribute('target'))\").await?",
                Ty::Unit,
            ),
            "get_endpoint_url" => {
                Rendered::plain("\"http://127.0.0.1:9222\".to_string()", Ty::String)
            }
            "get_current_url" => Rendered::awaiting("page.url().await?", Ty::String),
            "reconnect" => Rendered::awaiting("page.reload().await?", Ty::Unit),
            "uc_gui_write" => {
                let text = self.first_expr_or(args, "\"\"");
                Rendered::awaiting(
                    format!("page.keyboard().type_text({text}).await?"),
                    Ty::Unit,
                )
            }
            "uc_gui_press_keys" | "uc_gui_press_key" => {
                let raw = self.first_expr_or(args, "\"Enter\"");
                if let Some(key_variant) = map_cdp_key_literal(&raw) {
                    self.imports.insert("Key");
                    Rendered::awaiting(
                        format!("page.keyboard().press(Key::{key_variant}).await?"),
                        Ty::Unit,
                    )
                } else {
                    Rendered::awaiting(format!("page.keyboard().type_text({raw}).await?"), Ty::Unit)
                }
            }
            "post_message" => {
                let msg = self.first_expr_or(args, "\"\"");
                Rendered::plain(format!("println!(\"{{}}\", {msg})"), Ty::Unit)
            }
            "set_messenger_theme" => {
                let theme = self.first_expr_or(args, "\"default\"");
                self.imports.insert("MessengerTheme");
                let expr = map_messenger_theme_literal(&theme).map_or_else(
                    || format!("{theme}.parse::<MessengerTheme>()?"),
                    |v| format!("MessengerTheme::{v}"),
                );
                Rendered::awaiting(format!("page.set_messenger_theme({expr}).await?"), Ty::Unit)
            }
            "wait_for_timeout" => {
                let ms = self.first_expr_or(args, "1000");
                Rendered::awaiting(
                    format!("tokio::time::sleep(std::time::Duration::from_millis({ms})).await"),
                    Ty::Unit,
                )
            }
            _ => return Ok(None),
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

    fn cdp_drag_drop_points(&mut self, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let mut coords = Vec::with_capacity(4);
        for arg in args {
            match arg {
                Arg::Pos(expr) if coords.len() < 4 => coords.push(self.coord_float_arg(expr)?),
                Arg::Pos(_) => break,
                Arg::Kw(name, _) if *name == "timeframe" => {}
                Arg::Kw(name, _) => {
                    return Err(Skip::error(format!(
                        "the argument '{name}' is not supported"
                    )));
                }
                Arg::Spread(text) => {
                    return Err(Skip::error(format!(
                        "`{}` is not supported: write the arguments out",
                        super::tr::one_line(text)
                    )));
                }
            }
        }
        let [x1, y1, x2, y2] = coords.as_slice() else {
            return Err(Skip::error(
                "gui_drag_drop_points expects four coordinate arguments",
            ));
        };
        self.imports.insert("Point");
        Ok(Rendered::awaiting(
            format!("page.mouse().drag(Point::new({x1}, {y1}), Point::new({x2}, {y2})).await?"),
            Ty::Unit,
        ))
    }

    fn cdp_selector_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Option<Rendered>> {
        let rendered = match method {
            "find_element" | "select" | "query_selector" => {
                let selector = self.one_selector(method, args)?;
                Rendered::plain(self.cdp_locator_expr(&selector), Ty::Locator)
            }
            "find_elements" | "select_all" | "query_selector_all" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(
                    format!("{loc}.all_waiting().await?"),
                    Ty::List(Box::new(Ty::Locator)),
                )
            }
            "get_gui_element_center" | "get_element_center" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(
                    format!("{{ let c = {loc}.center().await?; (c.x, c.y) }}"),
                    Ty::Tuple(vec![Ty::Float, Ty::Float]),
                )
            }
            "scroll_into_view" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(format!("{loc}.scroll_into_view().await?"), Ty::Unit)
            }
            "click_if_visible" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(
                    format!(
                        "if {loc}.is_visible().await.unwrap_or(false) {{ let _ = {loc}.click().await; }}"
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
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(
                    format!("{loc}.count().await.map(|c| c > 0).unwrap_or(false)"),
                    Ty::Bool,
                )
            }
            "is_element_visible" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                Rendered::awaiting(
                    format!("{loc}.is_visible().await.unwrap_or(false)"),
                    Ty::Bool,
                )
            }
            "gui_click_element" => {
                let selector = self.one_selector(method, args)?;
                if self.active_frame.is_some() {
                    let loc = self.cdp_locator_expr(&selector);
                    Rendered::awaiting(format!("{loc}.click().await?"), Ty::Unit)
                } else {
                    Rendered::awaiting(format!("page.human_click({selector}).await?"), Ty::Unit)
                }
            }
            "wait_for_selector" => {
                let selector = self.one_selector(method, args)?;
                let loc = self.cdp_locator_expr(&selector);
                self.imports.insert("State");
                Rendered::awaiting(format!("{loc}.wait_for(State::Visible).await?"), Ty::Unit)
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
        let loc = self.cdp_locator_expr(&selector);
        Ok(Rendered::awaiting(
            format!("{loc}.click().await?"),
            Ty::Unit,
        ))
    }
}

/// Maps a rendered Rust string literal (e.g. `"\"Enter\""` or `"\" \""`) to a
/// [`crate::sb_cdp::Key`] variant name, returning `None` for free text or
/// non-literal expressions.
fn map_cdp_key_literal(rendered: &str) -> Option<&'static str> {
    let inner = rendered.strip_prefix('"')?.strip_suffix('"')?;
    match inner.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" | "\\n" | "\\r" => Some("Enter"),
        "tab" | "\\t" => Some("Tab"),
        "esc" | "escape" => Some("Escape"),
        "backspace" | "back_space" => Some("Backspace"),
        "delete" | "del" => Some("Delete"),
        "up" | "arrowup" | "arrow_up" => Some("ArrowUp"),
        "down" | "arrowdown" | "arrow_down" => Some("ArrowDown"),
        "left" | "arrowleft" | "arrow_left" => Some("ArrowLeft"),
        "right" | "arrowright" | "arrow_right" => Some("ArrowRight"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" | "page_up" => Some("PageUp"),
        "pagedown" | "page_down" => Some("PageDown"),
        "insert" | "ins" => Some("Insert"),
        "space" | "" if inner == " " || inner.trim().eq_ignore_ascii_case("space") => Some("Space"),
        "pause" => Some("Pause"),
        "shift" => Some("Shift"),
        "control" | "ctrl" => Some("Control"),
        "alt" | "option" => Some("Alt"),
        "meta" | "command" | "cmd" | "win" => Some("Meta"),
        "f1" => Some("F1"),
        "f2" => Some("F2"),
        "f3" => Some("F3"),
        "f4" => Some("F4"),
        "f5" => Some("F5"),
        "f6" => Some("F6"),
        "f7" => Some("F7"),
        "f8" => Some("F8"),
        "f9" => Some("F9"),
        "f10" => Some("F10"),
        "f11" => Some("F11"),
        "f12" => Some("F12"),
        _ => None,
    }
}

/// Maps a rendered Rust string literal (e.g. `"\"air\""`) to a
/// [`crate::sb_cdp::MessengerTheme`] variant name.
fn map_messenger_theme_literal(rendered: &str) -> Option<&'static str> {
    let inner = rendered.strip_prefix('"')?.strip_suffix('"')?;
    match inner.trim().to_ascii_lowercase().as_str() {
        "flat" => Some("Flat"),
        "future" | "default" => Some("Future"),
        "block" => Some("Block"),
        "air" => Some("Air"),
        "ice" | "dark" => Some("Ice"),
        _ => None,
    }
}

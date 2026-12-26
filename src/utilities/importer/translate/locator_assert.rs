use std::borrow::Cow;

use super::super::emit::{Helper, Line, float, rust_str, signed_whole, whole};
use super::super::parser::{Arg, Expr, FnBody, Stmt, StmtKind};
use super::super::selector::{self, Step};
use super::tables::{
    Args, AssertionPolarity, BODY_TEXT_MATCHERS, DefaultMatchMode, ElementReadTarget, Ev,
    Expectation, Flavor, JEST_PAGE_MATCHERS, JestPageAction, JestPageSpec, KeyPress,
    LOCATOR_STATE_MATCHERS, Lit, MatchMode, Matcher, NODE_ASSERT_MATCHERS, ORDER_OPS,
    PAGE_TEXT_MATCHERS, Subject, TResult, Translator, Ty, VALUE_MATCHERS, assert_line,
    assert_null_line, assert_truthy_line, check_options, code, code_line, eq_line, key_press,
    lookup_matcher, not_converted, not_modifier, option, parse_clock_duration_ms,
    parse_clock_iso_ms, regex_text,
};
use crate::utils::selectors::SelectorRef;

impl Translator<'_> {
    pub(super) fn selector(&mut self, expr: &Expr) -> TResult<Vec<Step>> {
        let text = match self.eval(expr)? {
            Ev::Lit(Lit::Str(text)) => text,
            Ev::Value(..) => return Err("a selector built at run time is not converted".to_owned()),
            _ => return Err("a selector that is not a string is not converted".to_owned()),
        };
        match match self.flavor {
            Flavor::Playwright => selector::playwright(&text),
            Flavor::Puppeteer => selector::puppeteer(&text),
        } {
            Ok(steps) => Ok(steps),
            Err(what) => Err(format!("{what} is not converted")),
        }
    }

    /// The steps of a method that makes a locator, or `None` for any other
    /// method. The flag says whether it finds a list (`$$`).
    pub(super) fn locator_steps(
        &mut self,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Option<(Vec<Step>, bool)>> {
        let exact = |this: &mut Self, options: &[(Cow<'_, str>, &Expr)]| -> TResult<bool> {
            option(options, "exact")
                .map(|value| this.boolean(value))
                .transpose()
                .map(|exact| exact.unwrap_or(false))
        };
        let steps = match name {
            "locator" => {
                let mut steps = self.selector(args.need(0, "the selector")?)?;
                let options = args.options(1)?;
                check_options(name, &options, &["hasText"])?;
                if let Some(text) = option(&options, "hasText") {
                    steps.push(Step::HasText(self.literal_text(text, "hasText")?));
                }
                (steps, false)
            }
            "frameLocator" | "$" => {
                if args.pos.len() > 1 {
                    return Err(format!("`{name}()` with options is not converted"));
                }
                (self.selector(args.need(0, "the selector")?)?, false)
            }
            "$$" => (self.selector(args.need(0, "the selector")?)?, true),
            "$x" => {
                let xpath = self.literal_text(args.need(0, "the XPath")?, "XPath")?;
                (vec![Step::XPath(xpath)], true)
            }
            "getByRole" => {
                let role = self.literal_text(args.need(0, "the role")?, "role")?;
                let options = args.options(1)?;
                check_options(name, &options, &["name", "exact", "checked", "disabled"])?;
                let role_name = option(&options, "name")
                    .map(|value| self.literal_text(value, "name"))
                    .transpose()?;
                let exact = exact(self, &options)?;
                let checked = option(&options, "checked")
                    .map(|value| self.boolean(value))
                    .transpose()?;
                let disabled = option(&options, "disabled")
                    .map(|value| self.boolean(value))
                    .transpose()?;
                let step = if checked.is_none() && disabled.is_none() {
                    Step::Role {
                        role,
                        name: role_name,
                        exact,
                    }
                } else {
                    Step::RoleFiltered {
                        role,
                        name: role_name,
                        exact,
                        checked,
                        disabled,
                    }
                };
                (vec![step], false)
            }
            "getByText" | "getByLabel" | "getByPlaceholder" | "getByAltText" | "getByTitle" => {
                let text = self.literal_text(args.need(0, "the text")?, "text")?;
                let options = args.options(1)?;
                check_options(name, &options, &["exact"])?;
                let exact = exact(self, &options)?;
                let step = match name {
                    "getByText" => Step::Text { text, exact },
                    "getByLabel" => Step::Label { text, exact },
                    "getByPlaceholder" => Step::Placeholder { text, exact },
                    "getByAltText" => Step::AltText { text, exact },
                    _ => Step::Title { text, exact },
                };
                (vec![step], false)
            }
            "getByTestId" => {
                let id = self.literal_text(args.need(0, "the test id")?, "test id")?;
                (vec![Step::TestId(id)], false)
            }
            _ => return Ok(None),
        };
        Ok(Some(steps))
    }

    /// `base` with the steps applied, as Rust.
    pub(super) fn chain(&mut self, base: &str, steps: &[Step]) -> TResult<String> {
        let mut out = base.to_owned();
        for (index, step) in steps.iter().enumerate() {
            let modifier = matches!(
                step,
                Step::Nth(_) | Step::Last | Step::Visible | Step::HasText(_)
            );
            if index == 0 && base == "page" && modifier {
                return Err(
                    "a selector that starts with a position or a filter is not converted"
                        .to_owned(),
                );
            }
            match step {
                Step::Css(css) => {
                    let arg = self.css_arg(css);
                    out.push_str(&format!(".locator({arg})"));
                }
                Step::XPath(xpath) => {
                    let arg = self.xpath_arg(xpath);
                    out.push_str(&format!(".locator({arg})"));
                }
                Step::Role { role, name, exact } => {
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    let opts = self.role_options_expr(name.as_deref(), mode, None, None);
                    out.push_str(&format!(".by_role({}, {opts})", rust_str(role)));
                }
                Step::RoleFiltered {
                    role,
                    name,
                    exact,
                    checked,
                    disabled,
                } => {
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    let opts = self.role_options_expr(name.as_deref(), mode, *checked, *disabled);
                    out.push_str(&format!(".by_role({}, {opts})", rust_str(role)));
                }
                Step::Text { text, exact } => {
                    self.needs.sb_cdp.insert("TextMatch");
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    out.push_str(&format!(".by_text({}, {})", rust_str(text), mode.variant()));
                }
                Step::Label { text, exact } => {
                    self.needs.sb_cdp.insert("TextMatch");
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    out.push_str(&format!(
                        ".by_label({}, {})",
                        rust_str(text),
                        mode.variant()
                    ));
                }
                Step::Placeholder { text, exact } => {
                    self.needs.sb_cdp.insert("TextMatch");
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    out.push_str(&format!(
                        ".by_placeholder({}, {})",
                        rust_str(text),
                        mode.variant()
                    ));
                }
                Step::AltText { text, exact } => {
                    self.needs.sb_cdp.insert("TextMatch");
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    out.push_str(&format!(
                        ".by_alt_text({}, {})",
                        rust_str(text),
                        mode.variant()
                    ));
                }
                Step::Title { text, exact } => {
                    self.needs.sb_cdp.insert("TextMatch");
                    let mode = if *exact {
                        MatchMode::Exact
                    } else {
                        MatchMode::Substring
                    };
                    out.push_str(&format!(
                        ".by_title({}, {})",
                        rust_str(text),
                        mode.variant()
                    ));
                }
                Step::TestId(id) => out.push_str(&format!(".by_test_id({})", rust_str(id))),
                Step::HasText(text) => {
                    self.needs.selector_buf = true;
                    out.push_str(&format!(".locator(Selector::has_text({}))", rust_str(text)));
                }
                Step::Nth(pos) => out.push_str(&format!(".nth({pos})")),
                Step::Last => out.push_str(".last()"),
                Step::Visible => out.push_str(".visible()"),
            }
        }
        Ok(out)
    }

    fn role_options_expr(
        &mut self,
        name: Option<&str>,
        mode: MatchMode,
        checked: Option<bool>,
        disabled: Option<bool>,
    ) -> String {
        self.needs.sb_cdp.insert("RoleOptions");
        let mut opts = "RoleOptions::new()".to_owned();
        if let Some(role_name) = name {
            opts.push_str(&format!(".name({})", rust_str(role_name)));
        }
        if mode == MatchMode::Exact {
            self.needs.sb_cdp.insert("TextMatch");
            opts.push_str(".match_mode(TextMatch::Exact)");
        }
        match checked {
            Some(true) => opts.push_str(".checked()"),
            Some(false) => opts.push_str(".unchecked()"),
            None => {}
        }
        match disabled {
            Some(true) => opts.push_str(".disabled()"),
            Some(false) => opts.push_str(".enabled()"),
            None => {}
        }
        opts
    }

    fn css_arg(&mut self, css: &str) -> String {
        if matches!(SelectorRef::auto(css), SelectorRef::Css(_)) && !css.contains(":contains(") {
            rust_str(css)
        } else {
            self.needs.selector_buf = true;
            format!("Selector::css({})", rust_str(css))
        }
    }

    fn xpath_arg(&mut self, xpath: &str) -> String {
        if matches!(SelectorRef::auto(xpath), SelectorRef::XPath(_)) {
            rust_str(xpath)
        } else {
            self.needs.selector_buf = true;
            format!("Selector::xpath({})", rust_str(xpath))
        }
    }

    pub(super) fn with_timeout(
        &mut self,
        locator: &str,
        options: &[(Cow<'_, str>, &Expr)],
    ) -> TResult<String> {
        match option(options, "timeout") {
            Some(timeout) => {
                let ms = self.whole_number(timeout, "the timeout")?;
                Ok(format!(
                    "{locator}.with_timeout(std::time::Duration::from_millis({ms}))"
                ))
            }
            None => Ok(locator.to_owned()),
        }
    }

    pub(super) fn locator_method(
        &mut self,
        locator: &str,
        name: &str,
        args: &[Arg],
    ) -> TResult<Ev> {
        let args = Args::new(args)?;
        if let Some((steps, list)) = self.locator_steps(name, &args)? {
            let code = self.chain(locator, &steps)?;
            return Ok(if list {
                Ev::List(code)
            } else {
                Ev::Locator(code)
            });
        }
        match name {
            "first" => Ok(Ev::Locator(format!("{locator}.first()"))),
            "last" => Ok(Ev::Locator(format!("{locator}.last()"))),
            "nth" => {
                let idx = self.number(args.need(0, "the index")?)?;
                match whole(idx) {
                    Some(pos) => Ok(Ev::Locator(format!("{locator}.nth({pos})"))),
                    None if idx == -1.0 => Ok(Ev::Locator(format!("{locator}.last()"))),
                    None if idx < 0.0 => Err(format!(
                        "negative `nth({idx})` beyond `-1` is not converted on a `Locator`; collect with `.all().await?`"
                    )),
                    None => Err(format!("`nth({idx})` is not converted")),
                }
            }
            "filter" => {
                let options = args.options(0)?;
                check_options(name, &options, &["hasText"])?;
                let text = option(&options, "hasText").ok_or("a filter without hasText")?;
                let text = self.literal_text(text, "hasText")?;
                let code = self.chain(locator, &[Step::HasText(text)])?;
                Ok(Ev::Locator(code))
            }
            "contentFrame" => Ok(Ev::Locator(locator.to_owned())),
            "setTimeout" => {
                let ms = self.whole_number(args.need(0, "the timeout")?, "the timeout")?;
                Ok(Ev::Locator(format!(
                    "{locator}.with_timeout(std::time::Duration::from_millis({ms}))"
                )))
            }
            "$eval" => {
                let steps = self.selector(args.need(0, "the selector")?)?;
                let found = self.chain(locator, &steps)?;
                if args.pos.len() > 2 {
                    return Err("$eval() with arguments is not converted".to_owned());
                }
                self.element_read(
                    &found,
                    args.need(1, "the function")?,
                    ElementReadTarget::Single,
                )
            }
            "$$eval" => {
                let steps = self.selector(args.need(0, "the selector")?)?;
                let found = self.chain(locator, &steps)?;
                if args.pos.len() > 2 {
                    return Err("$$eval() with arguments is not converted".to_owned());
                }
                self.element_read(
                    &found,
                    args.need(1, "the function")?,
                    ElementReadTarget::List,
                )
            }
            _ => self.locator_action(locator, name, &args),
        }
    }

    pub(super) fn locator_action(
        &mut self,
        locator: &str,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        if let Some(res) = self.locator_pointer_action(locator, name, args) {
            return res;
        }
        if let Some(res) = self.locator_input_action(locator, name, args) {
            return res;
        }
        if let Some(res) = self.locator_query(locator, name, args) {
            return res;
        }
        Err(format!("`.{name}()` on a locator is not converted"))
    }

    fn locator_pointer_action(
        &mut self,
        locator: &str,
        name: &str,
        args: &Args<'_>,
    ) -> Option<TResult<Ev>> {
        Some(match name {
            "click" | "tap" => (|| {
                let options = args.options(0)?;
                check_options(
                    name,
                    &options,
                    &["button", "clickCount", "timeout", "delay", "noWaitAfter"],
                )?;
                let target = self.with_timeout(locator, &options)?;
                let button = option(&options, "button")
                    .map(|b| self.literal_text(b, "button"))
                    .transpose()?;
                let count = option(&options, "clickCount")
                    .map(|c| self.whole_number(c, "the click count"))
                    .transpose()?
                    .unwrap_or(1);
                let method = match (button.as_deref(), count) {
                    (None | Some("left"), 1) => "click",
                    (None | Some("left"), 2) => "double_click",
                    (Some("right"), 1) => "right_click",
                    _ => return Err("this kind of click is not converted".to_owned()),
                };
                Ok(code(format!("{target}.{method}().await?;")))
            })(),
            "dblclick" => (|| {
                let options = args.options(0)?;
                check_options(name, &options, &["timeout", "delay", "noWaitAfter"])?;
                let target = self.with_timeout(locator, &options)?;
                Ok(code(format!("{target}.double_click().await?;")))
            })(),
            "check" | "uncheck" | "hover" | "focus" | "clear" => (|| {
                let options = args.options(0)?;
                check_options(name, &options, &["timeout", "force", "noWaitAfter"])?;
                if option(&options, "force").is_some() {
                    return Err(format!("`{name}({{ force }})` is not converted"));
                }
                let target = self.with_timeout(locator, &options)?;
                Ok(code(format!("{target}.{name}().await?;")))
            })(),
            "setChecked" => (|| {
                let checked = self.boolean(args.need(0, "the checked state")?)?;
                Ok(code(format!("{locator}.set_checked({checked}).await?;")))
            })(),
            "selectOption" => self.select_option(locator, args),
            "select" => (|| {
                if args.pos.len() != 1 {
                    return Err("selecting several options is not converted".to_owned());
                }
                let value = self.text(args.need(0, "the value")?)?;
                self.needs.sb_cdp.insert("SelectBy");
                Ok(code(format!(
                    "{locator}.select_option(SelectBy::Value({value})).await?;"
                )))
            })(),
            "blur" => Ok(code(format!(
                "{locator}.page().evaluate(\"document.activeElement && document.activeElement.blur()\").await?;"
            ))),
            "scrollIntoViewIfNeeded" | "scrollIntoView" => {
                Ok(code(format!("{locator}.scroll_into_view().await?;")))
            }
            "dragTo" => (|| match self.eval(args.need(0, "the target")?)? {
                Ev::Locator(target) => Ok(code(format!("{locator}.drag_to(&{target}).await?;"))),
                _ => Err("dragTo() of something other than a locator is not converted".to_owned()),
            })(),
            "highlight" | "flash" => Ok(code(format!("{locator}.flash().await?;"))),
            _ => return None,
        })
    }

    fn locator_input_action(
        &mut self,
        locator: &str,
        name: &str,
        args: &Args<'_>,
    ) -> Option<TResult<Ev>> {
        Some(match name {
            "fill" | "type" | "pressSequentially" => (|| {
                let text = self.text(args.need(0, "the text")?)?;
                let options = args.options(1)?;
                check_options(name, &options, &["timeout", "delay", "noWaitAfter"])?;
                let target = self.with_timeout(locator, &options)?;
                let method = if name == "fill" { "fill" } else { "type_text" };
                Ok(code(format!("{target}.{method}({text}).await?;")))
            })(),
            "press" => (|| {
                let key = self.literal_text(args.need(0, "the key")?, "key")?;
                let options = args.options(1)?;
                check_options(name, &options, &["timeout", "delay", "noWaitAfter"])?;
                let target = self.with_timeout(locator, &options)?;
                match key_press(&key)? {
                    KeyPress::Named(key) => {
                        self.needs.sb_cdp.insert("Key");
                        Ok(code(format!("{target}.press(Key::{key}).await?;")))
                    }
                    KeyPress::Text(text) => Ok(code(format!(
                        "{target}.type_text({}).await?;",
                        rust_str(&text)
                    ))),
                }
            })(),
            "setInputFiles" | "uploadFile" => (|| {
                let path = match args.need(0, "the file")? {
                    Expr::Array(items) if items.len() == 1 => &items[0],
                    Expr::Array(_) => {
                        return Err("several files at once are not converted".to_owned());
                    }
                    other => other,
                };
                if args.pos.len() > 1 && name == "uploadFile" {
                    return Err("several files at once are not converted".to_owned());
                }
                let path = self.literal_text(path, "file path")?;
                self.needs.helpers.insert(Helper::SetInputFiles);
                Ok(code(format!(
                    "support::set_input_files(&{locator}, {}).await?;",
                    rust_str(&path)
                )))
            })(),
            "waitFor" => (|| {
                let options = args.options(0)?;
                check_options(name, &options, &["state", "timeout"])?;
                let state = self.playwright_state(option(&options, "state"))?;
                let target = self.with_timeout(locator, &options)?;
                self.needs.sb_cdp.insert("State");
                Ok(code(format!("{target}.wait_for(State::{state}).await?;")))
            })(),
            "wait" => {
                self.needs.sb_cdp.insert("State");
                Ok(code(format!("{locator}.wait_for(State::Visible).await?;")))
            }
            "screenshot" => self.screenshot(locator, args),
            _ => return None,
        })
    }

    fn locator_query(&mut self, locator: &str, name: &str, args: &Args<'_>) -> Option<TResult<Ev>> {
        Some(match name {
            "textContent" | "innerText" => {
                Ok(Ev::Value(format!("{locator}.text().await?"), Ty::Str))
            }
            "innerHTML" | "innerHtml" => Ok(Ev::Value(format!("{locator}.html().await?"), Ty::Str)),
            "allInnerTexts" => Ok(Ev::Value(
                format!("{locator}.all_texts().await?"),
                Ty::ListStr,
            )),
            "allTextContents" => Ok(Ev::Value(
                format!("{locator}.all_text_contents().await?"),
                Ty::ListStr,
            )),
            "inputValue" => {
                self.needs.helpers.insert(Helper::FieldValue);
                Ok(Ev::Value(
                    format!("support::field_value(&{locator}).await?"),
                    Ty::Str,
                ))
            }
            "getAttribute" => (|| {
                let attribute = self.text(args.need(0, "the attribute name")?)?;
                Ok(Ev::Value(
                    format!("{locator}.attribute({attribute}).await?"),
                    Ty::OptStr,
                ))
            })(),
            "isVisible" => Ok(Ev::Value(
                format!("{locator}.is_visible().await?"),
                Ty::Bool,
            )),
            "isHidden" => Ok(Ev::Value(
                format!("!{locator}.is_visible().await?"),
                Ty::Bool,
            )),
            "isChecked" => Ok(Ev::Value(
                format!("{locator}.is_checked().await?"),
                Ty::Bool,
            )),
            "isEnabled" => Ok(Ev::Value(
                format!("{locator}.is_enabled().await?"),
                Ty::Bool,
            )),
            "isDisabled" => Ok(Ev::Value(
                format!("!{locator}.is_enabled().await?"),
                Ty::Bool,
            )),
            "isEditable" => Ok(Ev::Value(
                format!("{locator}.is_editable().await?"),
                Ty::Bool,
            )),
            "count" => Ok(Ev::Value(format!("{locator}.count().await?"), Ty::Count)),
            "boundingBox" => Ok(Ev::Value(
                format!("{locator}.bounding_box().await?"),
                Ty::Json,
            )),
            "evaluate" => (|| {
                if args.pos.len() > 1 {
                    return Err("evaluate() with arguments is not converted".to_owned());
                }
                self.element_read(
                    locator,
                    args.need(0, "the function")?,
                    ElementReadTarget::Single,
                )
            })(),
            _ => return None,
        })
    }

    fn select_option(&mut self, locator: &str, args: &Args<'_>) -> TResult<Ev> {
        // Python passes `value=`, `label=` or `index=` as keywords.
        let keyword = args
            .kw
            .iter()
            .find(|(key, _)| matches!(key.as_ref(), "value" | "label" | "index"));
        let by = match (args.get(0), keyword) {
            (None, Some((key, value))) => self.select_by(key, value)?,
            (Some(arg), None) => match arg {
                Expr::Array(items) if items.len() == 1 => {
                    return self.select_option(
                        locator,
                        &Args {
                            pos: vec![&items[0]],
                            kw: Vec::new(),
                        },
                    );
                }
                Expr::Array(_) => {
                    return Err("selecting several options is not converted".to_owned());
                }
                Expr::Object(entries) => match entries.as_slice() {
                    [(key, value)] if matches!(key.as_str(), "value" | "label" | "index") => {
                        self.select_by(key, value)?
                    }
                    _ => return Err("these selectOption() options are not converted".to_owned()),
                },
                other => {
                    let wanted = self.text(other)?;
                    self.needs.helpers.insert(Helper::SelectOption);
                    return Ok(code(format!(
                        "support::select_option(&{locator}, {wanted}).await?;"
                    )));
                }
            },
            _ => return Err("this selectOption() is not converted".to_owned()),
        };
        self.needs.sb_cdp.insert("SelectBy");
        Ok(code(format!("{locator}.select_option({by}).await?;")))
    }

    fn select_by(&mut self, key: &str, value: &Expr) -> TResult<String> {
        Ok(match key {
            "value" => format!("SelectBy::Value({})", self.text(value)?),
            "label" => format!("SelectBy::Text({})", self.text(value)?),
            _ => format!(
                "SelectBy::Index({})",
                self.whole_number(value, "the index")?
            ),
        })
    }

    /// A callback that reads one thing from an element (`el => el.textContent`),
    /// as the locator call that reads it.
    fn element_read(
        &mut self,
        locator: &str,
        callback: &Expr,
        target: ElementReadTarget,
    ) -> TResult<Ev> {
        let unsupported = || {
            "an element callback other than one that reads textContent, innerText, value, \
             checked, getAttribute() or length is not converted"
                .to_owned()
        };
        let Expr::Function(func) = callback else {
            return Err(unsupported());
        };
        let [param] = func.params.as_slice() else {
            return Err(unsupported());
        };
        let Some(param) = param.name.as_deref() else {
            return Err(unsupported());
        };
        let body = match &func.body {
            FnBody::Expr(expr) => expr.as_ref(),
            FnBody::Block(stmts) => match stmts.as_slice() {
                [
                    Stmt {
                        kind: StmtKind::Return(Some(expr)),
                        ..
                    },
                ] => expr,
                _ => return Err(unsupported()),
            },
        };
        let on_param = |expr: &Expr| matches!(expr, Expr::Ident(name) if name == param);
        if target == ElementReadTarget::List {
            return match body {
                Expr::Member { object, property } if on_param(object) && property == "length" => {
                    Ok(Ev::Value(format!("{locator}.count().await?"), Ty::Count))
                }
                _ => Err(unsupported()),
            };
        }
        match body {
            Expr::Member { object, property } if on_param(object) => self
                .element_read_property(locator, property)
                .ok_or_else(unsupported),
            Expr::Call { callee, args } => match (callee.as_ref(), args.as_slice()) {
                (Expr::Member { object, property }, [Arg::Pos(Expr::Str(attribute))])
                    if on_param(object) && property == "getAttribute" =>
                {
                    Ok(Ev::Value(
                        format!("{locator}.attribute({}).await?", rust_str(attribute)),
                        Ty::OptStr,
                    ))
                }
                (Expr::Member { object, property }, [])
                    if property == "trim"
                        && matches!(object.as_ref(), Expr::Member { object, property }
                            if on_param(object) && (property == "textContent" || property == "innerText")) =>
                {
                    Ok(Ev::Value(
                        format!("{locator}.text().await?.trim().to_owned()"),
                        Ty::Str,
                    ))
                }
                _ => Err(unsupported()),
            },
            _ => Err(unsupported()),
        }
    }

    fn element_read_property(&mut self, locator: &str, property: &str) -> Option<Ev> {
        match property {
            "textContent" | "innerText" => {
                Some(Ev::Value(format!("{locator}.text().await?"), Ty::Str))
            }
            "innerHTML" | "outerHTML" => {
                Some(Ev::Value(format!("{locator}.html().await?"), Ty::Str))
            }
            "value" => {
                self.needs.helpers.insert(Helper::FieldValue);
                Some(Ev::Value(
                    format!("support::field_value(&{locator}).await?"),
                    Ty::Str,
                ))
            }
            "checked" => Some(Ev::Value(
                format!("{locator}.is_checked().await?"),
                Ty::Bool,
            )),
            "disabled" => Some(Ev::Value(
                format!("!{locator}.is_enabled().await?"),
                Ty::Bool,
            )),
            "tagName" | "nodeName" => Some(Ev::Value(
                format!("{locator}.info().await?.tag.to_ascii_uppercase()"),
                Ty::Str,
            )),
            "id" | "href" | "src" | "name" | "placeholder" | "title" | "alt" | "type" => {
                Some(Ev::Value(
                    format!("{locator}.attribute({}).await?", rust_str(property)),
                    Ty::OptStr,
                ))
            }
            "className" => Some(Ev::Value(
                format!("{locator}.attribute(\"class\").await?"),
                Ty::OptStr,
            )),
            _ => None,
        }
    }

    pub(super) fn keyboard_method(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        match name {
            "press" => {
                let key = self.literal_text(args.need(0, "the key")?, "key")?;
                let options = args.options(1)?;
                check_options(name, &options, &["delay"])?;
                match key_press(&key)? {
                    KeyPress::Named(key) => {
                        self.needs.sb_cdp.insert("Key");
                        Ok(code(format!("page.keyboard().press(Key::{key}).await?;")))
                    }
                    KeyPress::Text(text) => Ok(code(format!(
                        "page.keyboard().type_text({}).await?;",
                        rust_str(&text)
                    ))),
                }
            }
            "type" => {
                let text = self.text(args.need(0, "the text")?)?;
                let options = args.options(1)?;
                check_options(name, &options, &["delay"])?;
                Ok(code(format!("page.keyboard().type_text({text}).await?;")))
            }
            "insertText" | "sendCharacter" => {
                let text = self.text(args.need(0, "the text")?)?;
                Ok(code(format!("page.keyboard().insert_text({text}).await?;")))
            }
            _ => Err(format!("`keyboard.{name}()` is not converted")),
        }
    }

    pub(super) fn mouse_method(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        match name {
            "down" | "up" => return self.mouse_button_action(name, &args),
            "wheel" => return self.mouse_wheel(&args),
            "click" | "dblclick" | "move" => {}
            _ => return Err(format!("`mouse.{name}()` is not converted")),
        }
        let x = self.number(args.need(0, "the x coordinate")?)?;
        let y = self.number(args.need(1, "the y coordinate")?)?;
        let point = Self::point_expr((x, y))?;
        let options = args.options(2)?;
        let method = match name {
            "click" => {
                check_options(name, &options, &["button", "clickCount", "delay"])?;
                let button = option(&options, "button")
                    .map(|b| self.literal_text(b, "button"))
                    .transpose()?;
                let count = option(&options, "clickCount")
                    .map(|c| self.whole_number(c, "the click count"))
                    .transpose()?
                    .unwrap_or(1);
                match (button.as_deref(), count) {
                    (None | Some("left"), 1) => "click",
                    (None | Some("left"), 2) => "double_click",
                    (Some("right"), 1) => "right_click",
                    _ => return Err("this kind of click is not converted".to_owned()),
                }
            }
            "dblclick" => {
                check_options(name, &options, &["delay"])?;
                "double_click"
            }
            _ => {
                check_options(name, &options, &["steps"])?;
                "move_to"
            }
        };
        self.mouse_pos = (x, y);
        self.needs.sb_cdp.insert("Point");
        Ok(code(format!("page.mouse().{method}({point}).await?;")))
    }

    fn point_expr((x, y): (f64, f64)) -> TResult<String> {
        Ok(format!(
            "Point::new({}, {})",
            float(x).ok_or("a coordinate that is not finite")?,
            float(y).ok_or("a coordinate that is not finite")?,
        ))
    }

    fn mouse_button_action(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(name, &options, &["button", "clickCount"])?;
        if let Some(count) = option(&options, "clickCount")
            && self.whole_number(count, "the click count")? != 1
        {
            return Err("this mouse button count is not converted".to_owned());
        }
        let button = option(&options, "button")
            .map(|b| self.literal_text(b, "button"))
            .transpose()?;
        let button = match button.as_deref() {
            None | Some("left") => "Left",
            Some("right") => "Right",
            Some("middle") => "Middle",
            Some(other) => return Err(format!("the mouse button {other:?} is not converted")),
        };
        let point = Self::point_expr(self.mouse_pos)?;
        self.needs.sb_cdp.insert("Point");
        self.needs.sb_cdp.insert("Button");
        Ok(code(format!(
            "page.mouse().{name}({point}, Button::{button}).await?;"
        )))
    }

    fn mouse_wheel(&mut self, args: &Args<'_>) -> TResult<Ev> {
        let (dx, dy) = if args.pos.len() == 2 && args.kw.is_empty() {
            (
                self.number(args.need(0, "the horizontal delta")?)?,
                self.number(args.need(1, "the vertical delta")?)?,
            )
        } else {
            let options = args.options(0)?;
            check_options("wheel", &options, &["deltaX", "deltaY"])?;
            if options.is_empty() {
                return Err("`mouse.wheel()` without deltas is not converted".to_owned());
            }
            let dx = option(&options, "deltaX")
                .map(|v| self.number(v))
                .transpose()?
                .unwrap_or(0.0);
            let dy = option(&options, "deltaY")
                .map(|v| self.number(v))
                .transpose()?
                .unwrap_or(0.0);
            (dx, dy)
        };
        let point = Self::point_expr(self.mouse_pos)?;
        let fdx = float(dx).ok_or("a wheel delta that is not finite")?;
        let fdy = float(dy).ok_or("a wheel delta that is not finite")?;
        self.needs.sb_cdp.insert("Point");
        Ok(code(format!(
            "page.mouse().wheel({point}, {fdx}, {fdy}).await?;"
        )))
    }

    pub(super) fn clock_method(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        match name {
            "install" => {
                let options = args.options(0)?;
                check_options(name, &options, &["time"])?;
                match option(&options, "time") {
                    None => Ok(code("page.clock().install(None).await?;".to_owned())),
                    Some(expr) => {
                        let ms = self.clock_epoch_ms(expr)?;
                        Ok(code(format!("page.clock().install(Some({ms})).await?;")))
                    }
                }
            }
            "setFixedTime" | "pauseAt" => {
                let expr = Self::clock_single_arg(name, &args, "time")?;
                let ms = self.clock_epoch_ms(expr)?;
                Ok(code(format!("page.clock().pause_at({ms}).await?;")))
            }
            "pause" => {
                if !args.pos.is_empty() || !args.kw.is_empty() {
                    return Err("`clock.pause()` with arguments is not converted".to_owned());
                }
                Ok(code("page.clock().pause().await?;".to_owned()))
            }
            "fastForward" | "runFor" => {
                let expr = Self::clock_single_arg(name, &args, "ticks")?;
                let ms = self.clock_duration_ms(expr)?;
                Ok(code(format!(
                    "page.clock().fast_forward(std::time::Duration::from_millis({ms})).await?;"
                )))
            }
            "resume" => {
                if !args.pos.is_empty() || !args.kw.is_empty() {
                    return Err("`clock.resume()` with arguments is not converted".to_owned());
                }
                Ok(code("page.clock().resume().await?;".to_owned()))
            }
            _ => Err(format!("`clock.{name}()` is not converted")),
        }
    }

    fn clock_single_arg<'e>(name: &str, args: &Args<'e>, kw_name: &str) -> TResult<&'e Expr> {
        match (args.pos.as_slice(), args.kw.as_slice()) {
            ([expr], []) => Ok(expr),
            ([], [(key, expr)]) if key.as_ref() == kw_name => Ok(expr),
            ([], []) => Err(format!(
                "the `{kw_name}` argument of `clock.{name}()` is missing, which is not converted"
            )),
            _ => Err(format!(
                "these arguments of `clock.{name}()` are not converted"
            )),
        }
    }

    fn clock_epoch_ms(&mut self, expr: &Expr) -> TResult<i64> {
        let inner = match expr {
            Expr::New { callee, args } if matches!(callee.as_ref(), Expr::Ident(name) if name == "Date") => {
                match args.as_slice() {
                    [Arg::Pos(arg)] => arg,
                    _ => {
                        return Err(
                            "this `new Date(...)` clock timestamp is not converted".to_owned()
                        );
                    }
                }
            }
            other => other,
        };
        match self.eval(inner)? {
            Ev::Lit(Lit::Num(n)) => signed_whole(n).ok_or_else(|| {
                format!("clock timestamp {n} is not a whole millisecond epoch value")
            }),
            Ev::Lit(Lit::Str(s)) => parse_clock_iso_ms(&s).ok_or_else(|| {
                format!("clock timestamp {s:?} is not a supported UTC/offset ISO-8601 date")
            }),
            _ => Err(
                "a clock timestamp that is not a number or ISO-8601 string is not converted"
                    .to_owned(),
            ),
        }
    }

    fn clock_duration_ms(&mut self, expr: &Expr) -> TResult<u64> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Num(n)) => whole(n).ok_or_else(|| {
                format!("clock duration {n} is not a whole non-negative number of milliseconds")
            }),
            Ev::Lit(Lit::Str(s)) => parse_clock_duration_ms(&s).ok_or_else(|| {
                format!("clock duration {s:?} is not a `MM:SS` or `HH:MM:SS` duration")
            }),
            _ => Err(
                "a clock duration that is not a number or `MM:SS` string is not converted"
                    .to_owned(),
            ),
        }
    }

    pub(super) fn subject(&mut self, expr: &Expr) -> TResult<Subject> {
        match self.eval(expr)? {
            Ev::Page => Ok(Subject::Page),
            Ev::Locator(code) => Ok(Subject::Locator(code)),
            Ev::List(code) => Ok(Subject::List(code)),
            Ev::Value(code, ty) => Ok(Subject::Value(code, ty)),
            Ev::Lit(_) => Err("an expect() on a literal is not converted".to_owned()),
            _ => Err("an expect() on this value is not converted".to_owned()),
        }
    }

    pub(super) fn value_subject(&mut self, expr: &Expr) -> TResult<(String, Ty)> {
        match self.eval(expr)? {
            Ev::Value(code, ty) => Ok((code, ty)),
            Ev::List(code) => Ok((format!("{code}.count().await?"), Ty::Count)),
            _ => Err("a check of this value is not converted".to_owned()),
        }
    }

    pub(super) fn expect_method(
        &mut self,
        mut expectation: Expectation,
        name: &str,
        args: &[Arg],
    ) -> TResult<Ev> {
        let mut name = name.to_owned();
        if let Some(rest) = name.strip_prefix("notTo") {
            expectation.negate = !expectation.negate;
            name = format!("to{rest}");
        }
        let args = Args::new(args)?;
        match expectation.subject.clone() {
            Subject::Page => self.page_matcher(expectation.negate, &name, &args),
            Subject::Locator(code) => self.locator_matcher(&code, expectation.negate, &name, &args),
            Subject::List(code) => match name.as_str() {
                "toHaveLength" | "lengthOf" | "length" | "toHaveCount" => {
                    let count = self.whole_number(args.need(0, "the count")?, "the count")?;
                    Ok(Ev::Lines(vec![Line::Code(eq_line(
                        &format!("{code}.count().await?"),
                        &count.to_string(),
                        expectation.negate,
                    ))]))
                }
                _ => Err(format!("`{name}()` on a list of elements is not converted")),
            },
            Subject::Value(code, ty) => {
                let (matcher, flip) = lookup_matcher(VALUE_MATCHERS, &name)
                    .ok_or_else(|| format!("the matcher `{name}()` is not converted"))?;
                if flip {
                    expectation.negate = !expectation.negate;
                }
                self.assert_value(
                    (code, ty),
                    matcher,
                    args.get(0),
                    AssertionPolarity::from_negated(expectation.negate),
                )
            }
        }
    }

    pub(super) fn chai_terminal(&mut self, expectation: Expectation, name: &str) -> TResult<Ev> {
        let Subject::Value(code, ty) = expectation.subject else {
            return Err(format!("`.{name}` on this value is not converted"));
        };
        let negate = expectation.negate;
        match name {
            "true" | "false" => {
                if ty != Ty::Bool {
                    return Err(format!(
                        "`.{name}` on a value that is not a boolean is not converted"
                    ));
                }
                let expect_true = (name == "true") != negate;
                Ok(code_line(assert_line(&code, !expect_true)))
            }
            "ok" => self.assert_value(
                (code, ty),
                Matcher::Truthy,
                None,
                AssertionPolarity::from_negated(negate),
            ),
            "null" | "undefined" => self.assert_value(
                (code, ty),
                Matcher::Null,
                None,
                AssertionPolarity::from_negated(negate),
            ),
            "exist" => self.assert_value(
                (code, ty),
                Matcher::Null,
                None,
                AssertionPolarity::from_negated(!negate),
            ),
            _ => {
                if ty != Ty::Str {
                    return Err("`.empty` on a value that is not text is not converted".to_owned());
                }
                Ok(code_line(assert_line(
                    &format!("{code}.is_empty()"),
                    negate,
                )))
            }
        }
    }

    pub(super) fn node_assert(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        let (matcher, negate) = lookup_matcher(NODE_ASSERT_MATCHERS, name)
            .ok_or_else(|| format!("`assert.{name}()` is not converted"))?;
        let subject = self.value_subject(args.need(0, "the value")?)?;
        self.assert_value(
            subject,
            matcher,
            args.get(1),
            AssertionPolarity::from_negated(negate),
        )
    }

    pub(super) fn python_assert(&mut self, test: &Expr) -> TResult<()> {
        let ev = match test {
            Expr::Unary { op: "not", operand } => {
                let subject = self.value_subject(operand)?;
                self.assert_value(subject, Matcher::Truthy, None, AssertionPolarity::Negated)?
            }
            Expr::Binary { op, left, right } => {
                let (matcher, negate, subject, expected) = match *op {
                    "==" | "!=" => {
                        // `assert "Shop" == page.title()` reads either way round.
                        let literal = |e: &Expr| {
                            matches!(e, Expr::Str(_) | Expr::Num(_) | Expr::Bool(_) | Expr::Null)
                        };
                        let (subject, expected) = if literal(left) && !literal(right) {
                            (right.as_ref(), left.as_ref())
                        } else {
                            (left.as_ref(), right.as_ref())
                        };
                        (Matcher::Eq, *op == "!=", subject, Some(expected))
                    }
                    "in" | "not in" => (
                        Matcher::Contains,
                        *op == "not in",
                        right.as_ref(),
                        Some(left.as_ref()),
                    ),
                    "is" | "is not" if matches!(right.as_ref(), Expr::Null) => {
                        (Matcher::Null, *op == "is not", left.as_ref(), None)
                    }
                    ">" => (Matcher::Gt, false, left.as_ref(), Some(right.as_ref())),
                    "<" => (Matcher::Lt, false, left.as_ref(), Some(right.as_ref())),
                    ">=" => (Matcher::Ge, false, left.as_ref(), Some(right.as_ref())),
                    "<=" => (Matcher::Le, false, left.as_ref(), Some(right.as_ref())),
                    _ => return Err(format!("an assert with `{op}` is not converted")),
                };
                let subject = self.value_subject(subject)?;
                self.assert_value(
                    subject,
                    matcher,
                    expected,
                    AssertionPolarity::from_negated(negate),
                )?
            }
            other => {
                let subject = self.value_subject(other)?;
                self.assert_value(subject, Matcher::Truthy, None, AssertionPolarity::Positive)?
            }
        };
        if let Ev::Lines(lines) = ev {
            self.lines.extend(lines);
        }
        Ok(())
    }

    fn eval_expected(&mut self, expected: Option<&Expr>) -> TResult<Ev> {
        let expr = expected.ok_or("the expected value is missing")?;
        self.eval(expr)
    }

    /// An assertion about a value read from the page, as `assert!` lines.
    pub(super) fn assert_value(
        &mut self,
        (subject, ty): (String, Ty),
        matcher: Matcher,
        expected: Option<&Expr>,
        polarity: AssertionPolarity,
    ) -> TResult<Ev> {
        let negate = polarity == AssertionPolarity::Negated;
        let line = match matcher {
            Matcher::Eq => self.assert_eq_line(&subject, ty, expected, negate)?,
            Matcher::Contains | Matcher::Match => {
                self.assert_text_match_line(&subject, ty, matcher, expected, negate)?
            }
            Matcher::Truthy => assert_truthy_line(&subject, ty, negate)?,
            Matcher::Null => assert_null_line(&subject, ty, negate)?,
            Matcher::Gt | Matcher::Lt | Matcher::Ge | Matcher::Le => {
                self.assert_order_line(&subject, ty, matcher, expected, negate)?
            }
            Matcher::Len => self.assert_len_line(&subject, ty, expected, negate)?,
        };
        Ok(code_line(line))
    }

    fn assert_eq_line(
        &mut self,
        subject: &str,
        ty: Ty,
        expected: Option<&Expr>,
        negate: bool,
    ) -> TResult<String> {
        if ty == Ty::ListStr
            && let Some(Expr::Array(items)) = expected
        {
            let mut literals = Vec::with_capacity(items.len());
            for item in items {
                literals.push(rust_str(&self.literal_text(item, "list item")?));
            }
            return Ok(eq_line(
                subject,
                &format!("[{}]", literals.join(", ")),
                negate,
            ));
        }
        match (ty, self.eval_expected(expected)?) {
            (Ty::Bool, Ev::Lit(Lit::Bool(flag))) => Ok(assert_line(subject, flag == negate)),
            (Ty::Str | Ty::Json, Ev::Lit(Lit::Str(text))) => {
                Ok(eq_line(subject, &rust_str(&text), negate))
            }
            (Ty::Str, Ev::Value(other, Ty::Str)) => Ok(eq_line(subject, &other, negate)),
            (Ty::OptStr, Ev::Lit(Lit::Str(text))) => Ok(eq_line(
                &format!("{subject}.as_deref()"),
                &format!("Some({})", rust_str(&text)),
                negate,
            )),
            (Ty::OptStr, Ev::Lit(Lit::Null)) => {
                Ok(assert_line(&format!("{subject}.is_none()"), negate))
            }
            (Ty::Count, Ev::Lit(Lit::Num(num))) => Ok(eq_line(
                subject,
                &whole(num).ok_or_else(not_converted)?.to_string(),
                negate,
            )),
            (Ty::Count, Ev::Value(other, Ty::Count)) => Ok(eq_line(subject, &other, negate)),
            (Ty::Json, Ev::Lit(Lit::Num(num))) => {
                let number = whole(num)
                    .map(|val| val.to_string())
                    .or_else(|| float(num))
                    .ok_or_else(not_converted)?;
                Ok(eq_line(subject, &number, negate))
            }
            (Ty::Json, Ev::Lit(Lit::Bool(flag))) => Ok(eq_line(subject, &flag.to_string(), negate)),
            (Ty::Json, Ev::Lit(Lit::Null)) => {
                Ok(assert_line(&format!("{subject}.is_null()"), negate))
            }
            _ => Err(not_converted()),
        }
    }

    fn assert_text_match_line(
        &mut self,
        subject: &str,
        ty: Ty,
        matcher: Matcher,
        expected: Option<&Expr>,
        negate: bool,
    ) -> TResult<String> {
        let (needle, exact) = match (matcher, self.eval_expected(expected)?) {
            (_, Ev::Lit(Lit::Str(text))) => (rust_str(&text), false),
            (Matcher::Contains, Ev::Value(other, Ty::Str)) => (format!("&{other}"), false),
            (Matcher::Match, Ev::Lit(Lit::Regex { pattern, flags })) => {
                let (text, exact) = regex_text(&pattern, &flags)?;
                (rust_str(&text), exact)
            }
            _ => return Err(not_converted()),
        };
        if ty == Ty::ListStr && matcher == Matcher::Contains {
            return Ok(assert_line(
                &format!("{subject}.iter().any(|s| s == {needle})"),
                negate,
            ));
        }
        let hay = match ty {
            Ty::Str => subject.to_owned(),
            Ty::OptStr => format!("{subject}.as_deref().unwrap_or_default()"),
            Ty::Json => format!("{subject}.as_str().unwrap_or_default()"),
            _ => return Err(not_converted()),
        };
        if exact {
            Ok(eq_line(&hay, &needle, negate))
        } else {
            Ok(assert_line(&format!("{hay}.contains({needle})"), negate))
        }
    }

    fn assert_order_line(
        &mut self,
        subject: &str,
        ty: Ty,
        matcher: Matcher,
        expected: Option<&Expr>,
        negate: bool,
    ) -> TResult<String> {
        let Ev::Lit(Lit::Num(num)) = self.eval_expected(expected)? else {
            return Err(not_converted());
        };
        if ty != Ty::Count {
            return Err(not_converted());
        }
        let count = whole(num).ok_or_else(not_converted)?;
        let op = ORDER_OPS
            .iter()
            .find_map(|&(kind, symbol)| (kind == matcher).then_some(symbol))
            .ok_or_else(not_converted)?;
        Ok(assert_line(&format!("{subject} {op} {count}"), negate))
    }

    fn assert_len_line(
        &mut self,
        subject: &str,
        ty: Ty,
        expected: Option<&Expr>,
        negate: bool,
    ) -> TResult<String> {
        let Ev::Lit(Lit::Num(num)) = self.eval_expected(expected)? else {
            return Err(not_converted());
        };
        let expected_len = whole(num).ok_or_else(not_converted)?;
        match ty {
            Ty::Str => Ok(eq_line(
                &format!("{subject}.chars().count()"),
                &expected_len.to_string(),
                negate,
            )),
            Ty::ListStr => Ok(eq_line(
                &format!("{subject}.len()"),
                &expected_len.to_string(),
                negate,
            )),
            _ => Err(not_converted()),
        }
    }

    fn page_matcher(&mut self, negate: bool, name: &str, args: &Args<'_>) -> TResult<Ev> {
        if let Some((exact_method, contains_method)) = PAGE_TEXT_MATCHERS
            .iter()
            .find_map(|&(py, exact, contains)| (py == name).then_some((exact, contains)))
        {
            return self.page_expect_text_matcher(
                negate,
                name,
                exact_method,
                contains_method,
                args,
            );
        }
        if let Some(&spec) = JEST_PAGE_MATCHERS.iter().find(|&&(py, _, _, _)| py == name) {
            return self.page_jest_matcher(spec, negate, args);
        }
        if BODY_TEXT_MATCHERS.contains(&name) {
            return self.page_body_text_matcher(negate, name, args);
        }
        Err(format!("`expect(page).{name}()` is not converted"))
    }

    fn page_expect_text_matcher(
        &mut self,
        negate: bool,
        name: &str,
        exact_method: &str,
        contains_method: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let options = args.options(1)?;
        check_options(name, &options, &["timeout"])?;
        let timeout = self.expect_timeout(&options)?;
        let (text, exact) = self.matcher_text(
            args.need(0, "the expected value")?,
            DefaultMatchMode::Exact,
            None,
            &format!("this `{name}()` value is not converted"),
        )?;
        let method = if exact { exact_method } else { contains_method };
        let not = not_modifier(negate);
        Ok(code(format!(
            "page.expect(){timeout}{not}.{method}({text}).await?;"
        )))
    }

    fn page_jest_matcher(
        &mut self,
        (name, options_at, allow_negate, action): JestPageSpec,
        negate: bool,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let mut steps = self.selector(args.need(0, "the selector")?)?;
        let options = args.options(options_at)?;
        check_options(name, &options, &["text", "visible", "timeout"])?;
        if let Some(text) = option(&options, "text") {
            steps.push(Step::HasText(self.literal_text(text, "text")?));
        }
        let locator = self.chain("page", &steps)?;
        let locator = self.with_timeout(&locator, &options)?;
        if negate && !allow_negate {
            return Err(format!("`not.{name}()` is not converted"));
        }
        match action {
            JestPageAction::MatchElement => {
                let visible = option(&options, "visible")
                    .map(|v| self.boolean(v))
                    .transpose()?
                    .unwrap_or(false);
                let method = if visible { "to_be_visible" } else { "to_exist" };
                let not = not_modifier(negate);
                Ok(code(format!("{locator}.expect(){not}.{method}().await?;")))
            }
            JestPageAction::Click => Ok(code(format!("{locator}.click().await?;"))),
            JestPageAction::Fill => {
                let text = self.text(args.need(1, "the text")?)?;
                Ok(code(format!("{locator}.fill({text}).await?;")))
            }
            JestPageAction::Select => {
                let wanted = self.text(args.need(1, "the option")?)?;
                self.needs.helpers.insert(Helper::SelectOption);
                Ok(code(format!(
                    "support::select_option(&{locator}, {wanted}).await?;"
                )))
            }
            JestPageAction::UploadFile => {
                let path = self.literal_text(args.need(1, "the file")?, "file path")?;
                self.needs.helpers.insert(Helper::SetInputFiles);
                Ok(code(format!(
                    "support::set_input_files(&{locator}, {}).await?;",
                    rust_str(&path)
                )))
            }
        }
    }

    fn page_body_text_matcher(&mut self, negate: bool, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(1)?;
        check_options(name, &options, &["timeout"])?;
        let text = match self.eval(args.need(0, "the text")?)? {
            Ev::Lit(Lit::Str(text)) => text,
            Ev::Lit(Lit::Regex { pattern, flags }) => regex_text(&pattern, &flags)?.0,
            _ => return Err(format!("this `{name}()` value is not converted")),
        };
        let locator = self.with_timeout("page.locator(\"body\")", &options)?;
        let not = not_modifier(negate);
        Ok(code(format!(
            "{locator}.expect(){not}.to_contain_text({}).await?;",
            rust_str(&text)
        )))
    }

    fn expect_timeout(&mut self, options: &[(Cow<'_, str>, &Expr)]) -> TResult<String> {
        match option(options, "timeout") {
            Some(timeout) => {
                let ms = self.whole_number(timeout, "the timeout")?;
                Ok(format!(".timeout(std::time::Duration::from_millis({ms}))"))
            }
            None => Ok(String::new()),
        }
    }

    /// Evaluates an expected text/attribute/value argument for a locator matcher.
    /// When `partial_err` is `Some(msg)`, partial regexes fail with `msg`; when `None`,
    /// the returned `bool` indicates exactness (`default_mode` unless regex).
    fn matcher_text(
        &mut self,
        expr: &Expr,
        default_mode: DefaultMatchMode,
        partial_err: Option<&str>,
        other_err: &str,
    ) -> TResult<(String, bool)> {
        let default_exact = default_mode == DefaultMatchMode::Exact;
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(text)) => Ok((rust_str(&text), default_exact)),
            Ev::Value(code_text, Ty::Str) => Ok((format!("&{code_text}"), default_exact)),
            Ev::Lit(Lit::Regex { pattern, flags }) => {
                let (text, exact) = regex_text(&pattern, &flags)?;
                if !exact && let Some(msg) = partial_err {
                    return Err(msg.to_owned());
                }
                Ok((rust_str(&text), exact))
            }
            _ => Err(other_err.to_owned()),
        }
    }

    fn locator_matcher(
        &mut self,
        locator: &str,
        negate: bool,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let mut negate = negate;
        if let Some((key, method)) = LOCATOR_STATE_MATCHERS
            .iter()
            .find_map(|&(py, key, method)| (py == name).then_some((key, method)))
        {
            let options = args.options(0)?;
            check_options(name, &options, &[key, "timeout"])?;
            let negate = negate != self.flip_bool_option(&options, key)?;
            let timeout = self.expect_timeout(&options)?;
            let not = not_modifier(negate);
            return Ok(code(format!(
                "{locator}.expect(){timeout}{not}.{method}().await?;"
            )));
        }
        match name {
            "toHaveText" | "toContainText" => {
                self.locator_text_matcher(locator, negate, name, args)
            }
            "toHaveValue" => {
                let options = args.options(1)?;
                check_options(name, &options, &["timeout"])?;
                let target = self.with_timeout(locator, &options)?;
                let (value, _) = self.matcher_text(
                    args.need(0, "the expected value")?,
                    DefaultMatchMode::Exact,
                    Some("toHaveValue() with a partial regular expression is not converted"),
                    "this toHaveValue() value is not converted",
                )?;
                self.needs.helpers.insert(Helper::ExpectFieldValue);
                Ok(code(format!(
                    "support::expect_field_value(&{target}, {value}, {negate}).await?;"
                )))
            }
            "toHaveAttribute" | "toHaveId" => {
                self.locator_attr_matcher(locator, negate, name, args)
            }
            "toHaveClass" | "toContainClass" => self.locator_class_matcher(
                locator,
                AssertionPolarity::from_negated(negate),
                name,
                args,
            ),
            "toBeEmpty" => {
                let options = args.options(0)?;
                check_options(name, &options, &["timeout"])?;
                let timeout = self.expect_timeout(&options)?;
                let not = not_modifier(negate);
                Ok(code(format!(
                    "{locator}.expect(){timeout}{not}.to_have_text(\"\").await?;"
                )))
            }
            "toBeEnabled" | "toBeDisabled" => {
                let options = args.options(0)?;
                check_options(name, &options, &["timeout", "enabled"])?;
                if self.flip_bool_option(&options, "enabled")? {
                    negate = !negate;
                }
                let target = self.with_timeout(locator, &options)?;
                let enabled = (name == "toBeEnabled") != negate;
                self.needs.helpers.insert(Helper::ExpectEnabled);
                Ok(code(format!(
                    "support::expect_enabled(&{target}, {enabled}).await?;"
                )))
            }
            "toBeEditable" => {
                let options = args.options(0)?;
                check_options(name, &options, &["timeout", "editable"])?;
                if self.flip_bool_option(&options, "editable")? {
                    negate = !negate;
                }
                let target = self.with_timeout(locator, &options)?;
                let line = if negate {
                    format!("assert!(!{target}.is_editable().await?);")
                } else {
                    format!("assert!({target}.is_editable().await?);")
                };
                Ok(code(line))
            }
            "toHaveCount" => {
                let count = self.whole_number(args.need(0, "the count")?, "the count")?;
                let options = args.options(1)?;
                check_options(name, &options, &["timeout"])?;
                let timeout = self.expect_timeout(&options)?;
                let not = not_modifier(negate);
                Ok(code(format!(
                    "{locator}.expect(){timeout}{not}.to_have_count({count}).await?;"
                )))
            }
            _ => Err(format!("`expect(locator).{name}()` is not converted")),
        }
    }

    fn locator_text_matcher(
        &mut self,
        locator: &str,
        negate: bool,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let options = args.options(1)?;
        check_options(name, &options, &["timeout", "useInnerText"])?;
        let timeout = self.expect_timeout(&options)?;
        let default_mode = if name == "toHaveText" {
            DefaultMatchMode::Exact
        } else {
            DefaultMatchMode::Contains
        };
        let (text, exact) = self.matcher_text(
            args.need(0, "the expected text")?,
            default_mode,
            None,
            &format!("this `{name}()` value is not converted"),
        )?;
        let method = if exact {
            "to_have_text"
        } else {
            "to_contain_text"
        };
        let not = not_modifier(negate);
        Ok(code(format!(
            "{locator}.expect(){timeout}{not}.{method}({text}).await?;"
        )))
    }

    fn locator_attr_matcher(
        &mut self,
        locator: &str,
        negate: bool,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let (attribute, value_at) = if name == "toHaveId" {
            (rust_str("id"), 0)
        } else {
            (self.text(args.need(0, "the attribute name")?)?, 1)
        };
        let (value, _) = self.matcher_text(
            args.need(value_at, "the expected value")?,
            DefaultMatchMode::Exact,
            Some(&format!(
                "`{name}()` with a partial regular expression is not converted"
            )),
            &format!("this `{name}()` value is not converted"),
        )?;
        let options = args.options(value_at + 1)?;
        check_options(name, &options, &["timeout"])?;
        let timeout = self.expect_timeout(&options)?;
        let not = not_modifier(negate);
        Ok(code(format!(
            "{locator}.expect(){timeout}{not}.to_have_attribute({attribute}, {value}).await?;"
        )))
    }

    fn locator_class_matcher(
        &mut self,
        locator: &str,
        polarity: AssertionPolarity,
        name: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let options = args.options(1)?;
        check_options(name, &options, &["timeout"])?;
        let target = self.with_timeout(locator, &options)?;
        let default_mode = if name == "toHaveClass" {
            DefaultMatchMode::Exact
        } else {
            DefaultMatchMode::Contains
        };
        let (expected, exact) = self.matcher_text(
            args.need(0, "the expected class")?,
            default_mode,
            None,
            &format!("this `{name}()` value is not converted"),
        )?;
        let negate = polarity == AssertionPolarity::Negated;
        self.needs.helpers.insert(Helper::ExpectClass);
        Ok(code(format!(
            "support::expect_class(&{target}, {expected}, {exact}, {negate}).await?;"
        )))
    }

    fn flip_bool_option(&mut self, options: &[(Cow<'_, str>, &Expr)], key: &str) -> TResult<bool> {
        Ok(match option(options, key) {
            Some(value) => !self.boolean(value)?,
            None => false,
        })
    }
}

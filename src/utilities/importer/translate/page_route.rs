use std::fmt::Write as _;

use super::super::emit::{Line, float, rust_str, signed_whole};
use super::super::parser::Expr;
use super::Translator;
use super::page_network::{single_arrow_expr, strip_await};
use super::tables::{Args, EmitTarget, Ev, Lit, TResult, check_options, option};

impl Translator<'_> {
    /// Translates static `page.route(glob, r => r.abort() | r.fulfill(...) | r.continue(...))`.
    pub(super) fn page_route(&mut self, args: &Args<'_>, target: EmitTarget) -> TResult<Ev> {
        let url_glob = self.literal_text(args.need(0, "the route URL")?, "route URL")?;
        let handler = args.need(1, "the route handler")?;
        let Expr::Function(func) = handler else {
            return Err("request interception (`route()`) is not converted".to_owned());
        };
        let route_param = func
            .params
            .first()
            .and_then(|p| p.name.as_deref())
            .ok_or_else(|| "request interception (`route()`) is not converted".to_owned())?;
        let body = single_arrow_expr(&func.body)
            .map(strip_await)
            .ok_or_else(|| "request interception (`route()`) is not converted".to_owned())?;
        let Expr::Call {
            callee,
            args: call_args,
        } = body
        else {
            return Err("request interception (`route()`) is not converted".to_owned());
        };
        let Expr::Member { object, property } = callee.as_ref() else {
            return Err("request interception (`route()`) is not converted".to_owned());
        };
        if !matches!(object.as_ref(), Expr::Ident(id) if id == route_param) {
            return Err("request interception (`route()`) is not converted".to_owned());
        }
        let call_args = Args::new(call_args)?;
        let rule = match property.as_str() {
            "abort" => {
                if !call_args.pos.is_empty() || !call_args.kw.is_empty() {
                    return Err("request interception (`route()`) is not converted".to_owned());
                }
                self.needs.sb_cdp.insert("Rule");
                format!("Rule::block().url({})", rust_str(&url_glob))
            }
            "fulfill" => {
                let response = self.route_fulfill_response(&call_args)?;
                self.needs.sb_cdp.insert("Rule");
                self.needs.sb_cdp.insert("Response");
                format!("Rule::fulfill({response}).url({})", rust_str(&url_glob))
            }
            "continue" => {
                let rule = self.route_continue_rule(&url_glob, &call_args)?;
                self.needs.sb_cdp.insert("Rule");
                rule
            }
            _ => return Err("request interception (`route()`) is not converted".to_owned()),
        };
        let line = Line::Code(format!(
            "let _intercept = page.intercept(vec![{rule}]).await?;"
        ));
        Ok(self.emit_or_defer(vec![line], target))
    }

    fn route_continue_rule(&mut self, url_glob: &str, args: &Args<'_>) -> TResult<String> {
        let options = args.options(0)?;
        check_options(
            "continue",
            &options,
            &["url", "method", "headers", "postData"],
        )?;
        let mut rule = format!("Rule::modify().url({})", rust_str(url_glob));
        if let Some(redirect) = option(&options, "url") {
            let redirect = self.owned_string_arg(redirect)?;
            let _ = write!(rule, ".redirect_to({redirect})");
        }
        if let Some(method) = option(&options, "method") {
            let method = self.owned_string_arg(method)?;
            let _ = write!(rule, ".change_method({method})");
        }
        if let Some(body) = option(&options, "postData") {
            let body = self.text(body)?;
            let _ = write!(rule, ".replace_body({body})");
        }
        if let Some(headers_expr) = option(&options, "headers") {
            let Expr::Object(entries) = headers_expr else {
                return Err("route continue headers must be an object literal".to_owned());
            };
            for (key, value) in entries {
                if key == "..." {
                    return Err("spread headers in `route.continue()` are not converted".to_owned());
                }
                let val = self.owned_string_arg(value)?;
                let _ = write!(rule, ".set_header({}, {val})", rust_str(key));
            }
        }
        Ok(rule)
    }

    fn route_fulfill_response(&mut self, args: &Args<'_>) -> TResult<String> {
        let options = args.options(0)?;
        check_options(
            "fulfill",
            &options,
            &["status", "body", "json", "contentType", "headers"],
        )?;
        let status: u16 = match option(&options, "status") {
            Some(expr) => {
                let raw = self.whole_number(expr, "status")?;
                u16::try_from(raw)
                    .ok()
                    .ok_or_else(|| format!("status {raw} exceeds u16::MAX"))?
            }
            None => 200,
        };
        let (body, default_json_ct) = match (option(&options, "body"), option(&options, "json")) {
            (Some(_), Some(_)) => {
                return Err(
                    "route `fulfill()` with both `body` and `json` is not converted".to_owned(),
                );
            }
            (Some(expr), None) => (self.text(expr)?, false),
            (None, Some(expr)) => (self.json_expr_literal(expr)?, true),
            (None, None) => ("\"\"".to_owned(), false),
        };
        let mut resp = format!("Response::new({status}, {body})");
        if let Some(ct) = option(&options, "contentType") {
            let ct = self.text(ct)?;
            let _ = write!(resp, ".header(\"content-type\", {ct})");
        } else if default_json_ct {
            resp.push_str(".header(\"content-type\", \"application/json\")");
        }
        if let Some(headers_expr) = option(&options, "headers") {
            let Expr::Object(entries) = headers_expr else {
                return Err("route fulfill headers must be an object literal".to_owned());
            };
            for (key, value) in entries {
                let val = self.text(value)?;
                let _ = write!(resp, ".header({}, {val})", rust_str(key));
            }
        }
        Ok(resp)
    }

    fn json_expr_literal(&mut self, expr: &Expr) -> TResult<String> {
        let mut serialized = String::new();
        self.write_json_expr(expr, &mut serialized)?;
        Ok(rust_str(&serialized))
    }

    fn write_json_expr(&mut self, expr: &Expr, out: &mut String) -> TResult<()> {
        match expr {
            Expr::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    self.write_json_expr(item, out)?;
                }
                out.push(']');
                Ok(())
            }
            Expr::Object(entries) => {
                out.push('{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if key == "..." {
                        return Err(
                            "spread entries in `fulfill({ json })` are not converted".to_owned()
                        );
                    }
                    if index > 0 {
                        out.push(',');
                    }
                    push_json_str(out, key);
                    out.push(':');
                    self.write_json_expr(value, out)?;
                }
                out.push('}');
                Ok(())
            }
            _ => match self.eval(expr)? {
                Ev::Lit(Lit::Str(s)) => {
                    push_json_str(out, &s);
                    Ok(())
                }
                Ev::Lit(Lit::Bool(b)) => {
                    out.push_str(if b { "true" } else { "false" });
                    Ok(())
                }
                Ev::Lit(Lit::Null) => {
                    out.push_str("null");
                    Ok(())
                }
                Ev::Lit(Lit::Num(n)) => {
                    if let Some(int) = signed_whole(n) {
                        let _ = write!(out, "{int}");
                        Ok(())
                    } else if let Some(formatted) = float(n) {
                        out.push_str(&formatted);
                        Ok(())
                    } else {
                        Err("a non-finite number in `fulfill({ json })`".to_owned())
                    }
                }
                _ => Err("a dynamic value in `fulfill({ json })` is not converted".to_owned()),
            },
        }
    }
}

fn push_json_str(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

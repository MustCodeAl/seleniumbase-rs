use std::fmt::Write as _;

use super::super::emit::{Line, rust_str};
use super::super::parser::{Arg, Expr, FnBody, StmtKind};
use super::Translator;
use super::tables::{
    Args, EmitTarget, Ev, Lit, TResult, Ty, check_options, code, option, regex_text,
};

/// Whether a network waiter observes responses or requests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NetworkEventKind {
    Response,
    Request,
}

impl NetworkEventKind {
    fn method_name(self) -> &'static str {
        match self {
            Self::Response => "wait_for_response",
            Self::Request => "wait_for_request",
        }
    }

    fn param_name(self) -> &'static str {
        match self {
            Self::Response => "res",
            Self::Request => "req",
        }
    }

    fn ty(self) -> Ty {
        match self {
            Self::Response => Ty::Response,
            Self::Request => Ty::Request,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Response => "waitForResponse",
            Self::Request => "waitForRequest",
        }
    }
}

impl Translator<'_> {
    /// Translates `page.waitForLoadState(...)`.
    pub(super) fn page_wait_for_load_state(&mut self, args: &Args<'_>) -> TResult<Ev> {
        let variant = match args.get(0) {
            None => "Load",
            Some(expr) => match self.literal_text(expr, "load state")?.as_str() {
                "load" => "Load",
                "domcontentloaded" => "DomContentLoaded",
                "networkidle" => "NetworkIdle",
                other => return Err(format!("the load state {other:?} is not converted")),
            },
        };
        self.needs.sb_cdp.insert("LoadState");
        Ok(code(format!(
            "page.wait_for_load_state(LoadState::{variant}).await?;"
        )))
    }

    /// Translates `page.waitForResponse(...)` and `page.waitForRequest(...)`.
    pub(super) fn page_wait_for_network_event(
        &mut self,
        kind: NetworkEventKind,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let pred_expr = args.need(0, "the network filter")?;
        let options = args.options(1)?;
        check_options(kind.label(), &options, &["timeout"])?;
        let target = self.with_timeout("page", &options)?;
        let closure = self.network_predicate(kind, pred_expr)?;
        Ok(Ev::Value(
            format!("{target}.{}({closure}).await?", kind.method_name()),
            kind.ty(),
        ))
    }

    /// Parses `page.expectResponse(...)` or `page.expectRequest(...)` in a `with` block.
    pub(super) fn expect_network_call(
        &mut self,
        kind: NetworkEventKind,
        expr: &Expr,
    ) -> TResult<(String, Ty)> {
        let Expr::Call { args, .. } = strip_await(expr) else {
            return Err(format!("`with page.{}()` is not converted", kind.label()));
        };
        let parsed = Args::new(args)?;
        let pred_expr = parsed.need(0, "the network filter")?;
        let options = parsed.options(1)?;
        check_options(kind.label(), &options, &["timeout"])?;
        let target = self.with_timeout("page", &options)?;
        let closure = self.network_predicate(kind, pred_expr)?;
        Ok((
            format!("{target}.{}({closure})", kind.method_name()),
            kind.ty(),
        ))
    }

    fn network_predicate(&mut self, kind: NetworkEventKind, expr: &Expr) -> TResult<String> {
        let param = kind.param_name();
        match expr {
            Expr::Function(func) => {
                let bound = func
                    .params
                    .first()
                    .and_then(|p| p.name.as_deref())
                    .ok_or_else(|| {
                        format!(
                            "a `{}()` callback without a parameter is not converted",
                            kind.label()
                        )
                    })?;
                let body_expr = single_arrow_expr(&func.body).ok_or_else(|| {
                    format!(
                        "a multi-statement `{}()` callback is not converted",
                        kind.label()
                    )
                })?;
                let cond = self.translate_net_pred_expr(kind, bound, param, body_expr)?;
                Ok(format!("|{param}| {cond}"))
            }
            _ => match self.eval(expr)? {
                Ev::Lit(Lit::Str(glob)) => Ok(glob_url_closure(param, &glob)),
                Ev::Lit(Lit::Regex { pattern, flags }) => {
                    let (text, exact) = regex_text(&pattern, &flags)?;
                    let op = if exact {
                        format!("{param}.url == {}", rust_str(&text))
                    } else {
                        format!("{param}.url.contains({})", rust_str(&text))
                    };
                    Ok(format!("|{param}| {op}"))
                }
                _ => Err(format!("this `{}()` filter is not converted", kind.label())),
            },
        }
    }

    fn translate_net_pred_expr(
        &mut self,
        kind: NetworkEventKind,
        bound: &str,
        param: &str,
        expr: &Expr,
    ) -> TResult<String> {
        match expr {
            Expr::Unary { op: "!", operand } => {
                let inner = self.translate_net_pred_expr(kind, bound, param, operand)?;
                Ok(format!("!({inner})"))
            }
            Expr::Binary {
                op: "&&" | "||",
                left,
                right,
            } => {
                let op_str = if matches!(expr, Expr::Binary { op: "&&", .. }) {
                    "&&"
                } else {
                    "||"
                };
                let lhs = self.translate_net_pred_expr(kind, bound, param, left)?;
                let rhs = self.translate_net_pred_expr(kind, bound, param, right)?;
                Ok(format!("{lhs} {op_str} {rhs}"))
            }
            Expr::Binary {
                op: op @ ("===" | "==" | "!==" | "!="),
                left,
                right,
            } => self.translate_net_cmp(kind, bound, param, op, left, right),
            Expr::Call { callee, args } => {
                self.translate_net_call(kind, bound, param, callee, args)
            }
            _ => Err(format!(
                "this `{}()` predicate expression is not converted",
                kind.label()
            )),
        }
    }

    fn translate_net_cmp(
        &mut self,
        kind: NetworkEventKind,
        bound: &str,
        param: &str,
        op: &str,
        left: &Expr,
        right: &Expr,
    ) -> TResult<String> {
        let rust_op = if op.starts_with('!') { "!=" } else { "==" };
        if is_net_field(left, bound, "status") && kind == NetworkEventKind::Response {
            let code_num = self.whole_number(right, "status code")?;
            return Ok(format!("{param}.status {rust_op} {code_num}"));
        }
        if is_net_field(left, bound, "method") && kind == NetworkEventKind::Request {
            let method = self.text(right)?;
            return Ok(format!("{param}.method {rust_op} {method}"));
        }
        if is_net_field(left, bound, "url") {
            let url = self.text(right)?;
            return Ok(format!("{param}.url {rust_op} {url}"));
        }
        Err(format!(
            "this `{}()` comparison is not converted",
            kind.label()
        ))
    }

    fn translate_net_call(
        &mut self,
        kind: NetworkEventKind,
        bound: &str,
        param: &str,
        callee: &Expr,
        args: &[Arg],
    ) -> TResult<String> {
        let Expr::Member { object, property } = callee else {
            return Err(format!("this `{}()` call is not converted", kind.label()));
        };
        if property == "ok" && kind == NetworkEventKind::Response && is_net_param(object, bound) {
            return Ok(format!("(200..300).contains(&{param}.status)"));
        }
        if is_net_field(object, bound, "url")
            && let [Arg::Pos(arg_expr)] = args
        {
            return match property.as_str() {
                "includes" => Ok(format!("{param}.url.contains({})", self.text(arg_expr)?)),
                "startsWith" => Ok(format!("{param}.url.starts_with({})", self.text(arg_expr)?)),
                "endsWith" => Ok(format!("{param}.url.ends_with({})", self.text(arg_expr)?)),
                "match" => match self.eval(arg_expr)? {
                    Ev::Lit(Lit::Regex { pattern, flags }) => {
                        let (text, exact) = regex_text(&pattern, &flags)?;
                        if exact {
                            Ok(format!("{param}.url == {}", rust_str(&text)))
                        } else {
                            Ok(format!("{param}.url.contains({})", rust_str(&text)))
                        }
                    }
                    _ => Err(format!(
                        "this `{}()` regex filter is not converted",
                        kind.label()
                    )),
                },
                _ => Err(format!(
                    "this `{}()` URL check is not converted",
                    kind.label()
                )),
            };
        }
        Err(format!("this `{}()` call is not converted", kind.label()))
    }

    /// Translates static `page.route(glob, r => r.abort() | r => r.fulfill(...))`.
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
            _ => return Err("request interception (`route()`) is not converted".to_owned()),
        };
        let line = Line::Code(format!(
            "let _intercept = page.intercept(vec![{rule}]).await?;"
        ));
        Ok(self.emit_or_defer(vec![line], target))
    }

    fn route_fulfill_response(&mut self, args: &Args<'_>) -> TResult<String> {
        let options = args.options(0)?;
        check_options(
            "fulfill",
            &options,
            &["status", "body", "contentType", "headers"],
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
        let body = match option(&options, "body") {
            Some(expr) => self.text(expr)?,
            None => "\"\"".to_owned(),
        };
        let mut resp = format!("Response::new({status}, {body})");
        if let Some(ct) = option(&options, "contentType") {
            let ct = self.text(ct)?;
            let _ = write!(resp, ".header(\"content-type\", {ct})");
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
}

fn single_arrow_expr(body: &FnBody) -> Option<&Expr> {
    match body {
        FnBody::Expr(expr) => Some(expr.as_ref()),
        FnBody::Block(stmts) => match stmts.as_slice() {
            [stmt] => match &stmt.kind {
                StmtKind::Expr(expr) => Some(expr),
                StmtKind::Return(Some(expr)) => Some(expr),
                _ => None,
            },
            _ => None,
        },
    }
}

fn strip_await(mut expr: &Expr) -> &Expr {
    while let Expr::Await(inner) = expr {
        expr = inner.as_ref();
    }
    expr
}

fn is_net_param(expr: &Expr, bound: &str) -> bool {
    matches!(expr, Expr::Ident(name) if name == bound)
}

fn is_net_field(expr: &Expr, bound: &str, field: &str) -> bool {
    match expr {
        Expr::Member { object, property } => property == field && is_net_param(object, bound),
        Expr::Call { callee, args } if args.is_empty() => {
            matches!(callee.as_ref(), Expr::Member { object, property } if property == field && is_net_param(object, bound))
        }
        _ => false,
    }
}

fn glob_url_closure(param: &str, glob: &str) -> String {
    let parts: Vec<&str> = glob.split('*').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return "|_| true".to_owned();
    }
    if !glob.contains('*') && glob.contains("://") {
        return format!("|{param}| {param}.url == {}", rust_str(glob));
    }
    let checks: Vec<String> = parts
        .iter()
        .map(|part| format!("{param}.url.contains({})", rust_str(part)))
        .collect();
    format!("|{param}| {}", checks.join(" && "))
}

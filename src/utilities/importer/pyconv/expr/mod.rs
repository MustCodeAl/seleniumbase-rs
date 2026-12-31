//! Expressions: Python values and calls as Rust code.
//!
//! A call whose Rust equal awaits and is used as a value is written to a
//! `let` first (`let selected = sb.is_selected("#a").await?;`), so no await
//! sits inside the arguments of another call.

use std::alloc::Allocator;
use std::borrow::Cow;
use std::fmt::Write as _;

use super::ast::{Arg, BinOp, Expr, FPart, UnOp};
use super::table::{Call, Fill, Flow, K, P, Ret, TABLE};
use super::tr::{
    Bound, Rendered, Skip, TResult, Tr, Ty, Val, bind_in, compare_operand, one_line, py_repr, quote,
};
use crate::common::arena::ScratchArena;

/// The Python method `name` (or an alias of it) and its Rust call.
fn lookup(name: &str) -> Option<&'static Call> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static INDEX: OnceLock<HashMap<&'static str, &'static Call>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let entries = TABLE.iter().chain(super::generated::GENERATED.iter());
        let mut map = HashMap::with_capacity(TABLE.len() + super::generated::GENERATED.len());
        for entry in entries {
            for &alias in entry.py {
                map.entry(alias).or_insert(entry);
            }
        }
        map
    });
    index.get(name).copied()
}

/// A piece of a string that is built from parts.
pub(super) enum Piece<'p> {
    /// Literal text.
    Lit(Cow<'p, str>),
    /// A value written with `{}`.
    Arg(Val),
}

/// Appends `text` into `out`, doubling `{` and `}` for a Rust format literal.
fn extend_escaped_braces(out: &mut String, text: &str) {
    let mut rest = text;
    while let Some(pos) = rest.find(['{', '}']) {
        out.push_str(&rest[..pos]);
        let ch = rest.as_bytes()[pos];
        out.push_str(if ch == b'{' { "{{" } else { "}}" });
        rest = &rest[pos + 1..];
    }
    out.push_str(rest);
}

/// The `format!` template and arguments of `pieces`, or the literal text when
/// there are no arguments.
fn template_of<'p, PA: Allocator, AA: Allocator + Copy>(
    pieces: Vec<Piece<'p>, PA>,
    arg_alloc: AA,
) -> (String, Vec<String, AA>, String) {
    let mut lit_bytes = 0_usize;
    let mut arg_count = 0_usize;
    for piece in &pieces {
        match piece {
            Piece::Lit(text) => lit_bytes += text.len(),
            Piece::Arg(_) => arg_count += 1,
        }
    }
    let mut template = String::with_capacity(lit_bytes + arg_count * 4);
    let mut plain = String::with_capacity(if arg_count == 0 { lit_bytes } else { 0 });
    let mut args = Vec::with_capacity_in(arg_count, arg_alloc);
    for piece in pieces {
        match piece {
            Piece::Lit(text) => {
                if arg_count == 0 {
                    plain.push_str(&text);
                }
                extend_escaped_braces(&mut template, &text);
            }
            Piece::Arg(value) => {
                template.push_str(if matches!(value.ty, Ty::List(_)) {
                    "{:?}"
                } else {
                    "{}"
                });
                args.push(value.code);
            }
        }
    }
    (template, args, plain)
}

/// A string built from `pieces`: a literal, or a `format!`.
pub(super) fn format_pieces<'p, PA: Allocator, AA: Allocator + Copy>(
    pieces: Vec<Piece<'p>, PA>,
    arg_alloc: AA,
) -> Val {
    if pieces.len() == 1
        && let Some(Piece::Lit(single)) = pieces.first()
    {
        return Val::new(quote(single), Ty::Str);
    }
    let (template, args, plain) = template_of(pieces, arg_alloc);
    if args.is_empty() {
        return Val::new(quote(&plain), Ty::Str);
    }
    let mut out = String::with_capacity(template.len() + args.len() * 8 + 16);
    out.push_str("format!(");
    out.push_str(&quote(&template));
    for arg in &args {
        out.push_str(", ");
        out.push_str(arg);
    }
    out.push(')');
    Val::new(out, Ty::String)
}

/// The name a hoisted value gets: the method without `is_`, `get_` or `has_`.
fn hint_for(method: &str) -> &str {
    for prefix in ["is_", "get_", "has_"] {
        if let Some(rest) = method.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest;
        }
    }
    method
}

/// A float literal for a whole number written in Python.
fn float_literal(code: &str) -> String {
    if code.chars().all(|c| c.is_ascii_digit()) {
        format!("{code}.0")
    } else {
        code.to_owned()
    }
}

/// Coerces an arithmetic operand to `f64` without redundant `as f64` casts.
fn as_float_operand<A: Allocator>(val: &Val, expr: &Expr<'_, A>) -> String {
    match val.ty {
        Ty::Float => val.operand(),
        Ty::Int if expr_is_literal(expr) => float_literal(&val.code),
        _ => format!("{} as f64", val.operand()),
    }
}

/// The Rust code of a number written in Python.
fn number(text: &str, float: bool) -> Val {
    let mut code = text.to_owned();
    if code.starts_with('.') {
        code.insert(0, '0');
    }
    Val::new(code, if float { Ty::Float } else { Ty::Int })
}

/// Whether an awaiting call inside an expression is lifted into a `let` binding.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum CallHoist {
    HoistToLet,
    KeepInline,
}

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// The expression as Rust code; an awaiting call is first written to a
    /// `let`.
    pub(super) fn expr(&mut self, expr: &Expr<'src, A>) -> TResult<Val> {
        self.value(expr, CallHoist::HoistToLet)
    }

    /// The expression as Rust code. With [`CallHoist::KeepInline`], an awaiting call
    /// stays in the expression (for the right side of a `let`).
    pub(super) fn value(&mut self, expr: &Expr<'src, A>, hoist: CallHoist) -> TResult<Val> {
        match expr {
            Expr::Str(text) => Ok(Val::new(quote(text), Ty::Str)),
            Expr::FStr(parts) => self.fstring(parts),
            Expr::Num { text, float } => Ok(number(text, *float)),
            Expr::Bool(value) => Ok(Val::new(value.to_string(), Ty::Bool)),
            Expr::None => Ok(Val::new("None", Ty::Unit)),
            Expr::Name(name) => self.name(name),
            Expr::List(items) | Expr::Tuple(items) => self.list(items),
            Expr::Dict(_) => Err(Skip::warn("a dict is not translated")),
            Expr::Attr(base, attr) => {
                if let Some(result) = self.try_selenium_attr(base, attr) {
                    let rendered = result?;
                    self.rendered_value(rendered, attr, hoist)
                } else {
                    self.attribute(base, attr)
                }
            }
            Expr::Call(func, args) => {
                let rendered = self.render_any(func, args)?;
                let hint = match &**func {
                    Expr::Attr(_, method) => hint_for(method),
                    _ => "value",
                };
                self.rendered_value(rendered, hint, hoist)
            }
            Expr::Index(base, index) => self.index(base, index),
            Expr::Unary(op, operand) => self.unary(*op, operand),
            Expr::Binary(..) => self.binary(expr),
            Expr::IfExp(test, then, orelse) => self.if_exp(test, then, orelse),
            Expr::Other(text) => Err(Skip::warn(format!(
                "`{}` is not translated",
                one_line(text)
            ))),
        }
    }

    fn rendered_value(&mut self, rendered: Rendered, hint: &str, hoist: CallHoist) -> TResult<Val> {
        if rendered.ty == Ty::Unit {
            return Err(Skip::warn("this call gives back nothing"));
        }
        if rendered.awaits && hoist == CallHoist::HoistToLet {
            let name = self.temp(hint);
            self.emit(format!("let {name} = {};", rendered.code));
            return Ok(Val::new(name, rendered.ty));
        }
        Ok(Val::new(rendered.code, rendered.ty))
    }

    /// Whether translating `expr` may write a `let` first.
    pub(super) fn may_await(&self, expr: &Expr<'src, A>) -> bool {
        match expr {
            Expr::Call(func, args) => {
                self.receiver_method(func).is_some()
                    || self.is_selenium_await_call(func)
                    || matches!(&**func, Expr::Attr(base, _) if self.may_await(base))
                    || args.iter().any(|arg| match arg {
                        Arg::Pos(value) | Arg::Kw(_, value) => self.may_await(value),
                        Arg::Spread(_) => false,
                    })
            }
            Expr::Attr(base, attr) => {
                self.try_selenium_attr(base, attr).is_some() || self.may_await(base)
            }
            Expr::Unary(_, operand) => self.may_await(operand),
            Expr::Binary(left, _, right) => self.may_await(left) || self.may_await(right),
            Expr::IfExp(cond, then_expr, else_expr) => {
                self.may_await(cond) || self.may_await(then_expr) || self.may_await(else_expr)
            }
            Expr::Index(target, index) => self.may_await(target) || self.may_await(index),
            Expr::List(items) | Expr::Tuple(items) => items.iter().any(|item| self.may_await(item)),
            Expr::FStr(parts) => parts.iter().any(|part| match part {
                FPart::Expr(value) => self.may_await(value),
                FPart::Lit(_) => false,
            }),
            _ => false,
        }
    }

    fn name(&mut self, name: &str) -> TResult<Val> {
        if self.receivers.contains(name) {
            return Err(Skip::warn(format!(
                "`{name}` (the browser) cannot be used as a value"
            )));
        }
        if let Some(var) = self.var(name) {
            return Ok(Val::new(var.rust.clone(), var.ty.clone()));
        }
        if self.failed.contains(name) {
            return Err(Skip::warn(format!(
                "'{name}' is not defined because its assignment was not converted"
            )));
        }

        Err(Skip::error(format!("the name '{name}' is not defined")))
    }

    fn fstring(&mut self, parts: &[FPart<'src, A>]) -> TResult<Val> {
        let scratch = ScratchArena::<1024>::new();
        let mut pieces = scratch.vec_with_capacity::<Piece<'_>>(parts.len());
        for part in parts {
            match part {
                FPart::Lit(text) => pieces.push(Piece::Lit(Cow::Borrowed(text.as_ref()))),
                FPart::Expr(value) => {
                    if is_colorama(value) {
                        continue;
                    }
                    let value = self.expr(value)?;
                    if !matches!(
                        value.ty,
                        Ty::Str | Ty::String | Ty::Int | Ty::Float | Ty::Bool | Ty::List(_)
                    ) {
                        return Err(Skip::warn("this value cannot be put in a string"));
                    }
                    pieces.push(Piece::Arg(value));
                }
            }
        }
        Ok(format_pieces(pieces, scratch.allocator()))
    }

    fn list(&mut self, items: &[Expr<'src, A>]) -> TResult<Val> {
        if items.is_empty() {
            return Ok(Val::new("Vec::new()", Ty::List(Box::new(Ty::Unknown))));
        }
        let scratch = ScratchArena::<1024>::new();
        let mut vals = scratch.vec_with_capacity::<Val>(items.len());
        for item in items {
            vals.push(self.expr(item)?);
        }
        if vals.iter().all(|value| value.ty.is_text()) {
            let mut out = String::with_capacity(vals.len() * 12 + 28);
            out.push('[');
            for (idx, value) in vals.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                if value.ty == Ty::String {
                    let _ = write!(out, "&{}", value.operand());
                } else {
                    out.push_str(&value.code);
                }
            }
            out.push_str("].map(String::from).to_vec()");
            return Ok(Val::new(out, Ty::List(Box::new(Ty::Str))));
        }
        for number in [Ty::Int, Ty::Float, Ty::Bool] {
            if vals.iter().all(|value| value.ty == number) {
                let mut out = String::with_capacity(vals.len() * 6 + 6);
                out.push_str("vec![");
                for (idx, value) in vals.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&value.code);
                }
                out.push(']');
                return Ok(Val::new(out, Ty::List(Box::new(number))));
            }
        }
        Err(Skip::warn("a list of mixed values is not translated"))
    }

    fn attribute(&mut self, base: &Expr<'src, A>, attr: &str) -> TResult<Val> {
        if let Expr::Name(name) = base {
            if *name == "Fore" || *name == "Style" || *name == "colorama" {
                return Ok(Val::new("\"\"", Ty::Str));
            }
            if (*name == "p" || *name == "playwright")
                && (attr == "chromium" || attr == "firefox" || attr == "webkit")
            {
                return Ok(Val::new("page.browser()", Ty::Locator));
            }
            if *name == "browser" && attr == "contexts" {
                return Ok(Val::new(
                    "vec![page.context()]",
                    Ty::List(Box::new(Ty::Locator)),
                ));
            }
        }
        if let Expr::Attr(_inner, inner_attr) = base
            && (*inner_attr == "Fore" || *inner_attr == "Style")
        {
            return Ok(Val::new("\"\"", Ty::Str));
        }
        if let Expr::Name(name) = base
            && self.receivers.contains(*name)
        {
            if attr == "driver" {
                return Ok(Val::new("page", Ty::Locator));
            }
            if !self.cdp {
                let mapped = match attr {
                    "headless" => Some(Val::new("sb.is_headless()", Ty::Bool)),
                    "headed" => Some(Val::new("sb.is_headed()", Ty::Bool)),
                    "browser" => Some(Val::new("sb.browser_name()", Ty::Str)),
                    "recorder_mode" => Some(Val::new("sb.is_recorder_mode()", Ty::Bool)),
                    "_reuse_session" | "reuse_session" => {
                        Some(Val::new("sb.is_reuse_session()", Ty::Bool))
                    }
                    _ => None,
                };
                if let Some(val) = mapped {
                    return Ok(val);
                }
            }
            return Err(Skip::warn(format!("`{name}.{attr}` has no Rust equal")));
        }
        if matches!(base, Expr::Name(name) if self.var(name).is_none()) {
            return Err(Skip::warn(format!(
                "`{}.{attr}` is not translated",
                py_repr(base)
            )));
        }

        let value = self.expr(base)?;
        match (&value.ty, attr) {
            (Ty::Alert | Ty::Locator, "text") => {
                let name = self.temp("text");
                self.emit(format!("let {name} = {}.text().await?;", value.operand()));
                Ok(Val::new(name, Ty::String))
            }
            _ => Err(Skip::warn(format!(
                "`{}.{attr}` is not translated",
                py_repr(base)
            ))),
        }
    }

    fn index(&mut self, base: &Expr<'src, A>, index: &Expr<'src, A>) -> TResult<Val> {
        let list = self.expr(base)?;
        let position = self.expr(index)?;
        let Ty::Int = position.ty else {
            return Err(Skip::warn(
                "only a list can be indexed, with a whole number",
            ));
        };
        let element_ty = match &list.ty {
            Ty::List(element) if **element != Ty::Str => (**element).clone(),
            _ => Ty::String,
        };
        let code = if position.code == "-1" {
            format!("{}.last().cloned().unwrap_or_default()", list.operand())
        } else if position.code.starts_with('-') {
            if let Ok(neg_idx) = position.code.parse::<i64>() {
                let nth = (-neg_idx).saturating_sub(1);
                format!(
                    "{}.iter().rev().nth({nth}).cloned().unwrap_or_default()",
                    list.operand()
                )
            } else {
                let offset = position.code.trim_start_matches('-');
                format!(
                    "{}.iter().rev().nth(({offset}).saturating_sub(1)).cloned().unwrap_or_default()",
                    list.operand()
                )
            }
        } else {
            format!("{}[{}].clone()", list.operand(), position.code)
        };
        Ok(Val::new(code, element_ty))
    }

    /// A value as a `bool` expression.
    pub(super) fn truthy(&self, value: Val) -> TResult<Val> {
        match value.ty {
            Ty::Bool => Ok(value),
            Ty::Str | Ty::String | Ty::List(_) => Ok(Val::compound(
                format!("!{}.is_empty()", value.operand()),
                Ty::Bool,
            )),
            Ty::Int => Ok(Val::compound(format!("{} != 0", value.operand()), Ty::Bool)),
            _ => Err(Skip::warn("this value cannot be used as a condition")),
        }
    }

    /// A condition: the expression as a `bool` expression.
    pub(super) fn condition(&mut self, expr: &Expr<'src, A>) -> TResult<Val> {
        let value = self.expr(expr)?;
        self.truthy(value)
    }

    fn unary(&mut self, op: UnOp, operand: &Expr<'src, A>) -> TResult<Val> {
        let value = self.expr(operand)?;
        match op {
            UnOp::Not => {
                let truth = self.truthy(value)?;
                Ok(Val::new(format!("!{}", truth.operand()), Ty::Bool))
            }
            UnOp::Neg if value.ty.is_number() => {
                Ok(Val::new(format!("-{}", value.operand()), value.ty.clone()))
            }
            UnOp::Pos if value.ty.is_number() => Ok(value),
            _ => Err(Skip::warn("this unary operator is not translated")),
        }
    }

    fn if_exp(
        &mut self,
        test: &Expr<'src, A>,
        then: &Expr<'src, A>,
        orelse: &Expr<'src, A>,
    ) -> TResult<Val> {
        let condition = self.condition(test)?;
        let then_val = self.expr(then)?;
        let else_val = self.expr(orelse)?;
        if then_val.ty.is_text() && else_val.ty.is_text() {
            let owned = |value: &Val| match value.ty {
                Ty::String => value.code.clone(),
                _ => format!("{}.to_owned()", value.operand()),
            };
            let both_str = then_val.ty == Ty::Str && else_val.ty == Ty::Str;
            let (then_code, else_code) = if both_str {
                (then_val.code.clone(), else_val.code.clone())
            } else {
                (owned(&then_val), owned(&else_val))
            };
            let ty = if both_str { Ty::Str } else { Ty::String };
            return Ok(Val::compound(
                format!(
                    "if {} {{ {then_code} }} else {{ {else_code} }}",
                    condition.code
                ),
                ty,
            ));
        }
        if then_val.ty == else_val.ty && then_val.ty != Ty::Unknown {
            let ty = then_val.ty.clone();
            return Ok(Val::compound(
                format!(
                    "if {} {{ {} }} else {{ {} }}",
                    condition.code, then_val.code, else_val.code
                ),
                ty,
            ));
        }
        Err(Skip::warn(
            "a conditional expression of mixed values is not translated",
        ))
    }

    fn binary(&mut self, expr: &Expr<'src, A>) -> TResult<Val> {
        let Expr::Binary(left, op, right) = expr else {
            return Err(Skip::warn("not a binary expression"));
        };
        match op {
            BinOp::Add => self.add(expr),
            BinOp::Mod => self.modulo(left, right),
            BinOp::And | BinOp::Or => {
                let lhs = self.condition(left)?;
                let rhs = self.condition(right)?;
                let symbol = if *op == BinOp::And { "&&" } else { "||" };
                Ok(Val::compound(
                    format!("{} {symbol} {}", lhs.operand(), rhs.operand()),
                    Ty::Bool,
                ))
            }
            BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::FloorDiv => {
                let lhs = self.expr(left)?;
                let rhs = self.expr(right)?;
                if !(lhs.ty.is_number() && rhs.ty.is_number()) {
                    return Err(Skip::warn("arithmetic on values that are not numbers"));
                }
                let ty = if lhs.ty == Ty::Float || rhs.ty == Ty::Float {
                    Ty::Float
                } else {
                    Ty::Int
                };
                let lhs_op = if ty == Ty::Float {
                    as_float_operand(&lhs, left)
                } else {
                    lhs.operand()
                };
                let rhs_op = if ty == Ty::Float {
                    as_float_operand(&rhs, right)
                } else {
                    rhs.operand()
                };
                let code = match op {
                    BinOp::Sub => format!("{lhs_op} - {rhs_op}"),
                    BinOp::Mul => format!("{lhs_op} * {rhs_op}"),
                    BinOp::Div => {
                        return Ok(Val::compound(
                            format!(
                                "{} / {}",
                                as_float_operand(&lhs, left),
                                as_float_operand(&rhs, right)
                            ),
                            Ty::Float,
                        ));
                    }
                    _ => format!("{lhs_op} / {rhs_op}"),
                };
                Ok(Val::compound(code, ty))
            }
            BinOp::In | BinOp::NotIn => self.membership(left, right, *op == BinOp::NotIn),
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                self.comparison(left, *op, right)
            }
            BinOp::Is | BinOp::IsNot | BinOp::Other => {
                Err(Skip::warn("this operator is not translated"))
            }
        }
    }

    fn add(&mut self, expr: &Expr<'src, A>) -> TResult<Val> {
        let scratch = ScratchArena::<1024>::new();
        let mut operands = scratch.vec::<&Expr<'src, A>>();
        collect_add(expr, &mut operands);
        if operands.iter().any(|op| !is_colorama(op)) {
            operands.retain(|op| !is_colorama(op));
        }
        let mut vals = scratch.vec_with_capacity::<Val>(operands.len());
        for operand in &operands {
            vals.push(self.expr(operand)?);
        }
        if vals.iter().all(|value| value.ty.is_text()) {
            let mut pieces = scratch.vec_with_capacity::<Piece<'_>>(operands.len());
            for (operand, value) in operands.iter().zip(vals) {
                match operand {
                    Expr::Str(text) => pieces.push(Piece::Lit(Cow::Borrowed(text.as_ref()))),
                    _ => pieces.push(Piece::Arg(value)),
                }
            }
            return Ok(format_pieces(pieces, scratch.allocator()));
        }
        if vals.iter().all(|value| value.ty.is_number()) {
            let ty = if vals.iter().any(|value| value.ty == Ty::Float) {
                Ty::Float
            } else {
                Ty::Int
            };
            let mut code = String::with_capacity(vals.len() * 6);
            for (idx, (operand, val)) in operands.iter().zip(&vals).enumerate() {
                if idx > 0 {
                    code.push_str(" + ");
                }
                if ty == Ty::Float {
                    let _ = write!(code, "{}", as_float_operand(val, operand));
                } else {
                    let _ = write!(code, "{}", val.operand());
                }
            }
            return Ok(Val::compound(code, ty));
        }
        Err(Skip::warn(
            "`+` on values that are not all strings or all numbers",
        ))
    }

    /// `"format" % value` (the only use of `%` on a string).
    fn modulo(&mut self, left: &Expr<'src, A>, right: &Expr<'src, A>) -> TResult<Val> {
        if let Expr::Str(format) = left {
            return match right {
                Expr::Tuple(items) => {
                    let scratch = ScratchArena::<512>::new();
                    let mut args = scratch.vec_with_capacity::<&Expr<'src, A>>(items.len());
                    args.extend(items.iter());
                    self.percent_format(format, &args)
                }
                other => self.percent_format(format, &[other]),
            };
        }
        let lhs = self.expr(left)?;
        let rhs = self.expr(right)?;
        if lhs.ty.is_number() && rhs.ty.is_number() {
            return Ok(Val::compound(
                format!("{} % {}", lhs.operand(), rhs.operand()),
                lhs.ty.clone(),
            ));
        }
        Err(Skip::warn(
            "`%` is translated only on a string literal or numbers",
        ))
    }

    fn percent_format(&mut self, format: &str, args: &[&Expr<'src, A>]) -> TResult<Val> {
        let scratch = ScratchArena::<1024>::new();
        let mut pieces = scratch.vec::<Piece<'_>>();
        let mut literal = String::new();
        let mut used = 0;
        let mut chars = format.chars();
        while let Some(ch) = chars.next() {
            if ch != '%' {
                literal.push(ch);
                continue;
            }
            match chars.next() {
                Some('%') => literal.push('%'),
                Some('s' | 'd' | 'i' | 'f' | 'r') => {
                    if !literal.is_empty() {
                        pieces.push(Piece::Lit(Cow::Owned(std::mem::take(&mut literal))));
                    }
                    let Some(arg) = args.get(used) else {
                        return Err(Skip::error("the % format has more fields than values"));
                    };
                    used += 1;
                    let value = self.expr(arg)?;
                    pieces.push(Piece::Arg(value));
                }
                _ => return Err(Skip::warn("this % format field is not translated")),
            }
        }
        if used != args.len() {
            return Err(Skip::error("the % format has fewer fields than values"));
        }
        if !literal.is_empty() {
            pieces.push(Piece::Lit(Cow::Owned(literal)));
        }
        Ok(format_pieces(pieces, scratch.allocator()))
    }

    pub(super) fn membership(
        &mut self,
        left: &Expr<'src, A>,
        right: &Expr<'src, A>,
        negate: bool,
    ) -> TResult<Val> {
        let item = self.expr(left)?;
        let container = self.expr(right)?;
        let needle = Self::str_code(&item, left)?;
        let code = match &container.ty {
            Ty::Str | Ty::String => format!("{}.contains({needle})", container.operand()),
            Ty::List(element) if element.is_text() || **element == Ty::Unknown => format!(
                "{}.iter().any(|item| item == {needle})",
                container.operand()
            ),
            _ => {
                return Err(Skip::warn(
                    "`in` is translated on a string or a list of strings",
                ));
            }
        };
        if negate {
            Ok(Val::new(format!("!{code}"), Ty::Bool))
        } else {
            Ok(Val::new(code, Ty::Bool))
        }
    }

    fn comparison(
        &mut self,
        left: &Expr<'src, A>,
        op: BinOp,
        right: &Expr<'src, A>,
    ) -> TResult<Val> {
        let lhs = self.expr(left)?;
        let rhs = self.expr(right)?;
        let comparable = (lhs.ty.is_text() && rhs.ty.is_text())
            || (lhs.ty.is_number() && rhs.ty.is_number())
            || (lhs.ty == Ty::Bool && rhs.ty == Ty::Bool);
        let ordered = op != BinOp::Eq && op != BinOp::Ne;
        if !comparable || (ordered && !lhs.ty.is_number() && !lhs.ty.is_text()) {
            return Err(Skip::warn("these values are not compared"));
        }
        let symbol = match op {
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            _ => ">=",
        };
        Ok(Val::compound(
            format!("{} {symbol} {}", lhs.operand(), rhs.operand()),
            Ty::Bool,
        ))
    }

    /// The code that passes `value` where a `&str` is wanted.
    fn str_code(value: &Val, source: &Expr<'_, A>) -> TResult<String> {
        match value.ty {
            Ty::Str => Ok(value.code.clone()),
            Ty::String | Ty::Unknown => Ok(format!("&{}", value.operand())),
            _ => Err(Skip::error(format!(
                "expected a string but found {}",
                py_repr(source)
            ))),
        }
    }

    /// An expression as a `&str` argument.
    pub(super) fn str_arg(&mut self, expr: &Expr<'src, A>) -> TResult<String> {
        let value = self.expr(expr)?;
        Self::str_code(&value, expr)
    }

    /// An expression as a float argument.
    fn float_arg(&mut self, expr: &Expr<'src, A>) -> TResult<String> {
        let value = self.expr(expr)?;
        let literal_negative = matches!(expr, Expr::Unary(UnOp::Neg, _));
        if literal_negative {
            return Err(Skip::error("a negative number of seconds cannot be waited"));
        }
        match value.ty {
            Ty::Float => Ok(value.code),
            Ty::Int if expr_is_literal(expr) => Ok(float_literal(&value.code)),
            Ty::Int => Ok(format!("{} as f64", value.operand())),
            _ => Err(Skip::error(format!(
                "expected a number but found {}",
                py_repr(expr)
            ))),
        }
    }

    /// An expression as an `f64` coordinate (allowing negative numbers, avoiding `f64 as f64`).
    pub(super) fn coord_float_arg(&mut self, expr: &Expr<'src, A>) -> TResult<String> {
        let value = self.expr(expr)?;
        match value.ty {
            Ty::Float => Ok(value.code),
            Ty::Int if expr_is_literal(expr) => Ok(float_literal(&value.code)),
            Ty::Int if matches!(expr, Expr::Unary(UnOp::Neg, inner) if expr_is_literal(inner)) => {
                if let Some(rest) = value.code.strip_prefix('-') {
                    Ok(format!("-{}", float_literal(rest)))
                } else {
                    Ok(format!("{} as f64", value.operand()))
                }
            }
            Ty::Int => Ok(format!("{} as f64", value.operand())),
            _ => Err(Skip::error(format!(
                "expected a number but found {}",
                py_repr(expr)
            ))),
        }
    }

    /// Formats `items` as a borrowed `&[a, b, ...]` string slice literal.
    fn str_slice_from_exprs(&mut self, items: &[Expr<'src, A>]) -> TResult<String> {
        let mut out = String::with_capacity(items.len() * 10 + 4);
        out.push_str("&[");
        for (idx, item) in items.iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            out.push_str(&self.str_arg(item)?);
        }
        out.push(']');
        Ok(out)
    }

    /// An expression as an argument of the given kind.
    pub(super) fn argument(&mut self, kind: K, expr: &Expr<'src, A>) -> TResult<String> {
        match kind {
            K::Str => self.str_arg(expr),
            K::Int => {
                let value = self.expr(expr)?;
                match value.ty {
                    Ty::Int => Ok(value.code),
                    // Python's `select_option_by_index(sel, "2")` reads the text
                    // as a number.
                    Ty::Str | Ty::String => Ok(format!(
                        "{}.parse().expect(\"a whole number\")",
                        value.operand()
                    )),
                    _ => Err(Skip::error(format!(
                        "expected a whole number but found {}",
                        py_repr(expr)
                    ))),
                }
            }
            K::Float => self.float_arg(expr),
            K::DurationSecs => {
                let secs = self.argument(K::Int, expr)?;
                Ok(format!("std::time::Duration::from_secs({secs})"))
            }
            K::DurationFloat => {
                let secs = self.float_arg(expr)?;
                Ok(format!("std::time::Duration::from_secs_f64({secs})"))
            }
            K::Bool => {
                let value = self.expr(expr)?;
                Ok(self.truthy(value)?.code)
            }
            K::Frame | K::Window => {
                let value = self.expr(expr)?;
                match value.ty {
                    Ty::Int => Ok(value.code),
                    _ => Self::str_code(&value, expr),
                }
            }
            K::Strs => {
                if let Expr::List(list) | Expr::Tuple(list) = expr {
                    self.str_slice_from_exprs(list)
                } else {
                    let item = self.str_arg(expr)?;
                    Ok(format!("&[{item}]"))
                }
            }
            K::By => Err(Skip::warn("not an argument")),
        }
    }

    /// The arguments for the slice parameter of `assert_elements`.
    fn rest_argument(&mut self, items: &[&Expr<'src, A>]) -> TResult<String> {
        if items.is_empty() {
            return Err(Skip::error("no selectors are given"));
        }
        if let [Expr::List(list) | Expr::Tuple(list)] = items {
            return self.str_slice_from_exprs(list);
        }
        if let [single] = items {
            let value = self.expr(single)?;
            if let Ty::List(element) = &value.ty
                && element.is_text()
            {
                return Ok(format!(
                    "&{}.iter().map(String::as_str).collect::<Vec<_>>()",
                    value.operand()
                ));
            }
            return Ok(format!("&[{}]", Self::str_code(&value, single)?));
        }
        let mut out = String::with_capacity(items.len() * 10 + 4);
        out.push_str("&[");
        for (idx, item) in items.iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            out.push_str(&self.str_arg(item)?);
        }
        out.push(']');
        Ok(out)
    }

    /// Python's `by=`: only the CSS strategy has an equal.
    fn check_by(by: &Expr<'_, A>) -> TResult<()> {
        let css = match by {
            Expr::Str(text) => text == "css selector",
            other => other.dotted_eq(&["By", "CSS_SELECTOR"]),
        };
        if css {
            Ok(())
        } else {
            Err(Skip::error(format!(
                "by={} needs manual migration: BaseCase reads a selector that starts with '/' or '(' as XPath",
                py_repr(by)
            )))
        }
    }

    fn collect_rust_arguments<BA: Allocator>(
        &mut self,
        params: &[P],
        bound: &Bound<'_, 'src, A, BA>,
        mut emit_arg: impl FnMut(Cow<'_, str>),
    ) -> TResult<String> {
        let mut chain = String::new();
        for (param, given) in params.iter().zip(&bound.slots) {
            match param.fill {
                Fill::Omit => {
                    if given.is_some() {
                        return Err(Skip::error(if param.name == "timeout" {
                            "a timeout needs manual migration: the assertion waits for the \
                                 default timeout (set_timeout)"
                                .to_owned()
                        } else {
                            format!("the '{}' argument needs manual migration", param.name)
                        }));
                    }
                }
                Fill::Drop => {
                    if let Some(value) = given {
                        if param.kind == K::By {
                            Self::check_by(value)?;
                        } else if param.name == "timeout" {
                            self.notes.push(
                                "the 'timeout' argument is dropped: the Rust call waits for the \
                                     default timeout"
                                    .to_owned(),
                            );
                        } else {
                            self.notes.push(format!(
                                "the '{}' argument is dropped: not needed in Rust",
                                param.name
                            ));
                        }
                    }
                }
                Fill::Chain(template) => {
                    if let Some(value) = given {
                        let code = self.argument(param.kind, value)?;
                        chain.push_str(&template.replace("{}", &code));
                    }
                }
                Fill::Required => {
                    let Some(value) = given else {
                        return Err(Skip::error(format!(
                            "the '{}' argument is missing",
                            param.name
                        )));
                    };
                    emit_arg(Cow::Owned(self.argument(param.kind, value)?));
                }
                Fill::Default(default) => match given {
                    Some(value) => emit_arg(Cow::Owned(self.argument(param.kind, value)?)),
                    None => emit_arg(Cow::Borrowed(default)),
                },
                Fill::Rest => emit_arg(Cow::Owned(self.rest_argument(&bound.rest)?)),
            }
        }
        Ok(chain)
    }

    /// The Rust arguments of a call, written comma-separated into `out`, returning
    /// any chained builder methods.
    pub(super) fn write_rust_arguments<BA: Allocator>(
        &mut self,
        params: &[P],
        bound: &Bound<'_, 'src, A, BA>,
        out: &mut String,
    ) -> TResult<String> {
        let mut first = true;
        self.collect_rust_arguments(params, bound, |arg| {
            if !first {
                out.push_str(", ");
            }
            first = false;
            out.push_str(&arg);
        })
    }

    /// The Rust arguments of a call into `alloc`, in the order of its Python parameters.
    pub(super) fn rust_arguments_in<BA: Allocator, RA: Allocator + Copy>(
        &mut self,
        params: &[P],
        bound: &Bound<'_, 'src, A, BA>,
        alloc: RA,
    ) -> TResult<Vec<String, RA>> {
        let mut out = Vec::with_capacity_in(params.len(), alloc);
        self.collect_rust_arguments(params, bound, |arg| out.push(arg.into_owned()))?;
        Ok(out)
    }

    /// `self.method`, `self.cdp.method`, or `self.driver.quit`: the method name.
    pub(super) fn receiver_method(&self, func: &Expr<'src, A>) -> Option<&'src str> {
        let Expr::Attr(base, method) = func else {
            return None;
        };
        match &**base {
            Expr::Name(name) if self.receivers.contains(*name) => Some(*method),
            Expr::Attr(inner, sub) if *sub == "cdp" || (*sub == "driver" && *method == "quit") => {
                matches!(&**inner, Expr::Name(name) if self.receivers.contains(*name))
                    .then_some(*method)
            }
            _ => None,
        }
    }

    /// Any call: a browser method, a builtin or a method of a value.
    pub(super) fn render_any(
        &mut self,
        func: &Expr<'src, A>,
        args: &[Arg<'src, A>],
    ) -> TResult<Rendered> {
        if let Some(method) = self.receiver_method(func) {
            return self.render_call(method, args);
        }
        if let Some(result) = self.try_selenium_call(func, args) {
            return result;
        }
        match func {
            Expr::Name(name) => self.builtin(name, args),
            Expr::Attr(base, method) => self.value_method(base, method, args),
            _ => Err(Skip::warn("this call is not translated")),
        }
    }
}

mod special_calls;
pub(super) use special_calls::map_color_scheme_variant;
use special_calls::{collect_add, expr_is_literal, is_colorama};

#[cfg(test)]
mod tests;

//! Expressions: Python values and calls as Rust code.
//!
//! A call whose Rust equal awaits and is used as a value is written to a
//! `let` first (`let selected = sb.is_selected("#a").await?;`), so no await
//! sits inside the arguments of another call.

use super::ast::{Arg, BinOp, Expr, FPart, UnOp};
use super::table::{Call, Fill, Flow, K, P, Ret, TABLE};

/// The Python method `name` (or an alias of it) and its Rust call.
fn lookup(name: &str) -> Option<&'static Call> {
    TABLE
        .iter()
        .chain(super::generated::GENERATED.iter())
        .find(|entry| entry.py.contains(&name))
}
use super::tr::{
    Bound, Rendered, Skip, TResult, Tr, Ty, Val, bind, compare_operand, one_line, py_repr, quote,
};

/// A piece of a string that is built from parts.
pub(super) enum Piece {
    /// Literal text.
    Lit(String),
    /// A value written with `{}`.
    Arg(Val),
}

/// The `format!` template and arguments of `pieces`, or the literal text when
/// there are no arguments.
fn template_of(pieces: Vec<Piece>) -> (String, Vec<String>, String) {
    let mut template = String::new();
    let mut plain = String::new();
    let mut args = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Lit(text) => {
                plain.push_str(&text);
                template.push_str(&text.replace('{', "{{").replace('}', "}}"));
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
pub(super) fn format_pieces(pieces: Vec<Piece>) -> Val {
    let (template, args, plain) = template_of(pieces);
    if args.is_empty() {
        return Val::new(quote(&plain), Ty::Str);
    }
    Val::new(
        format!("format!({}, {})", quote(&template), args.join(", ")),
        Ty::String,
    )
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

impl Tr<'_> {
    /// The expression as Rust code; an awaiting call is first written to a
    /// `let`.
    pub(super) fn expr(&mut self, expr: &Expr) -> TResult<Val> {
        self.value(expr, CallHoist::HoistToLet)
    }

    /// The expression as Rust code. With [`CallHoist::KeepInline`], an awaiting call
    /// stays in the expression (for the right side of a `let`).
    pub(super) fn value(&mut self, expr: &Expr, hoist: CallHoist) -> TResult<Val> {
        match expr {
            Expr::Str(text) => Ok(Val::new(quote(text), Ty::Str)),
            Expr::FStr(parts) => self.fstring(parts),
            Expr::Num { text, float } => Ok(number(text, *float)),
            Expr::Bool(value) => Ok(Val::new(value.to_string(), Ty::Bool)),
            Expr::None => Ok(Val::new("None", Ty::Unit)),
            Expr::Name(name) => self.name(name),
            Expr::List(items) | Expr::Tuple(items) => self.list(items),
            Expr::Dict(_) => Err(Skip::warn("a dict is not translated")),
            Expr::Attr(base, attr) => self.attribute(base, attr),
            Expr::Call(func, args) => {
                let rendered = self.render_any(func, args)?;
                let hint = match &**func {
                    Expr::Attr(_, method) => hint_for(method).to_owned(),
                    _ => "value".to_owned(),
                };
                self.rendered_value(rendered, &hint, hoist)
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
    pub(super) fn may_await(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Call(func, args) => {
                self.receiver_method(func).is_some()
                    || matches!(&**func, Expr::Attr(base, _) if self.may_await(base))
                    || args.iter().any(|arg| match arg {
                        Arg::Pos(value) | Arg::Kw(_, value) => self.may_await(value),
                        Arg::Spread(_) => false,
                    })
            }
            Expr::Attr(base, _) => self.may_await(base),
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

    fn fstring(&mut self, parts: &[FPart]) -> TResult<Val> {
        let mut pieces = Vec::new();
        for part in parts {
            match part {
                FPart::Lit(text) => pieces.push(Piece::Lit(text.clone())),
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
        Ok(format_pieces(pieces))
    }

    fn list(&mut self, items: &[Expr]) -> TResult<Val> {
        if items.is_empty() {
            return Ok(Val::new("Vec::new()", Ty::List(Box::new(Ty::Unknown))));
        }
        let mut vals = Vec::new();
        for item in items {
            vals.push(self.expr(item)?);
        }
        if vals.iter().all(|value| value.ty.is_text()) {
            let mut codes = Vec::new();
            for (item, value) in items.iter().zip(&vals) {
                codes.push(match value.ty {
                    Ty::String => format!("&{}", value.operand()),
                    _ => value.code.clone(),
                });
                let _ = item;
            }
            return Ok(Val::new(
                format!("[{}].map(String::from).to_vec()", codes.join(", ")),
                Ty::List(Box::new(Ty::Str)),
            ));
        }
        for number in [Ty::Int, Ty::Float, Ty::Bool] {
            if vals.iter().all(|value| value.ty == number) {
                let codes: Vec<String> = vals.iter().map(|value| value.code.clone()).collect();
                return Ok(Val::new(
                    format!("vec![{}]", codes.join(", ")),
                    Ty::List(Box::new(number)),
                ));
            }
        }
        Err(Skip::warn("a list of mixed values is not translated"))
    }

    fn attribute(&mut self, base: &Expr, attr: &str) -> TResult<Val> {
        if let Expr::Name(name) = base {
            if name == "Fore" || name == "Style" || name == "colorama" {
                return Ok(Val::new("\"\"", Ty::Str));
            }
            if (name == "p" || name == "playwright")
                && (attr == "chromium" || attr == "firefox" || attr == "webkit")
            {
                return Ok(Val::new("page.browser()", Ty::Locator));
            }
            if name == "browser" && attr == "contexts" {
                return Ok(Val::new(
                    "vec![page.context()]",
                    Ty::List(Box::new(Ty::Locator)),
                ));
            }
        }
        if let Expr::Attr(_inner, inner_attr) = base
            && (inner_attr == "Fore" || inner_attr == "Style")
        {
            return Ok(Val::new("\"\"", Ty::Str));
        }
        if let Expr::Name(name) = base
            && self.receivers.contains(name)
        {
            if attr == "driver" {
                return Ok(Val::new("page", Ty::Locator));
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

    fn index(&mut self, base: &Expr, index: &Expr) -> TResult<Val> {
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
    pub(super) fn condition(&mut self, expr: &Expr) -> TResult<Val> {
        let value = self.expr(expr)?;
        self.truthy(value)
    }

    fn unary(&mut self, op: UnOp, operand: &Expr) -> TResult<Val> {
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

    fn if_exp(&mut self, test: &Expr, then: &Expr, orelse: &Expr) -> TResult<Val> {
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

    fn binary(&mut self, expr: &Expr) -> TResult<Val> {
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
                let code = match op {
                    BinOp::Sub => format!("{} - {}", lhs.operand(), rhs.operand()),
                    BinOp::Mul => format!("{} * {}", lhs.operand(), rhs.operand()),
                    BinOp::Div => {
                        return Ok(Val::compound(
                            format!("{} as f64 / {} as f64", lhs.operand(), rhs.operand()),
                            Ty::Float,
                        ));
                    }
                    _ => format!("{} / {}", lhs.operand(), rhs.operand()),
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

    fn add(&mut self, expr: &Expr) -> TResult<Val> {
        let mut operands = Vec::new();
        collect_add(expr, &mut operands);
        if operands.iter().any(|op| !is_colorama(op)) {
            operands.retain(|op| !is_colorama(op));
        }
        let mut vals = Vec::new();
        for operand in &operands {
            vals.push(self.expr(operand)?);
        }
        if vals.iter().all(|value| value.ty.is_text()) {
            let mut pieces = Vec::new();
            for (operand, value) in operands.iter().zip(vals) {
                match operand {
                    Expr::Str(text) => pieces.push(Piece::Lit(text.clone())),
                    _ => pieces.push(Piece::Arg(value)),
                }
            }
            return Ok(format_pieces(pieces));
        }
        if vals.iter().all(|value| value.ty.is_number()) {
            let ty = if vals.iter().any(|value| value.ty == Ty::Float) {
                Ty::Float
            } else {
                Ty::Int
            };
            let code: Vec<String> = vals.iter().map(Val::operand).collect();
            return Ok(Val::compound(code.join(" + "), ty));
        }
        Err(Skip::warn(
            "`+` on values that are not all strings or all numbers",
        ))
    }

    /// `"format" % value` (the only use of `%` on a string).
    fn modulo(&mut self, left: &Expr, right: &Expr) -> TResult<Val> {
        if let Expr::Str(format) = left {
            let args: Vec<&Expr> = match right {
                Expr::Tuple(items) => items.iter().collect(),
                other => vec![other],
            };
            return self.percent_format(format, &args);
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

    fn percent_format(&mut self, format: &str, args: &[&Expr]) -> TResult<Val> {
        let mut pieces = Vec::new();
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
                        pieces.push(Piece::Lit(std::mem::take(&mut literal)));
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
            pieces.push(Piece::Lit(literal));
        }
        Ok(format_pieces(pieces))
    }

    pub(super) fn membership(&mut self, left: &Expr, right: &Expr, negate: bool) -> TResult<Val> {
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

    fn comparison(&mut self, left: &Expr, op: BinOp, right: &Expr) -> TResult<Val> {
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
    fn str_code(value: &Val, source: &Expr) -> TResult<String> {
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
    pub(super) fn str_arg(&mut self, expr: &Expr) -> TResult<String> {
        let value = self.expr(expr)?;
        Self::str_code(&value, expr)
    }

    /// An expression as a float argument.
    fn float_arg(&mut self, expr: &Expr) -> TResult<String> {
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

    /// An expression as an argument of the given kind.
    pub(super) fn argument(&mut self, kind: K, expr: &Expr) -> TResult<String> {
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
                    let mut codes = Vec::new();
                    for item in list {
                        codes.push(self.str_arg(item)?);
                    }
                    Ok(format!("&[{}]", codes.join(", ")))
                } else {
                    let item = self.str_arg(expr)?;
                    Ok(format!("&[{item}]"))
                }
            }
            K::By => Err(Skip::warn("not an argument")),
        }
    }

    /// The arguments for the slice parameter of `assert_elements`.
    fn rest_argument(&mut self, items: &[&Expr]) -> TResult<String> {
        if items.is_empty() {
            return Err(Skip::error("no selectors are given"));
        }
        if let [Expr::List(list) | Expr::Tuple(list)] = items {
            let mut codes = Vec::new();
            for item in list {
                codes.push(self.str_arg(item)?);
            }
            return Ok(format!("&[{}]", codes.join(", ")));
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
        let mut codes = Vec::new();
        for item in items {
            codes.push(self.str_arg(item)?);
        }
        Ok(format!("&[{}]", codes.join(", ")))
    }

    /// Python's `by=`: only the CSS strategy has an equal.
    fn check_by(by: &Expr) -> TResult<()> {
        let css = match by {
            Expr::Str(text) => text == "css selector",
            other => other
                .dotted()
                .is_some_and(|path| path == ["By", "CSS_SELECTOR"]),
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

    /// The Rust arguments of a call, in the order of its Python parameters.
    pub(super) fn rust_arguments(
        &mut self,
        params: &[P],
        bound: &Bound<'_>,
    ) -> TResult<Vec<String>> {
        Ok(self.rust_arguments_chained(params, bound)?.0)
    }

    /// The Rust arguments of a call, and the methods to chain after the call
    /// when it returns a call builder.
    pub(super) fn rust_arguments_chained(
        &mut self,
        params: &[P],
        bound: &Bound<'_>,
    ) -> TResult<(Vec<String>, String)> {
        let mut out = Vec::new();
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
                        } else {
                            self.notes.push(format!(
                                "the '{}' argument is dropped: the Rust call waits for the \
                                     default timeout",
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
                    out.push(self.argument(param.kind, value)?);
                }
                Fill::Default(default) => match given {
                    Some(value) => out.push(self.argument(param.kind, value)?),
                    None => out.push(default.to_owned()),
                },
                Fill::Rest => out.push(self.rest_argument(&bound.rest)?),
            }
        }
        Ok((out, chain))
    }

    /// `self.method` or `self.cdp.method`: the method name.
    pub(super) fn receiver_method(&self, func: &Expr) -> Option<String> {
        let Expr::Attr(base, method) = func else {
            return None;
        };
        match &**base {
            Expr::Name(name) if self.receivers.contains(name) => Some(method.clone()),
            Expr::Attr(inner, cdp) if cdp == "cdp" => {
                matches!(&**inner, Expr::Name(name) if self.receivers.contains(name))
                    .then(|| method.clone())
            }
            _ => None,
        }
    }

    /// Any call: a browser method, a builtin or a method of a value.
    pub(super) fn render_any(&mut self, func: &Expr, args: &[Arg]) -> TResult<Rendered> {
        if let Some(method) = self.receiver_method(func) {
            return self.render_call(&method, args);
        }
        match func {
            Expr::Name(name) => self.builtin(name, args),
            Expr::Attr(base, method) => self.value_method(base, method, args),
            _ => Err(Skip::warn("this call is not translated")),
        }
    }

    /// A call of a browser method.
    pub(super) fn render_call(&mut self, method: &str, args: &[Arg]) -> TResult<Rendered> {
        if self.cdp {
            return self.call_cdp(method, args);
        }
        if let Some(rendered) = self.render_special_call(method, args)? {
            return Ok(rendered);
        }
        let Some(call) = lookup(method) else {
            return Err(Skip::warn(format!(
                "SeleniumBase method '{method}' needs manual migration"
            )));
        };
        self.table_call(call, args)
    }

    fn render_special_call(&mut self, method: &str, args: &[Arg]) -> TResult<Option<Rendered>> {
        if let Some(&(_, code, ret)) = SPECIAL_NO_ARG_CALLS
            .iter()
            .find(|&&(py, _, _)| py == method)
        {
            return Ok(Some(Rendered::awaiting(code, ret.into_ty())));
        }
        if let Some(&(_, rust)) = SPECIAL_SELECTOR_CALLS.iter().find(|&&(py, _)| py == method) {
            let selector = self.one_selector(method, args)?;
            return Ok(Some(Rendered::awaiting(
                format!("sb.{rust}({selector}).await?"),
                Ty::Unit,
            )));
        }
        if UC_OPEN_METHODS.contains(&method) {
            let url = match args.first() {
                Some(Arg::Pos(url_expr)) => self.str_arg(url_expr)?,
                _ => return Err(Skip::error("the URL argument is missing")),
            };
            return Ok(Some(Rendered::awaiting(
                format!("sb.{method}({url}).await?"),
                Ty::Unit,
            )));
        }
        if let Some(&(_, default)) = SPECIAL_OPT_STR_CALLS.iter().find(|&&(py, _)| py == method) {
            let arg = self.optional_str_arg(args.first(), default)?;
            return Ok(Some(Rendered::awaiting(
                format!("sb.{method}({arg}).await?"),
                Ty::Unit,
            )));
        }
        let rendered = match method {
            "assert_equal" | "assert_not_equal" => self.assert_equal(method, args)?,
            "assert_in" | "assert_not_in" => self.assert_in(method, args)?,
            "highlight_elements" => self.highlight_elements(args)?,
            "uc_gui_press_keys" => self.render_press_keys(args)?,
            "human_type" | "uc_type" => {
                let selector = self.one_selector(method, args)?;
                let text = self.optional_str_arg(args.get(1), "\"\"")?;
                Rendered::awaiting(
                    format!("sb.human_type({selector}, {text}).await?"),
                    Ty::Unit,
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(rendered))
    }

    fn optional_str_arg(&mut self, arg: Option<&Arg>, default: &str) -> TResult<String> {
        match arg {
            Some(Arg::Pos(expr)) => self.str_arg(expr),
            _ => Ok(default.to_owned()),
        }
    }

    fn render_press_keys(&mut self, args: &[Arg]) -> TResult<Rendered> {
        let mut pos = Vec::new();
        for arg in args {
            match arg {
                Arg::Pos(value) => pos.push(value),
                _ => {
                    return Err(Skip::error(
                        "uc_gui_press_keys takes positional key strings",
                    ));
                }
            }
        }
        let keys = self.rest_argument(&pos)?;
        Ok(Rendered::plain(
            format!("sb.uc_gui_press_keys({keys})?"),
            Ty::Unit,
        ))
    }

    /// Renders a `BaseCase` call matched in `table::TABLE` or `generated::GENERATED`.
    fn table_call(&mut self, call: &Call, args: &[Arg]) -> TResult<Rendered> {
        let bound = bind(call.params, args)?;
        let (rust_args, chain) = self.rust_arguments_chained(call.params, &bound)?;
        let rust_args = rust_args.join(", ");
        let name = call.rust;
        let (mut code, awaits) = match call.flow {
            Flow::Await => (format!("sb.{name}({rust_args}){chain}.await?"), true),
            Flow::AwaitInfallible => (format!("sb.{name}({rust_args}){chain}.await"), true),
            Flow::Try => (format!("sb.{name}({rust_args}){chain}?"), false),
        };
        let ty = match call.ret {
            Ret::Unit => Ty::Unit,
            Ret::Str => Ty::String,
            Ret::OptStr => {
                code.push_str(".unwrap_or_default()");
                Ty::String
            }
            Ret::Bool => Ty::Bool,
            Ret::ListStr => Ty::List(Box::new(Ty::Str)),
            Ret::Alert => Ty::Alert,
            Ret::Other => Ty::Unknown,
        };
        Ok(Rendered { code, ty, awaits })
    }

    /// The two positional arguments of `assert_equal(first, second)`.
    pub(super) fn two_values<'e>(args: &'e [Arg], name: &str) -> TResult<(&'e Expr, &'e Expr)> {
        let mut positional = Vec::new();
        for arg in args {
            match arg {
                Arg::Pos(value) => positional.push(value),
                _ => {
                    return Err(Skip::error(format!(
                        "{name} takes two values, written positionally"
                    )));
                }
            }
        }
        match positional.as_slice() {
            [first, second] => Ok((first, second)),
            _ => Err(Skip::error(format!("{name} takes two values"))),
        }
    }

    fn assert_equal(&mut self, method: &str, args: &[Arg]) -> TResult<Rendered> {
        let (first, second) = Self::two_values(args, method)?;
        let lhs = self.expr(first)?;
        let rhs = self.expr(second)?;
        if lhs.ty.is_text() != rhs.ty.is_text() {
            return Err(Skip::error(format!(
                "{method} compares a string with a value that is not one"
            )));
        }
        let (lhs_code, rhs_code) = (compare_operand(&lhs)?, compare_operand(&rhs)?);
        if method == "assert_not_equal" {
            return Ok(Rendered::plain(
                format!("sb.assert_true({lhs_code} != {rhs_code})?"),
                Ty::Unit,
            ));
        }
        Ok(Rendered::plain(
            format!("sb.assert_equal({lhs_code}, {rhs_code})?"),
            Ty::Unit,
        ))
    }

    fn assert_in(&mut self, method: &str, args: &[Arg]) -> TResult<Rendered> {
        let (first, second) = Self::two_values(args, method)?;
        let item = self.expr(first)?;
        let container = self.expr(second)?;
        // `assert_in(item, &container)`: a substring of a string, or an
        // element of a list of strings, which holds `String`s.
        let item_code = match (&container.ty, &item.ty) {
            (Ty::Str | Ty::String, Ty::Str | Ty::String) => Self::str_code(&item, first)?,
            (Ty::List(element), Ty::Str) if element.is_text() => {
                format!("{}.to_owned()", item.operand())
            }
            (Ty::List(element), Ty::String) if element.is_text() => {
                format!("{}.clone()", item.operand())
            }
            _ => {
                return Err(Skip::warn(format!(
                    "{method} is translated on a string or a list of strings"
                )));
            }
        };
        Ok(Rendered::plain(
            format!(
                "sb.{method}({item_code}, {})?",
                if container.ty == Ty::Str {
                    container.code.clone()
                } else {
                    format!("&{}", container.operand())
                }
            ),
            Ty::Unit,
        ))
    }

    fn highlight_elements(&mut self, args: &[Arg]) -> TResult<Rendered> {
        let mut selector = None;
        let mut chain = String::new();
        for arg in args {
            match arg {
                Arg::Pos(value) if selector.is_none() => selector = Some(self.str_arg(value)?),
                Arg::Kw(name, value) if name == "loops" || name == "limit" => {
                    let count = self.argument(K::Int, value)?;
                    chain.push_str(&format!(".{name}({count})"));
                }
                Arg::Kw(name, value) if name == "by" => Self::check_by(value)?,
                _ => {
                    return Err(Skip::error(
                        "highlight_elements is translated with a selector, loops and limit",
                    ));
                }
            }
        }
        let Some(selector) = selector else {
            return Err(Skip::error("the 'selector' argument is missing"));
        };
        Ok(Rendered::awaiting(
            format!("sb.highlight_elements({selector}){chain}.await?"),
            Ty::Unit,
        ))
    }

    /// A call of a name: `print`, `len`, `str`.
    fn builtin(&mut self, name: &str, args: &[Arg]) -> TResult<Rendered> {
        let values = positional_args(args, &format!("`{name}`"))?;
        let Some(&(_, _, kind)) = BUILTIN_SPECS.iter().find(|&&(spec_name, arity, _)| {
            spec_name == name && arity.is_none_or(|n| n == values.len())
        }) else {
            return Err(Skip::warn(format!(
                "the call of `{name}` is not translated"
            )));
        };
        match kind {
            BuiltinKind::Print => self.builtin_print(&values),
            BuiltinKind::Len => self.builtin_len(&values),
            BuiltinKind::Str => self.builtin_str(&values),
        }
    }

    fn builtin_print(&mut self, values: &[&Expr]) -> TResult<Rendered> {
        let mut pieces = Vec::new();
        for (index, value) in values.iter().enumerate() {
            if is_colorama(value) {
                continue;
            }
            if index > 0 && !pieces.is_empty() {
                pieces.push(Piece::Lit(" ".to_owned()));
            }
            self.push_print_arg(value, &mut pieces)?;
        }
        let (template, args, _) = template_of(pieces);
        let code = if args.is_empty() && template.is_empty() {
            "println!()".to_owned()
        } else if args.is_empty() {
            format!("println!({})", quote(&template))
        } else {
            format!("println!({}, {})", quote(&template), args.join(", "))
        };
        Ok(Rendered::plain(code, Ty::Unit))
    }

    fn push_print_arg(&mut self, value: &Expr, pieces: &mut Vec<Piece>) -> TResult<()> {
        match value {
            Expr::Str(text) => pieces.push(Piece::Lit(text.clone())),
            Expr::FStr(parts) => {
                for part in parts {
                    match part {
                        FPart::Lit(text) => pieces.push(Piece::Lit(text.clone())),
                        FPart::Expr(inner) if is_colorama(inner) => {}
                        FPart::Expr(inner) => {
                            let val = self.expr(inner)?;
                            pieces.push(Piece::Arg(val));
                        }
                    }
                }
            }
            other => {
                let val = self.expr(other)?;
                pieces.push(Piece::Arg(val));
            }
        }
        Ok(())
    }

    fn builtin_len(&mut self, values: &[&Expr]) -> TResult<Rendered> {
        let [value] = values else {
            return Err(Skip::warn("the call of `len` is not translated"));
        };
        let value = self.expr(value)?;
        match value.ty {
            Ty::Str | Ty::String | Ty::List(_) => Ok(Rendered::plain(
                format!("{}.len()", value.operand()),
                Ty::Int,
            )),
            _ => Err(Skip::warn("len() is translated on a string or a list")),
        }
    }

    fn builtin_str(&mut self, values: &[&Expr]) -> TResult<Rendered> {
        let [value] = values else {
            return Err(Skip::warn("the call of `str` is not translated"));
        };
        let value = self.expr(value)?;
        Ok(Rendered::plain(
            format!("{}.to_string()", value.operand()),
            Ty::String,
        ))
    }

    /// `time.sleep(n)` and the methods of strings and locators.
    fn value_method(&mut self, base: &Expr, method: &str, args: &[Arg]) -> TResult<Rendered> {
        if matches!(base, Expr::Name(name) if name == "time") && method == "sleep" {
            let call = lookup("sleep").ok_or_else(|| Skip::warn("sleep is not translated"))?;
            return self.table_call(call, args);
        }
        if matches!(base, Expr::Name(name) if self.var(name).is_none()) {
            return Err(Skip::warn(format!(
                "`{}.{method}()` is not translated",
                py_repr(base)
            )));
        }

        let value = self.expr(base)?;
        if value.ty == Ty::Locator && matches!(method, "flash" | "highlight") {
            return Ok(Rendered::awaiting(
                format!("{}.flash().await?", value.operand()),
                Ty::Unit,
            ));
        }

        let positional = positional_args(args, &format!("`.{method}()`"))?;
        if value.ty == Ty::Locator {
            return self.locator_method(&value, method, &positional);
        }
        if value.ty.is_text() {
            return self.str_value_method(&value, method, &positional);
        }
        self.collection_value_method(base, &value, method, &positional)
    }

    fn str_value_method(
        &mut self,
        value: &Val,
        method: &str,
        positional: &[&Expr],
    ) -> TResult<Rendered> {
        let text = value.operand();
        let Some(spec) = STR_METHODS
            .iter()
            .find(|spec| spec.py == method && spec.shape.arity() == positional.len())
        else {
            return Err(Skip::warn(format!(
                "the string method `.{method}()` is not translated"
            )));
        };
        let code = match (spec.shape, positional) {
            (StrMethodShape::Nullary(suffix), []) => format!("{text}{suffix}"),
            (StrMethodShape::Unary { prefix, suffix }, [arg0]) => {
                let arg0 = self.str_arg(arg0)?;
                format!("{text}{prefix}{arg0}{suffix}")
            }
            (
                StrMethodShape::Binary {
                    prefix,
                    mid,
                    suffix,
                },
                [arg0, arg1],
            ) => {
                let (arg0, arg1) = (self.str_arg(arg0)?, self.str_arg(arg1)?);
                format!("{text}{prefix}{arg0}{mid}{arg1}{suffix}")
            }
            _ => {
                return Err(Skip::warn(format!(
                    "the string method `.{method}()` is not translated"
                )));
            }
        };
        Ok(Rendered::plain(code, spec.ret.into_ty()))
    }

    fn collection_value_method(
        &mut self,
        base: &Expr,
        value: &Val,
        method: &str,
        positional: &[&Expr],
    ) -> TResult<Rendered> {
        let Some(&(_, arity, rust, returns_unknown)) = COLLECTION_METHODS
            .iter()
            .find(|&&(py, arity, _, _)| py == method && arity.matches(positional))
        else {
            return Err(Skip::warn(format!(
                "`{}.{method}()` is not translated",
                py_repr(base)
            )));
        };
        let code = match (arity, positional) {
            (CollectionArity::Zero, []) => format!("{}.{}()", value.operand(), rust),
            (CollectionArity::One, [arg]) => {
                let arg_val = self.expr(arg)?;
                format!("{}.{}({})", value.operand(), rust, arg_val.code)
            }
            _ => {
                return Err(Skip::warn(format!(
                    "`{}.{method}()` is not translated",
                    py_repr(base)
                )));
            }
        };
        Ok(Rendered::plain(
            code,
            if returns_unknown {
                Ty::Unknown
            } else {
                Ty::Unit
            },
        ))
    }

    /// The selector of `find_element(selector)`.
    pub(super) fn one_selector(&mut self, method: &str, args: &[Arg]) -> TResult<String> {
        match args {
            [Arg::Pos(selector)] | [Arg::Pos(selector), Arg::Kw(..)] => self.str_arg(selector),
            _ => Err(Skip::error(format!("{method} takes one selector"))),
        }
    }

    /// A method of a `Locator` held in a variable.
    fn locator_method(&mut self, locator: &Val, method: &str, args: &[&Expr]) -> TResult<Rendered> {
        let base = locator.operand();
        let none = |code: String| Ok(Rendered::awaiting(code, Ty::Unit));
        match (method, args) {
            ("click", []) => none(format!("{base}.click().await?")),
            ("hover", []) => none(format!("{base}.hover().await?")),
            ("double_click", []) => none(format!("{base}.double_click().await?")),
            ("clear", []) => none(format!("{base}.clear().await?")),
            ("flash" | "highlight", _) => none(format!("{base}.flash().await?")),
            ("type" | "type_text" | "fill", [text]) => {
                let text = self.str_arg(text)?;
                none(format!("{base}.type_text({text}).await?"))
            }
            ("send_keys" | "add_text", [text]) => {
                let text = self.str_arg(text)?;
                none(format!("{base}.send_keys({text}).await?"))
            }
            ("get_text" | "text", []) => Ok(Rendered::awaiting(
                format!("{base}.text().await?"),
                Ty::String,
            )),
            ("find_element" | "query_selector" | "querySelector" | "select", [selector]) => {
                let selector = self.str_arg(selector)?;
                Ok(Rendered::plain(
                    format!("{base}.locator({selector})"),
                    Ty::Locator,
                ))
            }
            (
                "find_elements" | "query_selector_all" | "querySelectorAll" | "select_all",
                [selector],
            ) => {
                let selector = self.str_arg(selector)?;
                Ok(Rendered::awaiting(
                    format!("{base}.locator({selector}).all_waiting().await?"),
                    Ty::List(Box::new(Ty::Locator)),
                ))
            }
            _ => Err(Skip::warn(format!(
                "the element method `.{method}()` is not translated"
            ))),
        }
    }
}

#[derive(Clone, Copy)]
enum ValueRet {
    Unit,
    String,
    Unknown,
}

impl ValueRet {
    fn into_ty(self) -> Ty {
        match self {
            Self::Unit => Ty::Unit,
            Self::String => Ty::String,
            Self::Unknown => Ty::Unknown,
        }
    }
}

const SPECIAL_NO_ARG_CALLS: &[(&str, &str, ValueRet)] = &[
    ("reconnect", "sb.reconnect().await?", ValueRet::Unit),
    (
        "get_endpoint_url",
        "sb.devtools_endpoint().await?",
        ValueRet::Unknown,
    ),
    (
        "uc_gui_click_captcha",
        "sb.uc_gui_click_captcha().await?",
        ValueRet::Unit,
    ),
    ("markdown", "sb.markdown().await?", ValueRet::String),
    ("get_markdown", "sb.markdown().await?", ValueRet::String),
];

const SPECIAL_SELECTOR_CALLS: &[(&str, &str)] = &[
    ("uc_gui_handle_captcha", "uc_gui_handle_captcha"),
    ("gui_click_element", "gui_click_element"),
    ("highlight_click", "highlight_click"),
    ("human_click", "human_click"),
    ("uc_click", "human_click"),
];

const UC_OPEN_METHODS: &[&str] = &[
    "uc_open",
    "uc_open_with_tab",
    "uc_open_with_disconnect",
    "uc_open_with_reconnect",
];

const SPECIAL_OPT_STR_CALLS: &[(&str, &str)] = &[
    ("set_messenger_theme", "\"default\""),
    ("fill_form", "\"\""),
];

#[derive(Clone, Copy)]
enum BuiltinKind {
    Print,
    Len,
    Str,
}

const BUILTIN_SPECS: &[(&str, Option<usize>, BuiltinKind)] = &[
    ("print", None, BuiltinKind::Print),
    ("len", Some(1), BuiltinKind::Len),
    ("str", Some(1), BuiltinKind::Str),
];

#[derive(Clone, Copy)]
enum StrMethodShape {
    Nullary(&'static str),
    Unary {
        prefix: &'static str,
        suffix: &'static str,
    },
    Binary {
        prefix: &'static str,
        mid: &'static str,
        suffix: &'static str,
    },
}

impl StrMethodShape {
    const fn arity(self) -> usize {
        match self {
            Self::Nullary(_) => 0,
            Self::Unary { .. } => 1,
            Self::Binary { .. } => 2,
        }
    }
}

#[derive(Clone, Copy)]
enum StrMethodRet {
    Str,
    String,
    Bool,
    ListString,
}

impl StrMethodRet {
    fn into_ty(self) -> Ty {
        match self {
            Self::Str => Ty::Str,
            Self::String => Ty::String,
            Self::Bool => Ty::Bool,
            Self::ListString => Ty::List(Box::new(Ty::String)),
        }
    }
}

struct StrMethodSpec {
    py: &'static str,
    shape: StrMethodShape,
    ret: StrMethodRet,
}

const fn str_null(py: &'static str, suffix: &'static str, ret: StrMethodRet) -> StrMethodSpec {
    StrMethodSpec {
        py,
        shape: StrMethodShape::Nullary(suffix),
        ret,
    }
}

const fn str_unary(
    py: &'static str,
    prefix: &'static str,
    suffix: &'static str,
    ret: StrMethodRet,
) -> StrMethodSpec {
    StrMethodSpec {
        py,
        shape: StrMethodShape::Unary { prefix, suffix },
        ret,
    }
}

const fn str_binary(
    py: &'static str,
    prefix: &'static str,
    mid: &'static str,
    suffix: &'static str,
    ret: StrMethodRet,
) -> StrMethodSpec {
    StrMethodSpec {
        py,
        shape: StrMethodShape::Binary {
            prefix,
            mid,
            suffix,
        },
        ret,
    }
}

const STR_METHODS: &[StrMethodSpec] = &[
    str_null("lower", ".to_lowercase()", StrMethodRet::String),
    str_null("upper", ".to_uppercase()", StrMethodRet::String),
    str_null("strip", ".trim()", StrMethodRet::Str),
    str_null("lstrip", ".trim_start()", StrMethodRet::Str),
    str_null("rstrip", ".trim_end()", StrMethodRet::Str),
    str_null(
        "split",
        ".split_whitespace().map(|s| s.to_string()).collect::<Vec<_>>()",
        StrMethodRet::ListString,
    ),
    str_unary(
        "split",
        ".split(",
        ").map(|s| s.to_string()).collect::<Vec<_>>()",
        StrMethodRet::ListString,
    ),
    str_null(
        "splitlines",
        ".lines().map(|s| s.to_string()).collect::<Vec<_>>()",
        StrMethodRet::ListString,
    ),
    str_binary("replace", ".replace(", ", ", ")", StrMethodRet::String),
    str_unary("startswith", ".starts_with(", ")", StrMethodRet::Bool),
    str_unary("endswith", ".ends_with(", ")", StrMethodRet::Bool),
];

#[derive(Clone, Copy)]
enum CollectionArity {
    Zero,
    One,
}

impl CollectionArity {
    const fn matches(self, positional: &[&Expr]) -> bool {
        match self {
            Self::Zero => positional.is_empty(),
            Self::One => positional.len() == 1,
        }
    }
}

const COLLECTION_METHODS: &[(&str, CollectionArity, &str, bool)] = &[
    ("append", CollectionArity::One, "push", false),
    ("extend", CollectionArity::One, "extend", false),
    ("pop", CollectionArity::Zero, "pop", true),
    ("clear", CollectionArity::Zero, "clear", false),
];

fn positional_args<'e>(args: &'e [Arg], caller: &str) -> TResult<Vec<&'e Expr>> {
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        match arg {
            Arg::Pos(value) => values.push(value),
            Arg::Kw(..) | Arg::Spread(_) => {
                return Err(Skip::warn(format!(
                    "{caller} with keyword arguments is not translated"
                )));
            }
        }
    }
    Ok(values)
}

/// Colorama colour names (`Fore`, `Back`, `Style`) are printed as nothing.
fn is_colorama(expr: &Expr) -> bool {
    match expr {
        Expr::Name(name) => matches!(name.as_str(), "Fore" | "Back" | "Style" | "colorama"),
        Expr::Attr(inner, attr) => {
            matches!(attr.as_str(), "Fore" | "Back" | "Style") || is_colorama(inner)
        }
        _ => false,
    }
}

/// The operands of `a + b + c`, left to right.
fn collect_add<'e>(expr: &'e Expr, out: &mut Vec<&'e Expr>) {
    if let Expr::Binary(left, BinOp::Add, right) = expr {
        collect_add(left, out);
        out.push(right);
    } else {
        out.push(expr);
    }
}

/// A number written out in the source (not a name).
fn expr_is_literal(expr: &Expr) -> bool {
    matches!(expr, Expr::Num { .. })
}

#[cfg(test)]
mod tests {
    use super::super::convert;

    #[test]
    fn builtin_and_value_method_tables_convert_expected_calls() {
        let source = r##"
from seleniumbase import BaseCase

class T(BaseCase):
    def test_expr(self):
        txt = self.get_text("#msg")
        a = txt.lower()
        b = txt.upper()
        c = txt.strip()
        d = txt.lstrip()
        e = txt.rstrip()
        p0 = txt.split()
        p1 = txt.split(",")
        lines = txt.splitlines()
        rep = txt.replace("{1}", "ok")
        starts = txt.startswith("hi")
        ends = txt.endswith("!")
        items = ["a"]
        items.append("b")
        items.extend(p0)
        last = items.pop()
        items.clear()
        n = len(items)
        print("n=", n, str(n))
"##;
        let out = convert(source, "test_expr");
        assert!(
            out.diagnostics.is_empty(),
            "{:?}\n{}",
            out.diagnostics,
            out.rust
        );
        for snippet in [
            "txt.to_lowercase()",
            "txt.to_uppercase()",
            "txt.trim()",
            "txt.trim_start()",
            "txt.trim_end()",
            "txt.split_whitespace().map(|s| s.to_string()).collect::<Vec<_>>()",
            "txt.split(\",\").map(|s| s.to_string()).collect::<Vec<_>>()",
            "txt.lines().map(|s| s.to_string()).collect::<Vec<_>>()",
            "txt.replace(\"{1}\", \"ok\")",
            "txt.starts_with(\"hi\")",
            "txt.ends_with(\"!\")",
            "items.push(\"b\");",
            "items.extend(p0);",
            "items.pop()",
            "items.clear();",
            "let n = items.len();",
            "println!(\"n= {} {}\", n, n.to_string());",
        ] {
            assert!(
                out.rust.contains(snippet),
                "missing `{snippet}` in:\n{}",
                out.rust
            );
        }
    }

    #[test]
    fn builtin_and_value_method_tables_reject_unsupported_forms() {
        let source = r##"
from seleniumbase import BaseCase

class T(BaseCase):
    def test_bad(self):
        txt = self.get_text("#msg")
        a = len(x=1)
        b = txt.strip(chars="x")
        c = txt.title()
"##;
        let out = convert(source, "test_bad");
        let msgs: Vec<&str> = out.diagnostics.iter().map(|d| d.message.as_str()).collect();
        for expected in [
            "`len` with keyword arguments is not translated",
            "`.strip()` with keyword arguments is not translated",
            "the string method `.title()` is not translated",
        ] {
            assert!(
                msgs.iter().any(|m| m.contains(expected)),
                "missing `{expected}` in {msgs:?}"
            );
        }
    }
}

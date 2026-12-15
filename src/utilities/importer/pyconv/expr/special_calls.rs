use super::*;

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// A call of a browser method.
    pub(in super::super) fn render_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Rendered> {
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

    fn render_special_call(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Option<Rendered>> {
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

    fn optional_str_arg(&mut self, arg: Option<&Arg<'src, A>>, default: &str) -> TResult<String> {
        match arg {
            Some(Arg::Pos(expr)) => self.str_arg(expr),
            _ => Ok(default.to_owned()),
        }
    }

    fn render_press_keys(&mut self, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let scratch = ScratchArena::<512>::new();
        let mut pos = scratch.vec_with_capacity::<&Expr<'src, A>>(args.len());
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
    fn table_call(&mut self, call: &Call, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let scratch = ScratchArena::<512>::new();
        let bound = bind_in(call.params, args, scratch.allocator())?;
        let name = call.rust;
        let mut code = String::with_capacity(name.len() + 32);
        code.push_str("sb.");
        code.push_str(name);
        code.push('(');
        let chain = self.write_rust_arguments(call.params, &bound, &mut code)?;
        code.push(')');
        code.push_str(&chain);
        let awaits = match call.flow {
            Flow::Await => {
                code.push_str(".await?");
                true
            }
            Flow::AwaitInfallible => {
                code.push_str(".await");
                true
            }
            Flow::Try => {
                code.push('?');
                false
            }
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
    pub(in super::super) fn two_values<'e>(
        args: &'e [Arg<'src, A>],
        name: &str,
    ) -> TResult<(&'e Expr<'src, A>, &'e Expr<'src, A>)> {
        let (mut first, mut second) = (None, None);
        for arg in args {
            let Arg::Pos(value) = arg else {
                return Err(Skip::error(format!(
                    "{name} takes two values, written positionally"
                )));
            };
            if first.is_none() {
                first = Some(value);
            } else if second.is_none() {
                second = Some(value);
            } else {
                return Err(Skip::error(format!("{name} takes two values")));
            }
        }
        match (first, second) {
            (Some(first), Some(second)) => Ok((first, second)),
            _ => Err(Skip::error(format!("{name} takes two values"))),
        }
    }

    fn assert_equal(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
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

    fn assert_in(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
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

    fn highlight_elements(&mut self, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let mut selector = None;
        let mut chain = String::new();
        for arg in args {
            match arg {
                Arg::Pos(value) if selector.is_none() => selector = Some(self.str_arg(value)?),
                Arg::Kw(name, value) if *name == "loops" || *name == "limit" => {
                    let count = self.argument(K::Int, value)?;
                    let _ = write!(chain, ".{name}({count})");
                }
                Arg::Kw(name, value) if *name == "by" => Self::check_by(value)?,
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
    pub(super) fn builtin(&mut self, name: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        let scratch = ScratchArena::<512>::new();
        let values = positional_args_in(args, "`", name, "`", scratch.allocator())?;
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

    fn builtin_print(&mut self, values: &[&Expr<'src, A>]) -> TResult<Rendered> {
        let scratch = ScratchArena::<1024>::new();
        let mut pieces = scratch.vec_with_capacity::<Piece<'_>>(values.len() * 2);
        for (index, value) in values.iter().enumerate() {
            if is_colorama(value) {
                continue;
            }
            if index > 0 && !pieces.is_empty() {
                pieces.push(Piece::Lit(Cow::Borrowed(" ")));
            }
            self.push_print_arg(value, &mut pieces)?;
        }
        let (template, args, _) = template_of(pieces, scratch.allocator());
        let code = if args.is_empty() && template.is_empty() {
            "println!()".to_owned()
        } else {
            let mut out = String::with_capacity(template.len() + args.len() * 8 + 16);
            out.push_str("println!(");
            out.push_str(&quote(&template));
            for arg in &args {
                out.push_str(", ");
                out.push_str(arg);
            }
            out.push(')');
            out
        };
        Ok(Rendered::plain(code, Ty::Unit))
    }

    fn push_print_arg<'e, PA: Allocator>(
        &mut self,
        value: &'e Expr<'src, A>,
        pieces: &mut Vec<Piece<'e>, PA>,
    ) -> TResult<()> {
        match value {
            Expr::Str(text) => pieces.push(Piece::Lit(Cow::Borrowed(text.as_ref()))),
            Expr::FStr(parts) => {
                for part in parts {
                    match part {
                        FPart::Lit(text) => pieces.push(Piece::Lit(Cow::Borrowed(text.as_ref()))),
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

    fn builtin_len(&mut self, values: &[&Expr<'src, A>]) -> TResult<Rendered> {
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

    fn builtin_str(&mut self, values: &[&Expr<'src, A>]) -> TResult<Rendered> {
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
    pub(super) fn value_method(
        &mut self,
        base: &Expr<'src, A>,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<Rendered> {
        if matches!(base, Expr::Name(name) if *name == "time") && method == "sleep" {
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

        let scratch = ScratchArena::<512>::new();
        let positional = positional_args_in(args, "`.", method, "()`", scratch.allocator())?;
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
        positional: &[&Expr<'src, A>],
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
        base: &Expr<'src, A>,
        value: &Val,
        method: &str,
        positional: &[&Expr<'src, A>],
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
    pub(in super::super) fn one_selector(
        &mut self,
        method: &str,
        args: &[Arg<'src, A>],
    ) -> TResult<String> {
        match args {
            [Arg::Pos(selector)] | [Arg::Pos(selector), Arg::Kw(..)] => self.str_arg(selector),
            _ => Err(Skip::error(format!("{method} takes one selector"))),
        }
    }

    /// A method of a `Locator` held in a variable.
    fn locator_method(
        &mut self,
        locator: &Val,
        method: &str,
        args: &[&Expr<'src, A>],
    ) -> TResult<Rendered> {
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
    const fn matches<A: Allocator>(self, positional: &[&Expr<'_, A>]) -> bool {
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

fn positional_args_in<'e, 'src, A: Allocator, PA: Allocator + Copy>(
    args: &'e [Arg<'src, A>],
    prefix: &str,
    caller: &str,
    suffix: &str,
    alloc: PA,
) -> TResult<Vec<&'e Expr<'src, A>, PA>> {
    let mut values = Vec::with_capacity_in(args.len(), alloc);
    for arg in args {
        match arg {
            Arg::Pos(value) => values.push(value),
            Arg::Kw(..) | Arg::Spread(_) => {
                return Err(Skip::warn(format!(
                    "{prefix}{caller}{suffix} with keyword arguments is not translated"
                )));
            }
        }
    }
    Ok(values)
}

/// Colorama colour names (`Fore`, `Back`, `Style`) are printed as nothing.
pub(super) fn is_colorama<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    match expr {
        Expr::Name(name) => matches!(*name, "Fore" | "Back" | "Style" | "colorama"),
        Expr::Attr(inner, attr) => matches!(*attr, "Fore" | "Back" | "Style") || is_colorama(inner),
        _ => false,
    }
}

/// The operands of `a + b + c`, left to right.
pub(super) fn collect_add<'e, 'src, A: Allocator, OA: Allocator>(
    expr: &'e Expr<'src, A>,
    out: &mut Vec<&'e Expr<'src, A>, OA>,
) {
    if let Expr::Binary(left, BinOp::Add, right) = expr {
        collect_add(left, out);
        out.push(right);
    } else {
        out.push(expr);
    }
}

/// A number written out in the source (not a name).
pub(super) fn expr_is_literal<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    matches!(expr, Expr::Num { .. })
}

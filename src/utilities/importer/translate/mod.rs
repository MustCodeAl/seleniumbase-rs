//! Statement translation, shared by the Playwright and Puppeteer front ends.
//!
//! A small interpreter over the parsed statements: each expression is
//! evaluated to what it stands for in the generated program (the page, a
//! locator, a value read from the page, an action already written as Rust, or
//! an `expect()` waiting for its matcher), and each statement becomes Rust
//! lines or an unconverted placeholder comment. Text from the input reaches the Rust only through
//! [`rust_str`] and comments; identifiers only through [`var_ident`].

use std::collections::HashMap;
use std::fmt::Write as _;

use super::emit::{
    Helper, Line, Needs, TestOut, Tool, float, one_line, render, rust_str, todo_source, var_ident,
    whole,
};
use super::parser::{Arg, Expr, FnBody, Pattern, Stmt, StmtKind};
use super::selector::Step;
use super::{ImportDiagnostic, ImportSeverity};

mod context_ops;
mod locator_assert;
mod page_emulation;
mod page_media_pdf;
mod page_network;
mod page_route;
mod tables;
#[cfg(test)]
mod tests;

use page_network::NetworkEventKind;
use tables::EmitTarget;

use tables::{
    Args, AssertionPolarity, Ev, Expectation, KeyPress, Matcher, TResult, camel, check_options,
    code, key_press, mark_unused, module_object, option, page_call_name, regex_text,
    required_module,
};
pub(in crate::utilities::importer) use tables::{Flavor, Lit, Obj, Translator, Ty, Var};

const TODO_SNIPPET_MAX_LEN: usize = 120;
const MAX_SLEEP_MS: f64 = 1.0e9;
const MS_PER_SECOND: f64 = 1000.0;

impl<'s> Translator<'s> {
    pub(super) fn new(flavor: Flavor, dialect: super::lexer::Dialect, source: &'s str) -> Self {
        Self {
            flavor,
            python: dialect == super::lexer::Dialect::Python,
            source,
            needs: Needs::default(),
            diagnostics: Vec::new(),
            scope: HashMap::new(),
            lines: Vec::new(),
            pending_page_setup: Vec::new(),
            page_bound: false,
            mouse_pos: (0.0, 0.0),
            current: (1, 0, 0),
        }
    }

    /// Starts a test: nothing bound, no lines.
    pub(super) fn begin(&mut self) {
        self.scope.clear();
        self.lines.clear();
        self.pending_page_setup.clear();
        self.page_bound = false;
        self.mouse_pos = (0.0, 0.0);
    }

    /// Binds `name` to the test's page, as a fixture or a global does.
    pub(super) fn bind_page(&mut self, name: &str) {
        self.scope.insert(name.to_owned(), Var::Page);
        self.page_bound = true;
        self.flush_pending_page_setup();
    }

    pub(super) fn bind(&mut self, name: &str, var: Var) {
        self.scope.insert(name.to_owned(), var);
    }

    /// Translates statements into the current test.
    pub(super) fn run<S: std::borrow::Borrow<Stmt>>(&mut self, stmts: &[S]) {
        for stmt in stmts {
            self.statement(stmt.borrow());
        }
    }

    /// The lines of the test, with variables that are never used renamed
    /// with a leading `_`.
    pub(super) fn finish(&mut self) -> Vec<Line> {
        let mut lines = std::mem::take(&mut self.lines);
        mark_unused(&mut lines);
        lines
    }

    /// Adds a line of Rust code to the current test.
    pub(super) fn push_code(&mut self, code: String) {
        self.lines.push(Line::Code(code));
    }

    /// Marks `helper` as required by the generated Rust module.
    pub(super) fn need_helper(&mut self, helper: Helper) {
        self.needs.helpers.insert(helper);
    }

    /// Marks `name` from `sb_cdp` as required by the generated Rust module.
    pub(super) fn need_sb_cdp(&mut self, name: &'static str) {
        self.needs.sb_cdp.insert(name);
    }

    /// Records a file-level warning when no runnable tests were found.
    pub(super) fn warn_empty(&mut self, tag: &str) {
        self.diagnostics.push(ImportDiagnostic {
            line: 1,
            severity: ImportSeverity::Warning,
            message: format!("no {tag} test or script was found"),
        });
    }

    /// Renders the translated module and returns sorted diagnostics.
    pub(super) fn render_script(
        mut self,
        tool: Tool,
        tests: &[TestOut],
        file_todos: &[Line],
    ) -> (String, Vec<ImportDiagnostic>) {
        let rust = render(tool, tests, file_todos, &self.needs);
        self.diagnostics.sort_by_key(|diagnostic| diagnostic.line);
        (rust, self.diagnostics)
    }

    /// Emits a placeholder comment for a statement outside any test, and its diagnostic.
    pub(super) fn file_todo(&mut self, stmt: &Stmt, reason: &str) -> Line {
        self.todo_line(stmt.line, stmt.start, stmt.end, reason)
    }

    /// Emits a placeholder comment for the span `start..end` at `line`, and its diagnostic.
    pub(super) fn todo_line(
        &mut self,
        line: usize,
        start: usize,
        end: usize,
        reason: &str,
    ) -> Line {
        let text = self.source.get(start..end.max(start)).unwrap_or_default();
        let severity = if reason.starts_with("could not read") {
            ImportSeverity::Error
        } else {
            ImportSeverity::Warning
        };
        let message = format!("{reason}: {}", one_line(text, TODO_SNIPPET_MAX_LEN));
        let diagnostic = ImportDiagnostic {
            line,
            severity,
            message,
        };
        if !self.diagnostics.contains(&diagnostic) {
            self.diagnostics.push(diagnostic);
        }
        Line::Todo {
            line,
            source: todo_source(text),
            reason: reason.to_owned(),
        }
    }

    /// Adds a placeholder comment for the current statement to the test.
    pub(super) fn todo(&mut self, reason: &str) {
        let (line, start, end) = self.current;
        let todo = self.todo_line(line, start, end, reason);
        self.lines.push(todo);
    }

    /// Sets the statement that subsequent placeholder comments refer to.
    pub(super) fn at(&mut self, line: usize, start: usize, end: usize) {
        self.current = (line, start, end);
    }

    /// A locator on the page for `steps`, as Rust.
    pub(super) fn locator(&mut self, steps: &[Step]) -> TResult<String> {
        self.chain("page", steps)
    }

    /// A key press on the page's keyboard, as a line of Rust.
    pub(super) fn key(&mut self, key: &str) -> TResult<String> {
        match key_press(key)? {
            KeyPress::Named(key) => {
                self.needs.sb_cdp.insert("Key");
                Ok(format!("page.keyboard().press(Key::{key}).await?;"))
            }
            KeyPress::Text(text) => Ok(format!(
                "page.keyboard().type_text({}).await?;",
                rust_str(&text)
            )),
        }
    }

    fn statement(&mut self, stmt: &Stmt) {
        self.current = (stmt.line, stmt.start, stmt.end);
        let result = match &stmt.kind {
            StmtKind::Comment(text) => {
                self.lines.push(Line::Comment(text.clone()));
                Ok(())
            }
            StmtKind::Ignored => Ok(()),
            StmtKind::Expr(expr) => self.expression_statement(expr),
            StmtKind::Decl(declarators) => declarators.iter().try_for_each(|declarator| {
                match (&declarator.pattern, &declarator.init) {
                    (Pattern::Name(name), Some(init)) => self.declare(name, init),
                    (Pattern::Name(name), None) => {
                        self.scope.insert(name.clone(), Var::Declared);
                        Ok(())
                    }
                    (Pattern::Destructure(names), Some(init)) => self.destructure(names, init),
                    (Pattern::Destructure(_), None) => Ok(()),
                }
            }),
            StmtKind::Assign { target, value } => match target {
                Expr::Ident(name) => self.declare(name, value),
                _ => Err("assigning to a property or an element is not converted".to_owned()),
            },
            StmtKind::FuncDef { .. } => {
                Err("a function defined inside a test is not converted".to_owned())
            }
            StmtKind::With { items, body } => self.with_block(items, body),
            StmtKind::Assert(test) => self.python_assert(test),
            StmtKind::Return(_) => Err("a return statement is not converted".to_owned()),
            StmtKind::IfMain(body) => {
                self.run(body);
                Ok(())
            }
            StmtKind::Unsupported(what) => Err(if what.starts_with("could not read") {
                what.clone()
            } else {
                format!("{what} is not converted")
            }),
        };
        if let Err(reason) = result {
            self.current = (stmt.line, stmt.start, stmt.end);
            self.todo(&reason);
        }
    }

    fn expression_statement(&mut self, expr: &Expr) -> TResult<()> {
        match self.eval(expr)? {
            Ev::Lines(lines) | Ev::Waited(lines, _) => self.lines.extend(lines),
            Ev::Value(code, _) => self.push_code(format!("{code};")),
            Ev::Expect(_) => {
                return Err("an expect() without a matcher is not converted".to_owned());
            }
            Ev::Page
            | Ev::Object(_)
            | Ev::Locator(_)
            | Ev::List(_)
            | Ev::Keyboard
            | Ev::Mouse
            | Ev::Clock
            | Ev::Lit(_)
            | Ev::Nothing => {}
        }
        Ok(())
    }

    fn declare(&mut self, name: &str, init: &Expr) -> TResult<()> {
        if let Some(module) = required_module(init) {
            self.scope
                .insert(name.to_owned(), Var::Object(module_object(module)));
            return Ok(());
        }
        let rust = var_ident(name);
        let var = match self.eval(init)? {
            Ev::Page => Var::Page,
            Ev::Object(obj) => Var::Object(obj),
            Ev::Locator(code) => {
                self.push_code(format!("let {rust} = {code};"));
                Var::Locator { rust, list: false }
            }
            Ev::List(code) => {
                self.push_code(format!("let {rust} = {code};"));
                Var::Locator { rust, list: true }
            }
            Ev::Waited(lines, code) => {
                self.lines.extend(lines);
                self.push_code(format!("let {rust} = {code};"));
                Var::Locator { rust, list: false }
            }
            Ev::Value(code, ty) => {
                self.push_code(format!("let {rust} = {code};"));
                Var::Value { rust, ty }
            }
            Ev::Lit(lit) => Var::Const(lit),
            Ev::Lines(lines) => {
                self.lines.extend(lines);
                Var::Declared
            }
            Ev::Nothing => Var::Object(Obj::Module),
            Ev::Keyboard | Ev::Mouse | Ev::Clock | Ev::Expect(_) => {
                return Err("keeping this in a variable is not converted".to_owned());
            }
        };
        self.scope.insert(name.to_owned(), var);
        Ok(())
    }

    fn destructure(&mut self, names: &[String], init: &Expr) -> TResult<()> {
        let Some(module) = required_module(init) else {
            return Err("destructuring a value is not converted".to_owned());
        };
        for name in names {
            match (module_object(module), name.as_str()) {
                // `test`, `expect`, `describe` and friends are known by name.
                (
                    _,
                    "test" | "expect" | "describe" | "it" | "beforeEach" | "afterEach"
                    | "beforeAll" | "afterAll" | "devices",
                ) => {}
                (Obj::Launcher, _) => {
                    self.scope.insert(name.clone(), Var::Object(Obj::Launcher));
                }
                (Obj::Assert, _) | (_, "assert") => {
                    self.scope.insert(name.clone(), Var::Object(Obj::Assert));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn with_block(&mut self, items: &[(Expr, Option<String>)], body: &[Stmt]) -> TResult<()> {
        let mut wait_after = false;
        let mut network_waits: Vec<(String, Ty, Option<String>)> = Vec::new();
        for (item, name) in items {
            match page_call_name(item).as_deref() {
                Some("expectNavigation") => {
                    wait_after = true;
                    continue;
                }
                Some("expectResponse") => {
                    let (future_expr, ty) =
                        self.expect_network_call(NetworkEventKind::Response, item)?;
                    network_waits.push((future_expr, ty, name.clone()));
                    continue;
                }
                Some("expectRequest") => {
                    let (future_expr, ty) =
                        self.expect_network_call(NetworkEventKind::Request, item)?;
                    network_waits.push((future_expr, ty, name.clone()));
                    continue;
                }
                Some(
                    method @ ("expectPopup"
                    | "expectDownload"
                    | "expectFileChooser"
                    | "expectConsoleMessage"
                    | "expectEvent"
                    | "expectWebsocket"
                    | "expectWorker"),
                ) => {
                    return Err(format!(
                        "`with page.{method}()` (waiting for an event) is not converted"
                    ));
                }
                _ => {}
            }
            let var = match self.eval(item)? {
                Ev::Object(obj) => Var::Object(obj),
                Ev::Page => Var::Page,
                Ev::Nothing => Var::Object(Obj::Module),
                _ => return Err("this `with` block is not converted".to_owned()),
            };
            if let Some(name) = name {
                self.scope.insert(name.clone(), var);
            }
        }
        let body_start = self.lines.len();
        self.run(body);
        if network_waits.len() == 1
            && let [Line::Code(action)] = &self.lines[body_start..]
            && let Some(action_future) = action.strip_suffix(".await?;")
            && !action_future.starts_with("let ")
        {
            let action_future = action_future.to_owned();
            self.lines.truncate(body_start);
            if let Some((wait_future, ty, binding)) = network_waits.into_iter().next() {
                match binding {
                    Some(name) => {
                        let rust = var_ident(&name);
                        self.push_code(format!(
                            "let (_, {rust}) = tokio::try_join!({action_future}, {wait_future})?;"
                        ));
                        self.scope.insert(name, Var::Value { rust, ty });
                    }
                    None => {
                        self.push_code(format!(
                            "tokio::try_join!({action_future}, {wait_future})?;"
                        ));
                    }
                }
            }
        } else {
            for (wait_future, ty, binding) in network_waits {
                match binding {
                    Some(name) => {
                        let rust = var_ident(&name);
                        self.push_code(format!("let {rust} = {wait_future}.await?;"));
                        self.scope.insert(name, Var::Value { rust, ty });
                    }
                    None => self.push_code(format!("{wait_future}.await?;")),
                }
            }
        }
        if wait_after {
            self.push_code("page.wait_for_load().await?;".to_owned());
        }
        Ok(())
    }

    fn eval(&mut self, expr: &Expr) -> TResult<Ev> {
        match expr {
            Expr::Await(inner) => self.eval(inner),
            Expr::Ident(name) => self.ident(name),
            Expr::Str(text) => Ok(Ev::Lit(Lit::Str(text.clone()))),
            Expr::Num(value) => Ok(Ev::Lit(Lit::Num(*value))),
            Expr::Bool(value) => Ok(Ev::Lit(Lit::Bool(*value))),
            Expr::Null | Expr::Undefined => Ok(Ev::Lit(Lit::Null)),
            Expr::Regex { pattern, flags } => Ok(Ev::Lit(Lit::Regex {
                pattern: pattern.clone(),
                flags: flags.clone(),
            })),
            Expr::Interpolated => {
                Err("a template literal or f-string with placeholders is not converted".to_owned())
            }
            Expr::Member { object, property } => {
                let base = self.eval(object)?;
                self.prop(base, property)
            }
            Expr::Call { callee, args } => match callee.as_ref() {
                Expr::Member { object, property } => {
                    let base = self.eval(object)?;
                    self.method(base, &camel(property), args)
                }
                Expr::Ident(name) => self.function(name, args),
                _ => Err("calling the result of an expression is not converted".to_owned()),
            },
            Expr::New { callee, args } => self.new_object(callee, args),
            Expr::Unary {
                op: "!" | "not",
                operand,
            } => match self.eval(operand)? {
                Ev::Value(code, Ty::Bool) => Ok(Ev::Value(format!("!({code})"), Ty::Bool)),
                Ev::Lit(Lit::Bool(flag)) => Ok(Ev::Lit(Lit::Bool(!flag))),
                _ => Err("negating this value is not converted".to_owned()),
            },
            Expr::Unary { op: "-", operand } => match operand.as_ref() {
                Expr::Num(value) => Ok(Ev::Lit(Lit::Num(-value))),
                _ => Err("this expression is not converted".to_owned()),
            },
            Expr::Binary { op: "+", .. } => self.concat(expr),
            Expr::Index { object, index } => {
                let base = self.eval(object)?;
                let idx = self.number(index)?;
                match (base, whole(idx)) {
                    (Ev::List(code), Some(pos)) => Ok(Ev::Locator(format!("{code}.nth({pos})"))),
                    (Ev::List(code), None) if idx == -1.0 => {
                        Ok(Ev::Locator(format!("{code}.last()")))
                    }
                    (Ev::List(_), None) if idx < 0.0 => Err(format!(
                        "negative index `{idx}` beyond `-1` is not converted on a `Locator`; collect with `.all().await?`"
                    )),
                    _ => Err("indexing this value is not converted".to_owned()),
                }
            }
            Expr::Function(_) => Err("a function value here is not converted".to_owned()),
            Expr::Array(_) | Expr::Object(_) => {
                Err("an array or object value here is not converted".to_owned())
            }
            Expr::Unary { .. } | Expr::Binary { .. } | Expr::Opaque => {
                Err("this expression is not converted".to_owned())
            }
        }
    }

    fn ident(&mut self, name: &str) -> TResult<Ev> {
        if let Some(var) = self.scope.get(name) {
            return match var.clone() {
                Var::Page => Ok(Ev::Page),
                Var::Object(obj) => Ok(Ev::Object(obj)),
                Var::Locator { rust, list } => Ok(if list {
                    Ev::List(rust)
                } else {
                    Ev::Locator(rust)
                }),
                Var::Value { rust, ty } => Ok(Ev::Value(rust, ty)),
                Var::Const(lit) => Ok(Ev::Lit(lit)),
                Var::Declared => Err(format!(
                    "`{name}` is used before the importer knows its value"
                )),
            };
        }
        let obj = match name {
            "puppeteer" | "chromium" | "firefox" | "webkit" | "playwright" => Obj::Launcher,
            "console" => Obj::Console,
            "Promise" => Obj::Promise,
            "assert" => Obj::Assert,
            "test" => Obj::Test,
            "expect" => Obj::Expect,
            "re" if self.python => Obj::Re,
            "time" if self.python => Obj::Time,
            "asyncio" if self.python => Obj::Asyncio,
            "page" => return Err("`page` is used before a page was opened".to_owned()),
            _ => {
                return Err(format!(
                    "`{name}` is not something the importer knows (a helper, a fixture or a variable it could not read)"
                ));
            }
        };
        Ok(Ev::Object(obj))
    }

    /// `a + b + ...` of text: a literal when every part is one, else `format!`.
    fn concat(&mut self, expr: &Expr) -> TResult<Ev> {
        let mut parts = Vec::new();
        let mut stack = vec![expr];
        // Use an explicit stack to avoid stack overflow on long `+` chains.
        let mut flat = Vec::new();
        while let Some(node) = stack.pop() {
            match node {
                Expr::Binary {
                    op: "+",
                    left,
                    right,
                } => {
                    stack.push(right);
                    stack.push(left);
                }
                other => flat.push(other),
            }
        }
        let mut all_literal = true;
        let mut text = String::new();
        for part in flat {
            match self.eval(part)? {
                Ev::Lit(Lit::Str(literal)) => {
                    text.push_str(&literal);
                    parts.push(rust_str(&literal));
                }
                Ev::Lit(Lit::Num(num)) => {
                    let formatted = super::parser::format_number(num);
                    text.push_str(&formatted);
                    parts.push(rust_str(&formatted));
                }
                Ev::Value(code, Ty::Str | Ty::Count | Ty::Bool | Ty::Json) => {
                    all_literal = false;
                    parts.push(code);
                }
                _ => return Err("this `+` is not converted".to_owned()),
            }
        }
        if all_literal {
            return Ok(Ev::Lit(Lit::Str(text)));
        }
        let format = "{}".repeat(parts.len());
        Ok(Ev::Value(
            format!("format!(\"{format}\", {})", parts.join(", ")),
            Ty::Str,
        ))
    }

    /// Text where a `&str` is expected, as Rust.
    pub(super) fn text(&mut self, expr: &Expr) -> TResult<String> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(literal)) => Ok(rust_str(&literal)),
            Ev::Lit(Lit::Num(num)) => Ok(rust_str(&super::parser::format_number(num))),
            Ev::Value(code, Ty::Str) => Ok(format!("&{code}")),
            _ => {
                Err("a value that is not text, where text is expected, is not converted".to_owned())
            }
        }
    }

    /// Text where an `impl Into<String>` is expected (avoids `&String` which does not
    /// implement `Into<String>`).
    pub(super) fn owned_string_arg(&mut self, expr: &Expr) -> TResult<String> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(literal)) => Ok(rust_str(&literal)),
            Ev::Lit(Lit::Num(num)) => Ok(rust_str(&super::parser::format_number(num))),
            Ev::Value(code, Ty::Str) => Ok(format!("{code}.as_str()")),
            _ => {
                Err("a value that is not text, where text is expected, is not converted".to_owned())
            }
        }
    }

    /// Text that must be known now (a selector, a role, a key).
    pub(super) fn literal_text(&mut self, expr: &Expr, what: &str) -> TResult<String> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(literal)) => Ok(literal),
            Ev::Lit(Lit::Regex { .. }) => Err(format!(
                "a regular expression as the {what} is not converted"
            )),
            _ => Err(format!(
                "a {what} that is not a literal string is not converted"
            )),
        }
    }

    pub(super) fn number(&mut self, expr: &Expr) -> TResult<f64> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Num(num)) if num.is_finite() => Ok(num),
            _ => Err("a value that is not a literal number is not converted".to_owned()),
        }
    }

    pub(super) fn whole_number(&mut self, expr: &Expr, what: &str) -> TResult<u64> {
        let num = self.number(expr)?;
        whole(num)
            .ok_or_else(|| format!("{what} {num} is not a whole number the importer converts"))
    }

    pub(super) fn boolean(&mut self, expr: &Expr) -> TResult<bool> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Bool(flag)) => Ok(flag),
            _ => Err("a value that is not a literal true or false is not converted".to_owned()),
        }
    }

    fn prop(&mut self, base: Ev, name: &str) -> TResult<Ev> {
        match base {
            Ev::Page => match name {
                "keyboard" => Ok(Ev::Keyboard),
                "mouse" => Ok(Ev::Mouse),
                "clock" => Ok(Ev::Clock),
                "url" => Ok(Ev::Value("page.url().await?".to_owned(), Ty::Str)),
                _ => Err(format!("`page.{name}` is not converted")),
            },
            // Python's `locator.first`, `.last` and `.content_frame` are properties.
            Ev::Locator(code) => match name {
                "first" => Ok(Ev::Locator(format!("{code}.first()"))),
                "last" => Ok(Ev::Locator(format!("{code}.last()"))),
                "content_frame" | "contentFrame" => Ok(Ev::Locator(code)),
                _ => Err(format!("`.{name}` on a locator is not converted")),
            },
            Ev::List(code) if name == "length" => {
                Ok(Ev::Value(format!("{code}.count().await?"), Ty::Count))
            }
            Ev::Value(code, Ty::Str) if name == "length" => {
                Ok(Ev::Value(format!("{code}.chars().count()"), Ty::Count))
            }
            Ev::Value(code, Ty::ListStr) if name == "length" => {
                Ok(Ev::Value(format!("{code}.len()"), Ty::Count))
            }
            Ev::Value(code, Ty::Response) => match name {
                "url" => Ok(Ev::Value(format!("{code}.url.clone()"), Ty::Str)),
                "status" => Ok(Ev::Value(format!("usize::from({code}.status)"), Ty::Count)),
                "ok" => Ok(Ev::Value(
                    format!("(200..300).contains(&{code}.status)"),
                    Ty::Bool,
                )),
                "value" => Ok(Ev::Value(code, Ty::Response)),
                _ => Err(format!("`.{name}` on a response is not converted")),
            },
            Ev::Value(code, Ty::Request) => match name {
                "url" => Ok(Ev::Value(format!("{code}.url.clone()"), Ty::Str)),
                "method" => Ok(Ev::Value(format!("{code}.method.clone()"), Ty::Str)),
                "value" => Ok(Ev::Value(code, Ty::Request)),
                _ => Err(format!("`.{name}` on a request is not converted")),
            },
            Ev::Expect(mut expectation) => match name {
                "not" => {
                    expectation.negate = !expectation.negate;
                    Ok(Ev::Expect(expectation))
                }
                "to" | "be" | "been" | "is" | "that" | "which" | "and" | "has" | "have"
                | "with" | "at" | "of" | "same" | "but" | "does" | "still" | "deep" | "own" => {
                    Ok(Ev::Expect(expectation))
                }
                "true" | "false" | "ok" | "null" | "undefined" | "exist" | "empty" => {
                    self.chai_terminal(expectation, name)
                }
                _ => Err(format!("`expect(...).{name}` is not converted")),
            },
            Ev::Object(Obj::Launcher) if matches!(name, "chromium" | "firefox" | "webkit") => {
                Ok(Ev::Object(Obj::Launcher))
            }
            _ => Err(format!("`.{name}` here is not converted")),
        }
    }

    fn method(&mut self, base: Ev, name: &str, args: &[Arg]) -> TResult<Ev> {
        match base {
            Ev::Page => self.page_method(name, args),
            Ev::Locator(code) => self.locator_method(&code, name, args),
            Ev::List(code) => match name {
                "count" => Ok(Ev::Value(format!("{code}.count().await?"), Ty::Count)),
                "first" => Ok(Ev::Locator(format!("{code}.first()"))),
                "last" => Ok(Ev::Locator(format!("{code}.last()"))),
                "nth" => {
                    let pos =
                        self.whole_number(Args::new(args)?.need(0, "the index")?, "the index")?;
                    Ok(Ev::Locator(format!("{code}.nth({pos})")))
                }
                "allTextContents" => Ok(Ev::Value(
                    format!("{code}.all_text_contents().await?"),
                    Ty::ListStr,
                )),
                "allInnerTexts" => Ok(Ev::Value(format!("{code}.all_texts().await?"), Ty::ListStr)),
                _ => Err(format!(
                    "`.{name}()` on a list of elements is not converted"
                )),
            },
            Ev::Keyboard => self.keyboard_method(name, args),
            Ev::Mouse => self.mouse_method(name, args),
            Ev::Clock => self.clock_method(name, args),
            Ev::Object(obj) => self.object_method(obj, name, args),
            Ev::Expect(expectation) => self.expect_method(expectation, name, args),
            Ev::Value(code, ty) => self.value_method(&code, ty, name, args),
            _ => Err(format!("calling `.{name}()` here is not converted")),
        }
    }

    fn function(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        match name {
            "expect" => {
                let args = Args::new(args)?;
                let subject = self.subject(args.need(0, "the value to check")?)?;
                Ok(Ev::Expect(Expectation {
                    subject,
                    negate: false,
                }))
            }
            "assert" => {
                let args = Args::new(args)?;
                let subject = self.value_subject(args.need(0, "the value to check")?)?;
                self.assert_value(subject, Matcher::Truthy, None, AssertionPolarity::Positive)
            }
            "print" if self.python => self.log(args),
            "require" => Ok(Ev::Object(Obj::Module)),
            "sync_playwright" | "async_playwright" => Ok(Ev::Object(Obj::Launcher)),
            "setTimeout" | "setInterval" => Err("timers are not converted".to_owned()),
            "describe" | "it" | "test" | "beforeEach" | "beforeAll" | "afterEach" | "afterAll"
            | "before" | "after" => {
                Err("a test or a hook inside a test is not converted".to_owned())
            }
            _ => Err(format!(
                "calling `{name}()` (a helper function) is not converted"
            )),
        }
    }

    fn new_object(&mut self, callee: &Expr, args: &[Arg]) -> TResult<Ev> {
        // Recognize the idiomatic JS sleep pattern `new Promise(r => setTimeout(r, ms))`.
        if matches!(callee, Expr::Ident(name) if name == "Promise")
            && let [Arg::Pos(Expr::Function(func))] = args
        {
            let resolve = func.params.first().and_then(|param| param.name.as_deref());
            let body = match &func.body {
                FnBody::Expr(expr) => Some(expr.as_ref()),
                FnBody::Block(stmts) => match stmts.as_slice() {
                    [
                        Stmt {
                            kind: StmtKind::Expr(expr),
                            ..
                        },
                    ] => Some(expr),
                    _ => None,
                },
            };
            if let (Some(resolve), Some(Expr::Call { callee, args })) = (resolve, body)
                && let (Expr::Ident(timer), [Arg::Pos(Expr::Ident(callback)), Arg::Pos(delay)]) =
                    (callee.as_ref(), args.as_slice())
                && timer == "setTimeout"
                && callback == resolve
            {
                let ms = self.number(delay)?;
                return self.sleep_ms(ms);
            }
        }
        Err("`new ...` is not converted".to_owned())
    }

    fn sleep_ms(&mut self, ms: f64) -> TResult<Ev> {
        if !(0.0..=MAX_SLEEP_MS).contains(&ms) {
            return Err(format!("a wait of {ms} ms is not converted"));
        }
        let line = match whole(ms) {
            Some(millis) => {
                format!("tokio::time::sleep(std::time::Duration::from_millis({millis})).await;")
            }
            None => format!(
                "tokio::time::sleep(std::time::Duration::from_secs_f64({})).await;",
                float(ms / MS_PER_SECOND).unwrap_or_else(|| "0.0".to_owned())
            ),
        };
        Ok(code(line))
    }

    fn value_method(&mut self, code: &str, ty: Ty, name: &str, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        match (ty, name) {
            (Ty::Str, "trim" | "strip") => {
                Ok(Ev::Value(format!("{code}.trim().to_owned()"), Ty::Str))
            }
            (Ty::Str, "toLowerCase" | "lower") => {
                Ok(Ev::Value(format!("{code}.to_lowercase()"), Ty::Str))
            }
            (Ty::Str, "toUpperCase" | "upper") => {
                Ok(Ev::Value(format!("{code}.to_uppercase()"), Ty::Str))
            }
            (Ty::Str, "includes" | "startsWith" | "endsWith" | "startswith" | "endswith") => {
                let needle = self.text(args.need(0, "the text")?)?;
                let method = match name {
                    "includes" => "contains",
                    "startsWith" | "startswith" => "starts_with",
                    _ => "ends_with",
                };
                Ok(Ev::Value(format!("{code}.{method}({needle})"), Ty::Bool))
            }
            (Ty::ListStr, "includes") => {
                let needle = self.text(args.need(0, "the text")?)?;
                Ok(Ev::Value(
                    format!("{code}.iter().any(|s| s == {needle})"),
                    Ty::Bool,
                ))
            }
            (Ty::Response, "url") => Ok(Ev::Value(format!("{code}.url.clone()"), Ty::Str)),
            (Ty::Response, "status") => {
                Ok(Ev::Value(format!("usize::from({code}.status)"), Ty::Count))
            }
            (Ty::Response, "ok") => Ok(Ev::Value(
                format!("(200..300).contains(&{code}.status)"),
                Ty::Bool,
            )),
            (Ty::Request, "url") => Ok(Ev::Value(format!("{code}.url.clone()"), Ty::Str)),
            (Ty::Request, "method") => Ok(Ev::Value(format!("{code}.method.clone()"), Ty::Str)),
            _ => Err(format!("`.{name}()` on a value is not converted")),
        }
    }

    fn object_method(&mut self, obj: Obj, name: &str, args: &[Arg]) -> TResult<Ev> {
        match (obj, name) {
            (Obj::Launcher, "launch") => Ok(Ev::Object(Obj::Browser)),
            (Obj::Launcher, "launchPersistentContext") => Ok(Ev::Object(Obj::Context)),
            (Obj::Launcher, "use") => Err(
                "puppeteer-extra plugins (`puppeteer.use()`) are not converted; the pure CDP \
                 engine has its own stealth options (`LaunchOptions`, `Identity`)"
                    .to_owned(),
            ),
            (Obj::Launcher, "connect" | "connectOverCDP" | "connectOverCdp") => {
                Err("connecting to a running browser is not converted".to_owned())
            }
            (Obj::Browser | Obj::Context, "newPage" | "new_page") => self.new_page(),
            (
                Obj::Browser,
                "newContext" | "createBrowserContext" | "createIncognitoBrowserContext",
            ) => self.browser_new_context(name, args),
            (Obj::Browser | Obj::Context, "close") => Ok(Ev::Nothing),
            (Obj::Browser, "pages") => {
                Err("`browser.pages()` (several tabs) is not converted".to_owned())
            }
            (Obj::Browser, _) => Err(format!("`browser.{name}()` is not converted")),
            (Obj::Context, _) => self.context_method(name, args),
            (Obj::Console, "log" | "info" | "warn" | "error" | "debug") => self.log(args),
            (Obj::Promise, "all" | "allSettled") => self.promise_all(args),
            (Obj::Assert, _) => self.node_assert(name, args),
            (Obj::Expect, "soft") => self.function("expect", args),
            (Obj::Test, "step") => self.test_step(args),
            (Obj::Test, "use") => self.test_use(args),
            (Obj::Test, "slow" | "setTimeout") => Ok(Ev::Nothing),
            (Obj::Re, "compile") => {
                let args = Args::new(args)?;
                let pattern = self.literal_text(args.need(0, "the pattern")?, "pattern")?;
                let flags = match args.get(1) {
                    None => String::new(),
                    Some(Expr::Member { object, property })
                        if matches!(object.as_ref(), Expr::Ident(re) if re == "re")
                            && matches!(property.as_str(), "I" | "IGNORECASE") =>
                    {
                        "i".to_owned()
                    }
                    Some(_) => {
                        return Err("these regular expression flags are not converted".to_owned());
                    }
                };
                Ok(Ev::Lit(Lit::Regex { pattern, flags }))
            }
            (Obj::Time | Obj::Asyncio, "sleep") => {
                let args = Args::new(args)?;
                let seconds = self.number(args.need(0, "the seconds")?)?;
                self.sleep_ms(seconds * MS_PER_SECOND)
            }
            (Obj::Plugin | Obj::Module, _) => {
                Err(format!("calling `{name}()` on a module is not converted"))
            }
            _ => Err(format!("`.{name}()` here is not converted")),
        }
    }

    fn new_page(&mut self) -> TResult<Ev> {
        if self.page_bound {
            return Err("a second page (popups, several tabs) is not converted".to_owned());
        }
        self.page_bound = true;
        self.flush_pending_page_setup();
        Ok(Ev::Page)
    }

    fn cookies(&mut self, items: &[Expr], target: EmitTarget) -> TResult<Ev> {
        if target == EmitTarget::Direct && !self.page_bound {
            return Err("setting cookies before a page is open is not converted".to_owned());
        }
        let mut built = Vec::new();
        for item in items {
            let Expr::Object(entries) = item else {
                return Err("a cookie that is not an object literal is not converted".to_owned());
            };
            let field = |key: &str| entries.iter().find(|(k, _)| k == key).map(|(_, v)| v);
            let text = |this: &mut Self, key: &str| -> TResult<Option<String>> {
                field(key)
                    .map(|value| this.literal_text(value, "cookie field"))
                    .transpose()
            };
            for (key, _) in entries {
                if !matches!(
                    key.as_str(),
                    "name"
                        | "value"
                        | "domain"
                        | "path"
                        | "url"
                        | "secure"
                        | "httpOnly"
                        | "expires"
                        | "sameSite"
                ) {
                    return Err(format!("the cookie field `{key}` is not converted"));
                }
            }
            let name = text(self, "name")?.ok_or("a cookie without a name is not converted")?;
            let value = text(self, "value")?.ok_or("a cookie without a value is not converted")?;
            let domain = match (text(self, "domain")?, text(self, "url")?) {
                (Some(domain), _) => domain,
                (None, Some(url)) => url
                    .split("://")
                    .nth(1)
                    .unwrap_or(&url)
                    .split(['/', ':', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                (None, None) => {
                    return Err("a cookie without a domain or url is not converted".to_owned());
                }
            };
            let mut cookie = format!(
                "Cookie::new({}, {}).domain({})",
                rust_str(&name),
                rust_str(&value),
                rust_str(&domain)
            );
            if let Some(path) = text(self, "path")? {
                let _ = write!(cookie, ".path({})", rust_str(&path));
            }
            if let Some(secure) = field("secure") {
                let secure = self.boolean(secure)?;
                let _ = write!(cookie, ".secure({secure})");
            }
            if let Some(http_only) = field("httpOnly") {
                let http_only = self.boolean(http_only)?;
                let _ = write!(cookie, ".http_only({http_only})");
            }
            if let Some(expires) = field("expires") {
                let expires = self.number(expires)?;
                let expires = float(expires).ok_or("an expiry that is not a number")?;
                let _ = write!(cookie, ".expires({expires})");
            }
            if let Some(same_site) = text(self, "sameSite")? {
                let variant = match same_site.trim().to_ascii_lowercase().as_str() {
                    "strict" => "Strict",
                    "lax" => "Lax",
                    "none" => "None",
                    other => {
                        return Err(format!(
                            "the cookie `sameSite` value {other:?} is not converted"
                        ));
                    }
                };
                self.needs.sb_cdp.insert("SameSite");
                let _ = write!(cookie, ".same_site(SameSite::{variant})");
            }
            built.push(cookie);
        }
        self.needs.sb_cdp.insert("Cookie");
        let line = Line::Code(format!(
            "page.cookies().set(&[{}]).await?;",
            built.join(", ")
        ));
        Ok(self.emit_or_defer(vec![line], target))
    }

    fn log(&mut self, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        if !args.kw.is_empty() {
            return Err("print() options are not converted".to_owned());
        }
        let mut format = Vec::new();
        let mut values = Vec::new();
        for expr in &args.pos {
            match self.eval(expr)? {
                Ev::Lit(Lit::Str(literal)) => {
                    format.push("{}");
                    values.push(rust_str(&literal));
                }
                Ev::Lit(Lit::Num(num)) => {
                    format.push("{}");
                    values.push(float(num).ok_or("a number that is not finite")?);
                }
                Ev::Lit(Lit::Bool(flag)) => {
                    format.push("{}");
                    values.push(flag.to_string());
                }
                Ev::Value(code, Ty::OptStr) => {
                    format.push("{:?}");
                    values.push(code);
                }
                Ev::Value(code, _) => {
                    format.push("{}");
                    values.push(code);
                }
                _ => return Err("logging this value is not converted".to_owned()),
            }
        }
        if values.is_empty() {
            return Ok(code("println!();".to_owned()));
        }
        Ok(code(format!(
            "println!(\"{}\", {});",
            format.join(" "),
            values.join(", ")
        )))
    }

    fn promise_all(&mut self, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        let Some(Expr::Array(items)) = args.get(0) else {
            return Err(
                "Promise.all() of something other than an array literal is not converted"
                    .to_owned(),
            );
        };
        let mut evaluated = Vec::with_capacity(items.len());
        let mut has_network_wait = false;
        let mut all_futures = !items.is_empty();
        for item in items {
            let call = page_call_name(item);
            if matches!(call.as_deref(), Some("waitForResponse" | "waitForRequest")) {
                has_network_wait = true;
            }
            let waits = matches!(
                call.as_deref(),
                Some(
                    "waitForNavigation"
                        | "waitForLoadState"
                        | "waitForURL"
                        | "waitForUrl"
                        | "waitForNetworkIdle"
                        | "waitForResponse"
                        | "waitForRequest"
                )
            );
            let lines = match self.eval(item)? {
                Ev::Lines(lines) | Ev::Waited(lines, _) => lines,
                Ev::Value(code, _) => vec![Line::Code(format!("{code};"))],
                Ev::Nothing => Vec::new(),
                _ => return Err("this Promise.all() is not converted".to_owned()),
            };
            if let [Line::Code(single)] = lines.as_slice()
                && !single.trim_end().starts_with("let ")
                && single.trim_end().ends_with(".await?;")
            {
                evaluated.push((waits, lines));
            } else {
                all_futures = false;
                evaluated.push((waits, lines));
            }
        }
        if has_network_wait && all_futures {
            let futures: Vec<String> = evaluated
                .iter()
                .filter_map(|(_, lines)| match lines.as_slice() {
                    [Line::Code(single)] => single
                        .trim_end()
                        .strip_suffix(".await?;")
                        .map(str::to_owned),
                    _ => None,
                })
                .collect();
            return Ok(code(format!("tokio::try_join!({})?;", futures.join(", "))));
        }
        let mut now = Vec::new();
        let mut after = Vec::new();
        for (waits, lines) in evaluated {
            // A wait for the navigation an action causes goes after the action.
            if waits {
                after.extend(lines);
            } else {
                now.extend(lines);
            }
        }
        now.extend(after);
        Ok(Ev::Lines(now))
    }

    fn test_step(&mut self, args: &[Arg]) -> TResult<Ev> {
        let args = Args::new(args)?;
        let title = self.literal_text(args.need(0, "the step title")?, "step title")?;
        let Some(Expr::Function(func)) = args.get(1) else {
            return Err("test.step() without a function is not converted".to_owned());
        };
        let saved = std::mem::take(&mut self.lines);
        let saved_current = self.current;
        match &func.body {
            FnBody::Block(body) => self.run(body),
            FnBody::Expr(expr) => {
                if let Err(reason) = self.expression_statement(expr) {
                    self.todo(&reason);
                }
            }
        }
        self.current = saved_current;
        let inner = std::mem::replace(&mut self.lines, saved);
        let mut lines = vec![Line::Comment(format!("step: {title}"))];
        lines.extend(inner);
        Ok(Ev::Lines(lines))
    }

    fn page_method(&mut self, name: &str, raw: &[Arg]) -> TResult<Ev> {
        let args = Args::new(raw)?;
        if let Some((steps, list)) = self.locator_steps(name, &args)? {
            let code = self.chain("page", &steps)?;
            return Ok(if list {
                Ev::List(code)
            } else {
                Ev::Locator(code)
            });
        }
        const SELECTOR_ACTIONS: &[&str] = &[
            "click",
            "dblclick",
            "fill",
            "type",
            "press",
            "check",
            "uncheck",
            "setChecked",
            "selectOption",
            "select",
            "hover",
            "focus",
            "tap",
            "textContent",
            "innerText",
            "innerHTML",
            "innerHtml",
            "inputValue",
            "getAttribute",
            "isVisible",
            "isHidden",
            "isChecked",
            "isEnabled",
            "isDisabled",
            "isEditable",
            "setInputFiles",
            "$eval",
            "$$eval",
        ];
        if SELECTOR_ACTIONS.contains(&name) {
            if name == "$eval" || name == "$$eval" {
                return self.locator_method("page", name, raw);
            }
            let steps = self.selector(args.need(0, "the selector")?)?;
            let locator = self.chain("page", &steps)?;
            return self.locator_action(&locator, name, &args.skip(1));
        }
        if let Some(res) = self.page_navigation_or_wait(name, &args) {
            return res;
        }
        if let Some(res) = self.page_emulation_or_state(name, &args) {
            return res;
        }
        Self::page_unsupported(name)
    }

    fn page_navigation_or_wait(&mut self, name: &str, args: &Args<'_>) -> Option<TResult<Ev>> {
        Some(match name {
            "goto" => (|| {
                let url = self.text(args.need(0, "the URL")?)?;
                let options = args.options(1)?;
                check_options(name, &options, &["waitUntil", "timeout", "referer"])?;
                Ok(code(format!("page.goto({url}).await?;")))
            })(),
            "reload" => self.page_plain(name, args, "page.reload().await?;"),
            "goBack" => self.page_plain(name, args, "page.back().await?;"),
            "goForward" => self.page_plain(name, args, "page.forward().await?;"),
            "waitForURL" | "waitForUrl" => (|| {
                let options = args.options(1)?;
                check_options(name, &options, &["timeout", "waitUntil"])?;
                self.wait_for_url(args.need(0, "the URL")?)
            })(),
            "waitForLoadState" => self.page_wait_for_load_state(args),
            "waitForNavigation" => Ok(code("page.wait_for_load().await?;".to_owned())),
            "waitForNetworkIdle" => {
                self.needs.sb_cdp.insert("LoadState");
                Ok(code(
                    "page.wait_for_load_state(LoadState::NetworkIdle).await?;".to_owned(),
                ))
            }
            "waitForResponse" => self.page_wait_for_network_event(NetworkEventKind::Response, args),
            "waitForRequest" => self.page_wait_for_network_event(NetworkEventKind::Request, args),
            "waitForTimeout" => (|| {
                let ms = self.number(args.need(0, "the time")?)?;
                self.sleep_ms(ms)
            })(),
            "waitForSelector" | "waitForXPath" => self.wait_for_selector(name, args),
            "waitForFunction" => (|| {
                let script = self.script(args.need(0, "the function")?)?;
                if args.pos.len() > 1 || !args.kw.is_empty() {
                    return Err(
                        "waitForFunction() with arguments or options is not converted".to_owned(),
                    );
                }
                Ok(code(format!("page.wait_for_function({script}).await?;")))
            })(),
            _ => return None,
        })
    }

    fn page_emulation_or_state(&mut self, name: &str, args: &Args<'_>) -> Option<TResult<Ev>> {
        Some(match name {
            "setViewportSize" | "setViewport" => self.page_viewport(name, args),
            "setUserAgent" => self.page_set_user_agent(args),
            "setExtraHTTPHeaders" => self.set_extra_http_headers(args, EmitTarget::Direct),
            "setDefaultTimeout" | "setDefaultNavigationTimeout" => (|| {
                let ms = self.whole_number(args.need(0, "the timeout")?, "the timeout")?;
                Ok(code(format!(
                    "let page = page.with_timeout(std::time::Duration::from_millis({ms}));"
                )))
            })(),
            "screenshot" => self.screenshot("page", args),
            "pdf" => self.page_pdf(args),
            "route" => self.page_route(args, EmitTarget::Direct),
            "setRequestInterception" => (|| {
                if !self.boolean(args.need(0, "the interception flag")?)? {
                    Ok(Ev::Nothing)
                } else {
                    Err("request interception (`setRequestInterception()`) is not converted".to_owned())
                }
            })(),
            "emulateNetworkConditions" => self.page_emulate_network_conditions(args),
            "title" => Ok(Ev::Value("page.title().await?".to_owned(), Ty::Str)),
            "url" => Ok(Ev::Value("page.url().await?".to_owned(), Ty::Str)),
            "content" => Ok(Ev::Value("page.content().await?".to_owned(), Ty::Str)),
            "setContent" => (|| {
                let html = self.text(args.need(0, "the HTML content")?)?;
                let options = args.options(1)?;
                check_options(name, &options, &["waitUntil", "timeout"])?;
                self.needs.helpers.insert(Helper::SetContent);
                Ok(code(format!("support::set_content(&page, {html}).await?;")))
            })(),
            "evaluate" => (|| {
                if args.pos.len() > 1 || !args.kw.is_empty() {
                    return Err("evaluate() with arguments is not converted".to_owned());
                }
                let script = self.script(args.need(0, "the function")?)?;
                Ok(Ev::Value(
                    format!("page.evaluate({script}).await?"),
                    Ty::Json,
                ))
            })(),
            "bringToFront" => Ok(code("page.bring_to_front().await?;".to_owned())),
            "close" => Ok(Ev::Nothing),
            "setCookie" => {
                let items: Vec<Expr> = args.pos.iter().map(|e| (*e).clone()).collect();
                self.cookies(&items, EmitTarget::Direct)
            }
            "dragAndDrop" => (|| {
                let from = self.selector(args.need(0, "the source")?)?;
                let to = self.selector(args.need(1, "the target")?)?;
                let from = self.chain("page", &from)?;
                let to = self.chain("page", &to)?;
                Ok(code(format!("{from}.drag_to(&{to}).await?;")))
            })(),
            "cookies" => Ok(Ev::Value(
                "page.cookies().all().await?".to_owned(),
                Ty::Json,
            )),
            "deleteCookie" | "clearCookies" => {
                Ok(code("page.cookies().clear().await?;".to_owned()))
            }
            "emulateMedia" => self.page_emulate_media(name, args),
            "emulateMediaType" => self.page_emulate_media_type(args),
            "emulateMediaFeatures" => self.page_emulate_media_features(args),
            "emulateTimezone" => self.page_emulate_timezone(args),
            "setOfflineMode" => self.page_set_offline(args),
            "setGeolocation" => self.page_set_geolocation(args),
            "addInitScript" | "evaluateOnNewDocument" => self.page_add_init_script(name, args),
            "addScriptTag" => self.page_add_tag(name, "add_script_tag", args),
            "addStyleTag" => self.page_add_tag(name, "add_style_tag", args),
            "routeFromHAR" | "routeFromHar" => self.page_route_from_har(name, args),
            "markdown" => Err(
                "`page.markdown()` has no direct `sb_cdp::Page` method; read text via `page.locator(\"body\").text().await?`".to_owned(),
            ),
            "fillForm" | "fill_form" => Err(
                "`page.fill_form(...)` has no direct `sb_cdp::Page` method; fill fields with `page.locator(sel).fill(val).await?`".to_owned(),
            ),
            _ => return None,
        })
    }

    fn page_viewport(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(
            name,
            &options,
            &[
                "width",
                "height",
                "deviceScaleFactor",
                "isMobile",
                "hasTouch",
                "isLandscape",
            ],
        )?;
        if let Some(value) = option(&options, "isLandscape")
            && !matches!(self.eval(value)?, Ev::Lit(Lit::Bool(false)))
        {
            return Err(format!(
                "the `isLandscape` option of `{name}()` is not converted"
            ));
        }
        let dpr = match option(&options, "deviceScaleFactor") {
            Some(value) => {
                let ratio = self.number(value)?;
                if ratio <= 0.0 {
                    return Err(format!(
                        "the `deviceScaleFactor` option of `{name}()` must be positive"
                    ));
                }
                ratio
            }
            None => 1.0,
        };
        let is_mobile = option(&options, "isMobile")
            .map(|value| self.boolean(value))
            .transpose()?
            .unwrap_or(false);
        let has_touch = option(&options, "hasTouch")
            .map(|value| self.boolean(value))
            .transpose()?
            .unwrap_or(false);
        let width = option(&options, "width").ok_or("a viewport without a width")?;
        let height = option(&options, "height").ok_or("a viewport without a height")?;
        let width = self.whole_number(width, "the width")?;
        let height = self.whole_number(height, "the height")?;
        if !is_mobile && !has_touch && dpr == 1.0 {
            return Ok(code(format!(
                "page.window().set_bounds(0, 0, {width}, {height}).await?;"
            )));
        }
        let w = u32::try_from(width)
            .ok()
            .ok_or_else(|| format!("viewport width {width} out of u32 range"))?;
        let h = u32::try_from(height)
            .ok()
            .ok_or_else(|| format!("viewport height {height} out of u32 range"))?;
        let dpr_lit = float(dpr).ok_or("a deviceScaleFactor that is not finite")?;
        self.needs.device_metrics = true;
        let mut lines = vec![Line::Code(format!(
            "page.emulation().device_metrics(DeviceMetrics::new({w}, {h}, {dpr_lit}), {is_mobile}).await?;"
        ))];
        if has_touch {
            lines.push(Line::Code(
                "page.emulation().touch(true).await?;".to_owned(),
            ));
        }
        Ok(Ev::Lines(lines))
    }

    pub(super) fn color_scheme_variant(
        &mut self,
        name: &str,
        expr: &Expr,
    ) -> TResult<&'static str> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(scheme)) => match scheme.trim().to_ascii_lowercase().as_str() {
                "dark" => Ok("Dark"),
                "light" => Ok("Light"),
                "no-preference" => Ok("NoPreference"),
                _ => Err(format!(
                    "the colorScheme {scheme:?} of `{name}()` is not converted"
                )),
            },
            Ev::Lit(Lit::Null) => Ok("NoPreference"),
            _ => Err(format!(
                "a dynamic colorScheme in `{name}()` is not converted"
            )),
        }
    }

    fn page_emulate_media_features(&mut self, args: &Args<'_>) -> TResult<Ev> {
        if args.pos.len() != 1 || !args.kw.is_empty() {
            return Err("`emulateMediaFeatures()` expects a single feature list".to_owned());
        }
        match args.pos.as_slice() {
            [Expr::Null | Expr::Undefined] => {
                self.needs.sb_cdp.insert("ColorScheme");
                Ok(code(
                    "page.emulation().color_scheme(ColorScheme::NoPreference).await?;".to_owned(),
                ))
            }
            [Expr::Array(items)] if items.is_empty() => {
                self.needs.sb_cdp.insert("ColorScheme");
                Ok(code(
                    "page.emulation().color_scheme(ColorScheme::NoPreference).await?;".to_owned(),
                ))
            }
            [Expr::Array(items)] => self.translate_media_feature_items(items),
            _ => Err(
                "`emulateMediaFeatures()` beyond `prefers-color-scheme` and `prefers-reduced-motion` is not converted"
                    .to_owned(),
            ),
        }
    }

    fn translate_media_feature_items(&mut self, items: &[Expr]) -> TResult<Ev> {
        let mut color_scheme: Option<&'static str> = None;
        let mut reduced_motion: Option<&'static str> = None;
        for item in items {
            let Expr::Object(entries) = item else {
                return Err(
                    "`emulateMediaFeatures()` feature entries must be object literals".to_owned(),
                );
            };
            let feature = entries.iter().find(|(k, _)| k == "name").map(|(_, v)| v);
            let value = entries.iter().find(|(k, _)| k == "value").map(|(_, v)| v);
            let (Some(feature), Some(value)) = (feature, value) else {
                return Err("`emulateMediaFeatures()` feature missing `name` or `value`".to_owned());
            };
            match self.literal_text(feature, "media feature name")?.as_str() {
                "prefers-color-scheme" => {
                    color_scheme = Some(self.color_scheme_variant("emulateMediaFeatures", value)?);
                }
                "prefers-reduced-motion" => {
                    reduced_motion =
                        Some(self.reduced_motion_variant("emulateMediaFeatures", value)?);
                }
                _ => {
                    return Err(
                        "`emulateMediaFeatures()` beyond `prefers-color-scheme` and `prefers-reduced-motion` is not converted"
                            .to_owned(),
                    );
                }
            }
        }
        if let (Some(scheme), None) = (color_scheme, reduced_motion) {
            self.needs.sb_cdp.insert("ColorScheme");
            return Ok(code(format!(
                "page.emulation().color_scheme(ColorScheme::{scheme}).await?;"
            )));
        }
        let mut builders = String::new();
        if let Some(scheme) = color_scheme {
            self.needs.sb_cdp.insert("ColorScheme");
            let _ = write!(builders, ".color_scheme(ColorScheme::{scheme})");
        }
        if let Some(motion) = reduced_motion {
            self.needs.sb_cdp.insert("ReducedMotion");
            let _ = write!(builders, ".reduced_motion(ReducedMotion::{motion})");
        }
        self.needs.sb_cdp.insert("MediaOptions");
        Ok(code(format!(
            "page.emulation().media(&MediaOptions::new(){builders}).await?;"
        )))
    }

    fn page_emulate_timezone(&mut self, args: &Args<'_>) -> TResult<Ev> {
        if args.pos.len() != 1 || !args.kw.is_empty() {
            return Err("`emulateTimezone()` expects a single timezone id".to_owned());
        }
        let tz = self.text(args.need(0, "the timezone")?)?;
        Ok(code(format!("page.emulation().timezone({tz}).await?;")))
    }

    fn page_set_offline(&mut self, args: &Args<'_>) -> TResult<Ev> {
        if args.pos.len() != 1 || !args.kw.is_empty() {
            return Err("`setOfflineMode()` expects a single boolean".to_owned());
        }
        let offline = self.boolean(args.need(0, "the offline flag")?)?;
        let method = if offline { "go_offline" } else { "go_online" };
        Ok(code(format!("page.emulation().{method}().await?;")))
    }

    fn page_set_geolocation(&mut self, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(
            "setGeolocation",
            &options,
            &["latitude", "longitude", "accuracy"],
        )?;
        let lat =
            self.number(option(&options, "latitude").ok_or("geolocation without latitude")?)?;
        let lon =
            self.number(option(&options, "longitude").ok_or("geolocation without longitude")?)?;
        let acc = option(&options, "accuracy")
            .map(|v| self.number(v))
            .transpose()?
            .unwrap_or(0.0);
        let flat = float(lat).ok_or("a latitude that is not finite")?;
        let flon = float(lon).ok_or("a longitude that is not finite")?;
        let facc = float(acc).ok_or("an accuracy that is not finite")?;
        Ok(code(format!(
            "page.emulation().geolocation({flat}, {flon}, {facc}).await?;"
        )))
    }

    fn page_add_init_script(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        if let Some(first) = args.get(0)
            && !matches!(first, Expr::Object(_))
        {
            if args.pos.len() > 1 || !args.kw.is_empty() {
                return Err(format!("`{name}()` with arguments is not converted"));
            }
            let script = self.script(first)?;
            return Ok(code(format!("page.add_init_script({script}).await?;")));
        }
        let options = args.options(0)?;
        check_options(name, &options, &["content", "script", "path"])?;
        let content = option(&options, "content");
        let script_opt = option(&options, "script");
        let path = option(&options, "path");
        match (content, script_opt, path) {
            (Some(expr), None, None) | (None, Some(expr), None) => {
                let script = self.script(expr)?;
                Ok(code(format!("page.add_init_script({script}).await?;")))
            }
            (None, None, Some(expr)) => {
                let path = self.text(expr)?;
                Ok(code(format!(
                    "page.add_init_script(std::fs::read_to_string({path})?).await?;"
                )))
            }
            (None, None, None) => Err(format!(
                "`{name}()` without a script source is not converted"
            )),
            _ => Err(format!(
                "`{name}()` with more than one source option is not converted"
            )),
        }
    }

    fn page_add_tag(&mut self, name: &str, rust_method: &str, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(name, &options, &["url", "content", "path"])?;
        let source = match (
            option(&options, "url"),
            option(&options, "content"),
            option(&options, "path"),
        ) {
            (Some(url), None, None) => {
                format!("TagSource::url({})", self.owned_string_arg(url)?)
            }
            (None, Some(content), None) => {
                format!("TagSource::content({})", self.owned_string_arg(content)?)
            }
            (None, None, Some(path)) => format!(
                "TagSource::content(std::fs::read_to_string({})?)",
                self.text(path)?
            ),
            (None, None, None) => {
                return Err(format!(
                    "`{name}()` without `url`, `content`, or `path` is not converted"
                ));
            }
            _ => {
                return Err(format!(
                    "`{name}()` with more than one source option is not converted"
                ));
            }
        };
        self.needs.sb_cdp.insert("TagSource");
        Ok(code(format!("page.{rust_method}({source}).await?;")))
    }

    fn page_route_from_har(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let path = self.text(args.need(0, "the HAR file path")?)?;
        let options = args.options(1)?;
        check_options(name, &options, &["url", "notFound", "update"])?;
        if let Some(update) = option(&options, "update")
            && self.boolean(update)?
        {
            return Err(format!(
                "`{name}({{ update: true }})` (HAR recording) is not converted; use `page.start_har()`"
            ));
        }
        let mut opts = String::from("HarReplayOptions::new()");
        if let Some(url_expr) = option(&options, "url") {
            match self.eval(url_expr)? {
                Ev::Lit(Lit::Str(filter)) => {
                    let _ = write!(opts, ".url_filter({})", rust_str(&filter));
                }
                Ev::Value(code, Ty::Str) => {
                    let _ = write!(opts, ".url_filter({code}.as_str())");
                }
                Ev::Lit(Lit::Regex { .. }) => {
                    return Err(format!(
                        "`{name}()` with a regular expression `url` filter is not converted"
                    ));
                }
                _ => {
                    return Err(format!("this `url` filter in `{name}()` is not converted"));
                }
            }
        }
        if let Some(not_found) = option(&options, "notFound") {
            let policy = match self.literal_text(not_found, "notFound policy")?.as_str() {
                "abort" => "Abort",
                "fallback" => "Fallback",
                other => {
                    return Err(format!(
                        "the `notFound` policy {other:?} of `{name}()` is not converted"
                    ));
                }
            };
            self.needs.sb_cdp.insert("HarUnmatchedPolicy");
            let _ = write!(opts, ".unmatched(HarUnmatchedPolicy::{policy})");
        }
        self.needs.sb_cdp.insert("HarReplayOptions");
        Ok(code(format!(
            "let _har_replay = page.replay_har_file({path}, {opts}).await?;"
        )))
    }

    fn page_unsupported(name: &str) -> TResult<Ev> {
        match name {
            "unroute" => Err(format!(
                "request interception (`{name}()`) is not converted"
            )),
            "on"
            | "once"
            | "off"
            | "addListener"
            | "removeListener"
            | "waitForEvent"
            | "waitForFileChooser"
            | "waitForDevicePrompt" => Err(format!(
                "event handlers and waits for events (`{name}()`) are not converted"
            )),
            "frames" | "mainFrame" | "frame" | "childFrames" => {
                Err("frames are not converted beyond frameLocator(css).locator(css)".to_owned())
            }
            "createCDPSession" | "createCdpSession" | "target" => {
                Err("CDP sessions are not converted".to_owned())
            }
            "pause" => Err(
                "page.pause() opens the Playwright inspector; there is nothing to convert it to"
                    .to_owned(),
            ),
            _ => Err(format!("`page.{name}()` is not converted")),
        }
    }

    fn page_plain(&mut self, name: &str, args: &Args<'_>, line: &str) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(name, &options, &["waitUntil", "timeout"])?;
        Ok(code(line.to_owned()))
    }

    /// `waitForURL`: a string is a glob (`**` at the ends becomes a contains
    /// check), a regular expression must be plain text.
    fn wait_for_url(&mut self, expected: &Expr) -> TResult<Ev> {
        match self.eval(expected)? {
            Ev::Lit(Lit::Str(glob)) => {
                let mut text = glob.as_str();
                let mut partial = false;
                if let Some(rest) = text.strip_prefix("**") {
                    text = rest;
                    partial = true;
                }
                if let Some(rest) = text.strip_suffix("**").or_else(|| text.strip_suffix('*')) {
                    text = rest;
                    partial = true;
                }
                if text.contains('*') || text.is_empty() {
                    return Err(format!("the URL pattern {glob:?} is not converted"));
                }
                let method = if partial {
                    "to_contain_url"
                } else {
                    "to_have_url"
                };
                Ok(code(format!(
                    "page.expect().{method}({}).await?;",
                    rust_str(text)
                )))
            }
            Ev::Lit(Lit::Regex { pattern, flags }) => {
                let (text, exact) = regex_text(&pattern, &flags)?;
                let method = if exact {
                    "to_have_url"
                } else {
                    "to_contain_url"
                };
                Ok(code(format!(
                    "page.expect().{method}({}).await?;",
                    rust_str(&text)
                )))
            }
            Ev::Value(code_text, Ty::Str) => Ok(code(format!(
                "page.expect().to_have_url(&{code_text}).await?;"
            ))),
            _ => Err(
                "a URL check other than a string or a plain regular expression is not converted"
                    .to_owned(),
            ),
        }
    }

    pub(super) fn playwright_state(&mut self, value: Option<&Expr>) -> TResult<&'static str> {
        match value {
            None => Ok("Visible"),
            Some(state) => match self.literal_text(state, "state")?.as_str() {
                "attached" => Ok("Present"),
                "detached" => Ok("Absent"),
                "visible" => Ok("Visible"),
                "hidden" => Ok("Hidden"),
                other => Err(format!("the state {other:?} is not converted")),
            },
        }
    }

    fn wait_for_selector(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let steps = if name == "waitForXPath" {
            let xpath = self.literal_text(args.need(0, "the XPath")?, "XPath")?;
            vec![Step::XPath(xpath)]
        } else {
            self.selector(args.need(0, "the selector")?)?
        };
        let options = args.options(1)?;
        let state = match self.flavor {
            Flavor::Playwright => {
                check_options(name, &options, &["state", "timeout", "strict"])?;
                self.playwright_state(option(&options, "state"))?
            }
            Flavor::Puppeteer => {
                check_options(name, &options, &["visible", "hidden", "timeout"])?;
                let visible = option(&options, "visible")
                    .map(|v| self.boolean(v))
                    .transpose()?
                    .unwrap_or(false);
                let hidden = option(&options, "hidden")
                    .map(|v| self.boolean(v))
                    .transpose()?
                    .unwrap_or(false);
                match (visible, hidden) {
                    (true, false) => "Visible",
                    (false, true) => "Hidden",
                    (false, false) => "Present",
                    (true, true) => return Err("both `visible` and `hidden`".to_owned()),
                }
            }
        };
        let locator = self.chain("page", &steps)?;
        let waiting = self.with_timeout(&locator, &options)?;
        self.needs.sb_cdp.insert("State");
        Ok(Ev::Waited(
            vec![Line::Code(format!(
                "{waiting}.wait_for(State::{state}).await?;"
            ))],
            locator,
        ))
    }

    fn screenshot(&mut self, base: &str, args: &Args<'_>) -> TResult<Ev> {
        self.page_or_locator_screenshot(base, args)
    }

    /// The JavaScript for `evaluate()`, as a Rust string literal: a string is
    /// used as it is (a Python string that is a function is called), and a
    /// function that uses nothing from the test is called as written.
    pub(super) fn script(&mut self, expr: &Expr) -> TResult<String> {
        match expr {
            Expr::Str(text) => {
                let trimmed = text.trim_start();
                let function = trimmed.starts_with("function")
                    || trimmed.starts_with("async")
                    || (trimmed.starts_with('(') && text.contains("=>"))
                    || trimmed.split_once("=>").is_some_and(|(param, _)| {
                        param
                            .trim()
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_')
                            && !param.trim().is_empty()
                    });
                if self.python && function {
                    Ok(rust_str(&format!("({text})()")))
                } else {
                    Ok(rust_str(text))
                }
            }
            Expr::Function(func) => {
                if !func.params.is_empty() {
                    return Err(
                        "an evaluate() function that takes arguments is not converted".to_owned(),
                    );
                }
                if func.typescript {
                    return Err(
                        "TypeScript syntax inside an evaluate() function is not converted"
                            .to_owned(),
                    );
                }
                if let Some(name) = func
                    .names
                    .iter()
                    .find(|name| self.scope.contains_key(*name))
                {
                    return Err(format!(
                        "an evaluate() function that uses `{name}` from the test is not converted"
                    ));
                }
                let text = self.source.get(func.start..func.end).unwrap_or_default();
                Ok(rust_str(&format!("({text})()")))
            }
            other => match self.eval(other)? {
                Ev::Lit(Lit::Str(text)) => Ok(rust_str(&text)),
                _ => Err(
                    "evaluate() of something other than a function or a string is not converted"
                        .to_owned(),
                ),
            },
        }
    }
}

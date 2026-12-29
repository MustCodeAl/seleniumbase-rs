//! Statements: assignments, loops, conditions, `try` and `with` as Rust.

use std::alloc::Allocator;

use super::ast::{Arg, Expr, Handler, Stmt, StmtKind};
use super::expr::CallHoist;
use super::table::{K, TIMEOUT, typed};
use super::tr::{Skip, Tr, Ty, bind_in, one_line, py_repr, quote, rust_ident};
use crate::common::arena::ScratchArena;
use crate::utilities::importer::script_import_options::ImportSeverity;

/// First line of a statement's source for unconverted placeholder comments.
fn first_line(text: &str) -> String {
    one_line(text.lines().next().unwrap_or_default())
}

fn clean_pattern_text(text: &str) -> String {
    if text.contains('|') {
        text.split('|')
            .map(|part| clean_single_pattern(part.trim()))
            .collect::<Vec<_>>()
            .join(" | ")
    } else {
        clean_single_pattern(text.trim())
    }
}

fn clean_single_pattern(part: &str) -> String {
    if let Some((name, pat)) = part.split_once(" @ ") {
        format!("{name} @ {}", clean_single_pattern(pat.trim()))
    } else if part.contains('.') && !part.contains('"') && !part.contains('\'') {
        part.replace('.', "::")
    } else {
        part.to_owned()
    }
}

fn collect_pattern_vars<A: Allocator>(pat: &Expr<'_, A>, ty: &Ty, vars: &mut Vec<(String, Ty)>) {
    match pat {
        Expr::Name(name) => {
            if *name != "_" {
                vars.push(((*name).to_owned(), ty.clone()));
            }
        }
        Expr::Tuple(items) | Expr::List(items) => {
            for item in items {
                collect_pattern_vars(item, &Ty::Unknown, vars);
            }
        }
        Expr::Other(text) => {
            let trimmed = text.trim();
            if let Some((_, name)) = trimmed.split_once(" as ") {
                let name = name.trim();
                if !name.is_empty() && name != "_" {
                    vars.push((name.to_owned(), ty.clone()));
                }
            } else if trimmed.chars().all(|c| c.is_alphanumeric() || c == '_') && trimmed != "_" {
                vars.push((trimmed.to_owned(), ty.clone()));
            }
        }
        _ => {}
    }
}

/// A statement that ends on its own line (no block of its own).
fn is_simple<A: Allocator>(kind: &StmtKind<'_, A>) -> bool {
    !matches!(
        kind,
        StmtKind::If { .. }
            | StmtKind::While { .. }
            | StmtKind::For { .. }
            | StmtKind::Try { .. }
            | StmtKind::With { .. }
            | StmtKind::FuncDef(_)
            | StmtKind::ClassDef(_)
    )
}

const CONTEXT_MANAGERS: &[(&str, bool)] = &[
    ("SB", false),
    ("Driver", false),
    ("sync_playwright", true),
    ("async_playwright", true),
];

const PLAYWRIGHT_RECEIVERS: &[&str] = &["page", "browser", "context", "p", "playwright"];

/// Returns `Some(is_playwright)` when `func` is a known browser context manager call.
fn context_manager_is_playwright<A: Allocator>(func: &Expr<'_, A>) -> Option<bool> {
    let name = match func {
        Expr::Name(name) => *name,
        Expr::Attr(_, attr) if *attr == "sync_playwright" || *attr == "async_playwright" => *attr,
        _ => return None,
    };
    CONTEXT_MANAGERS
        .iter()
        .find_map(|&(manager, is_pw)| (manager == name).then_some(is_pw))
}

impl<'src, A: Allocator> Tr<'_, 'src, A> {
    /// The statements of a block, with the comments between them.
    pub(super) fn stmts(&mut self, list: &[Stmt<'src, A>]) {
        for stmt in list {
            self.flush_comments(stmt.line);
            self.stmt(stmt);
            if is_simple(&stmt.kind) {
                self.trailing_comment(stmt.end_line);
            }
        }
    }

    /// The source of a statement, cut to its first line.
    fn source_of(&self, stmt: &Stmt<'_, A>) -> String {
        self.source
            .get(stmt.span.0..stmt.span.1)
            .map(first_line)
            .unwrap_or_default()
    }

    /// Emits a placeholder comment and diagnostic for an untranslated statement.
    fn skip_stmt(&mut self, stmt: &Stmt<'_, A>, skip: &Skip) {
        let python = self.source_of(stmt);
        self.notes.clear();
        self.todo(stmt.line, skip, &python);
    }

    /// Reports the arguments the last call dropped.
    fn flush_notes(&mut self, line: usize) {
        for note in std::mem::take(&mut self.notes) {
            self.diag(line, ImportSeverity::Warning, note);
        }
    }

    fn stmt(&mut self, stmt: &Stmt<'src, A>) {
        match &stmt.kind {
            StmtKind::Expr(expr) => self.expr_stmt(stmt, expr),
            StmtKind::Assign { targets, value } => self.assign(stmt, targets, value),
            StmtKind::AnnAssign {
                target,
                value: Some(value),
            } => {
                self.assign(stmt, std::slice::from_ref(target), value);
            }
            StmtKind::AugAssign { target, op, value } => self.aug_assign(stmt, target, op, value),
            StmtKind::AnnAssign { value: None, .. } | StmtKind::Pass | StmtKind::Import(_) => {}
            StmtKind::Break => self.emit("break;"),
            StmtKind::Continue => self.emit("continue;"),
            StmtKind::Return(expr) => self.return_stmt(stmt, expr.as_ref()),
            StmtKind::Assert { test, message } => self.assert_stmt(stmt, test, message.as_ref()),
            StmtKind::If { test, body, orelse } => self.if_chain(stmt.line, test, body, orelse),
            StmtKind::While { test, body, orelse } => {
                self.while_stmt(stmt, test, body, !orelse.is_empty());
            }
            StmtKind::For {
                target,
                iter,
                body,
                orelse,
            } => self.for_stmt(stmt, target, iter, body, !orelse.is_empty()),
            StmtKind::Try {
                body,
                handlers,
                orelse,
                finalbody,
            } => self.try_stmt(stmt, body, handlers, orelse, finalbody),
            StmtKind::With { items, body } => self.with_stmt(stmt, items, body),
            StmtKind::Match { subject, cases } => self.match_stmt(stmt, subject, cases),
            StmtKind::TypeAlias { name, value } => {
                self.emit(format!("// type {name} = {value};"));
            }
            StmtKind::Raise(_)
            | StmtKind::FuncDef(_)
            | StmtKind::ClassDef(_)
            | StmtKind::Other(_)
            | StmtKind::Unsupported(_) => self.skip_unhandled_stmt(stmt),
        }
    }

    fn skip_unhandled_stmt(&mut self, stmt: &Stmt<'_, A>) {
        match &stmt.kind {
            StmtKind::Raise(_) => self.skip_stmt(stmt, &Skip::warn("`raise` is not translated")),
            StmtKind::FuncDef(def) => self.skip_stmt(
                stmt,
                &Skip::warn(format!(
                    "the nested function '{}' needs manual migration",
                    def.name
                )),
            ),
            StmtKind::ClassDef(def) => self.skip_stmt(
                stmt,
                &Skip::warn(format!(
                    "the nested class '{}' needs manual migration",
                    def.name
                )),
            ),
            StmtKind::Other(text) => self.skip_stmt(
                stmt,
                &Skip::warn(format!("`{}` is not translated", first_line(text))),
            ),
            StmtKind::Unsupported(text) => {
                self.notes.clear();
                let skip = Skip::warn(format!("could not read this statement: {text}"));
                self.todo(stmt.line, &skip, "");
            }
            _ => {}
        }
    }

    fn return_stmt(&mut self, stmt: &Stmt<'src, A>, value: Option<&Expr<'src, A>>) {
        if !self.in_helper {
            self.emit("return Ok(());");
            return;
        }
        let Some(expr) = value else {
            if self.record_helper_ret(stmt, Ty::Unit) {
                self.emit("return Ok(());");
            }
            return;
        };
        let val = match self.expr(expr) {
            Ok(val) => val,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        self.flush_notes(stmt.line);
        let (code, ret_ty) = match val.ty {
            Ty::Str => (format!("{}.to_owned()", val.operand()), Ty::String),
            Ty::Unit => {
                if self.record_helper_ret(stmt, Ty::Unit) {
                    self.emit("return Ok(());");
                }
                return;
            }
            other => (val.code, other),
        };
        if self.record_helper_ret(stmt, ret_ty) {
            self.emit(format!("return Ok({code});"));
        }
    }

    fn record_helper_ret(&mut self, stmt: &Stmt<'_, A>, ty: Ty) -> bool {
        if ty == Ty::Unknown {
            self.skip_stmt(
                stmt,
                &Skip::warn("helper return type could not be inferred"),
            );
            return false;
        }
        if self.record_helper_return_ty(ty).is_err() {
            self.skip_stmt(
                stmt,
                &Skip::warn("helper returns different types in different branches"),
            );
            return false;
        }
        true
    }

    fn match_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        subject: &Expr<'src, A>,
        cases: &[super::ast::MatchCase<'src, A>],
    ) {
        let val = match self.expr(subject) {
            Ok(v) => v,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        let subject_code = if val.ty.is_text() {
            format!("{}.as_str()", val.operand())
        } else {
            val.operand()
        };
        self.emit(format!("match {subject_code} {{"));
        let mut has_wildcard = false;
        self.indented(|tr| {
            for case in cases {
                if tr.match_case(case, &val.ty) {
                    has_wildcard = true;
                }
            }
            if !has_wildcard {
                tr.emit("_ => {}");
            }
        });
        self.emit("}");
    }

    fn match_case(&mut self, case: &super::ast::MatchCase<'src, A>, subject_ty: &Ty) -> bool {
        self.scopes.push(std::collections::HashMap::new());
        let mut pattern_vars = Vec::new();
        collect_pattern_vars(&case.pattern, subject_ty, &mut pattern_vars);
        for (var_name, var_ty) in &pattern_vars {
            self.declare(var_name, var_ty.clone());
        }
        let pat_code = self.translate_pattern(&case.pattern);
        let is_wildcard = pat_code == "_" && case.guard.is_none();
        let arm = if let Some(guard) = &case.guard {
            match self.condition(guard).or_else(|_| self.expr(guard)) {
                Ok(g) => format!("{pat_code} if {} => {{", g.code),
                Err(_) => format!("{pat_code} => {{"),
            }
        } else {
            format!("{pat_code} => {{")
        };
        self.emit(arm);
        self.indented(|inner| {
            for (var_name, var_ty) in pattern_vars {
                inner.declare(&var_name, var_ty);
            }
            inner.stmts(&case.body);
        });
        self.emit("}");
        self.scopes.pop();
        is_wildcard
    }

    fn translate_pattern(&mut self, pat: &Expr<'src, A>) -> String {
        match pat {
            Expr::Name(name) => {
                if *name == "_" {
                    "_".to_owned()
                } else {
                    (*name).to_owned()
                }
            }
            Expr::Str(s) => quote(s),
            Expr::Num { text, .. } => text.as_ref().to_owned(),
            Expr::Bool(b) => b.to_string(),
            Expr::None => "None".to_owned(),
            Expr::Tuple(items) => {
                let inner: Vec<String> = items
                    .iter()
                    .map(|item| self.translate_pattern(item))
                    .collect();
                format!("({})", inner.join(", "))
            }
            Expr::List(items) => {
                let inner: Vec<String> = items
                    .iter()
                    .map(|item| self.translate_pattern(item))
                    .collect();
                format!("[{}]", inner.join(", "))
            }
            Expr::Attr(base, attr) => {
                format!("{}::{attr}", self.translate_pattern(base))
            }
            Expr::Other(text) => clean_pattern_text(text),
            other => match self.expr(other) {
                Ok(v) => v.code,
                Err(_) => "_".to_owned(),
            },
        }
    }

    fn expr_stmt(&mut self, stmt: &Stmt<'src, A>, expr: &Expr<'src, A>) {
        if let Expr::Attr(base, attr) = expr
            && let Some(result) = self.try_selenium_attr(base, attr)
        {
            match result {
                Ok(rendered) => {
                    if !rendered.code.is_empty() {
                        self.emit(format!("let _ = {};", rendered.code));
                    }
                    self.flush_notes(stmt.line);
                }
                Err(skip) => self.skip_stmt(stmt, &skip),
            }
            return;
        }
        let Expr::Call(func, args) = expr else {
            // A bare string is a docstring; anything else does nothing.
            if !matches!(expr, Expr::Str(_) | Expr::Name(_)) {
                let skip = Skip::warn("this expression statement is not translated");
                self.skip_stmt(stmt, &skip);
            }
            return;
        };
        // `super().setUp()`, `BaseCase.main(..)`, and `browser.close()` have no Rust equal and
        // need none.
        let is_super = matches!(&**func, Expr::Attr(base, _)
            if matches!(&**base, Expr::Call(inner, _) if matches!(&**inner, Expr::Name(n) if *n == "super")));
        if is_super || func.dotted_eq(&["BaseCase", "main"]) {
            return;
        }
        if func.dotted_ends_with("close")
            && let Some(base) = func.dotted_root()
            && (self.receivers.contains(base)
                || base == "browser"
                || base == "page"
                || base == "p"
                || base == "playwright")
        {
            return;
        }
        match self.render_any(func, args) {
            Ok(rendered) => {
                if !rendered.code.is_empty() {
                    self.emit(format!("{};", rendered.code));
                }
                self.flush_notes(stmt.line);
            }
            Err(skip) => self.skip_stmt(stmt, &skip),
        }
    }

    fn assign(&mut self, stmt: &Stmt<'src, A>, targets: &[Expr<'src, A>], value: &Expr<'src, A>) {
        match targets {
            [Expr::Name(name)] => {
                // `sb = sb_cdp.Chrome()` or Playwright launch makes the browser; the fixture did.
                if is_chrome_constructor(value)
                    || is_playwright_launch(value)
                    || is_playwright_new_page(value)
                {
                    self.receivers.insert((*name).to_owned());
                    return;
                }
                if let Some(outcome) = self.try_selenium_assign(name, value) {
                    if let Err(skip) = outcome {
                        self.skip_stmt(stmt, &skip);
                    }
                    return;
                }
                self.failed.insert((*name).to_owned());

                let val = match self.value(value, CallHoist::KeepInline) {
                    Ok(val) if val.ty != Ty::Unit => val,
                    Ok(_) => {
                        let skip = Skip::warn("this call gives back nothing to assign");
                        self.skip_stmt(stmt, &skip);
                        return;
                    }
                    Err(skip) => {
                        self.skip_stmt(stmt, &skip);
                        return;
                    }
                };
                self.flush_notes(stmt.line);
                self.failed.remove(*name);

                self.bind_name(name, val.code, val.ty);
            }
            [Expr::Tuple(names)] => self.assign_tuple(stmt, names, value),
            _ => {
                let skip = Skip::warn("this assignment is not translated");
                self.skip_stmt(stmt, &skip);
            }
        }
    }

    /// `a, b = x, y` or `a, b = tuple_returning_call()`.
    fn assign_tuple(
        &mut self,
        stmt: &Stmt<'src, A>,
        names: &[Expr<'src, A>],
        value: &Expr<'src, A>,
    ) {
        let mut target_names = Vec::with_capacity(names.len());
        for name in names {
            let Expr::Name(name) = name else {
                let skip = Skip::warn("this assignment target is not translated");
                self.skip_stmt(stmt, &skip);
                return;
            };
            target_names.push(*name);
        }

        if let Expr::Tuple(values) = value {
            if target_names.len() != values.len() {
                let skip =
                    Skip::error("the names and the values of this assignment differ in number");
                self.skip_stmt(stmt, &skip);
                return;
            }
            let mut bound = Vec::with_capacity(values.len());
            for (&name, value) in target_names.iter().zip(values) {
                match self.expr(value) {
                    Ok(val) => bound.push((name, val)),
                    Err(skip) => {
                        self.skip_stmt(stmt, &skip);
                        return;
                    }
                }
            }
            for (name, val) in bound {
                self.bind_name(name, val.code, val.ty);
            }
            return;
        }

        for &name in &target_names {
            self.failed.insert(name.to_owned());
        }
        let val = match self.value(value, CallHoist::KeepInline) {
            Ok(val) => val,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        let elem_tys: Vec<Ty> = match val.ty {
            Ty::Tuple(tys) => {
                if tys.len() != target_names.len() {
                    let skip =
                        Skip::error("the names and the values of this assignment differ in number");
                    self.skip_stmt(stmt, &skip);
                    return;
                }
                tys
            }
            Ty::Unknown => vec![Ty::Unknown; target_names.len()],
            _ => {
                let skip = Skip::warn("a tuple is assigned only from a tuple written out");
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        self.flush_notes(stmt.line);
        let mut rust_names = Vec::with_capacity(target_names.len());
        for (&name, elem_ty) in target_names.iter().zip(elem_tys) {
            self.failed.remove(name);
            rust_names.push(self.declare(name, elem_ty));
        }
        self.emit(format!("let ({}) = {};", rust_names.join(", "), val.code));
    }

    /// `name = code`: a new `let`, or an assignment to a variable of an outer
    /// block (which makes that variable `mut`).
    fn bind_name(&mut self, name: &str, code: String, ty: Ty) {
        if name == "_" {
            self.emit(format!("let _ = {code};"));
            return;
        }
        let in_current = self
            .scopes
            .last()
            .is_some_and(|scope| scope.contains_key(name));
        let outer = if in_current {
            None
        } else {
            let depth = self.scopes.len();
            self.scopes[..depth.saturating_sub(1)]
                .iter()
                .rev()
                .find_map(|scope| scope.get(name))
                .cloned()
        };
        if let Some(var) = outer
            && var.ty == ty
        {
            self.make_mutable(var.line_index);
            self.emit(format!("{} = {code};", var.rust));
            return;
        }
        let rust = self.declare(name, ty);
        if code == "Vec::new()" {
            self.emit(format!("let mut {rust}: Vec<String> = Vec::new();"));
        } else {
            self.emit(format!("let {rust} = {code};"));
        }
    }

    fn aug_assign(
        &mut self,
        stmt: &Stmt<'src, A>,
        target: &Expr<'src, A>,
        op: &str,
        value: &Expr<'src, A>,
    ) {
        let Expr::Name(name) = target else {
            let skip = Skip::warn("this assignment target is not translated");
            self.skip_stmt(stmt, &skip);
            return;
        };
        let Some(var) = self.var(name).cloned() else {
            let skip = Skip::error(format!("the name '{name}' is not defined"));
            self.skip_stmt(stmt, &skip);
            return;
        };
        let val = match self.expr(value) {
            Ok(val) => val,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        let line = match (&var.ty, op) {
            (Ty::String, "+=") if val.ty.is_text() => {
                let text = match val.ty {
                    Ty::Str => val.code.clone(),
                    _ => format!("&{}", val.operand()),
                };
                format!("{}.push_str({text});", var.rust)
            }
            (Ty::Int | Ty::Float, "+=" | "-=" | "*=") if val.ty.is_number() => {
                format!("{} {op} {};", var.rust, val.code)
            }
            _ => {
                let skip = Skip::warn(format!("`{op}` on this value is not translated"));
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        self.make_mutable(var.line_index);
        self.emit(line);
    }

    fn assert_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        test: &Expr<'src, A>,
        message: Option<&Expr<'src, A>>,
    ) {
        if message.is_none()
            && let Some(outcome) = self.try_selenium_assert(test)
        {
            if let Err(skip) = outcome {
                self.skip_stmt(stmt, &skip);
            }
            return;
        }
        let condition = match self.condition(test) {
            Ok(condition) => condition,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        match message {
            None => self.emit(format!("assert!({});", condition.code)),
            Some(message) => match self.expr(message) {
                Ok(message) => {
                    self.emit(format!(
                        "assert!({}, \"{{}}\", {});",
                        condition.code, message.code
                    ));
                }
                Err(skip) => self.skip_stmt(stmt, &skip),
            },
        }
    }

    /// `if`, `elif` and `else`.
    fn if_chain(
        &mut self,
        line: usize,
        test: &Expr<'src, A>,
        body: &[Stmt<'src, A>],
        orelse: &[Stmt<'src, A>],
    ) {
        let mut test = test;
        let mut body = body;
        let mut orelse = orelse;
        let mut first = true;
        loop {
            let condition = match self.condition(test) {
                Ok(condition) => condition.code,
                Err(skip) => {
                    // The body is kept but does not run: the condition is not
                    // known.
                    self.todo(line, &skip, &py_repr(test));
                    "false".to_owned()
                }
            };
            if first {
                self.emit(format!("if {condition} {{"));
            } else {
                self.emit(format!("}} else if {condition} {{"));
            }
            first = false;
            self.indented(|tr| tr.stmts(body));
            match orelse {
                [] => {
                    self.emit("}");
                    break;
                }
                [
                    Stmt {
                        kind:
                            StmtKind::If {
                                test: next_test,
                                body: next_body,
                                orelse: next_orelse,
                            },
                        ..
                    },
                ] if !self.may_await(next_test) => {
                    test = next_test;
                    body = next_body;
                    orelse = next_orelse;
                }
                other => {
                    self.emit("} else {");
                    self.indented(|tr| tr.stmts(other));
                    self.emit("}");
                    break;
                }
            }
        }
    }

    /// Runs `body` one level deeper, in a scope of its own.
    fn indented(&mut self, body: impl FnOnce(&mut Self)) {
        self.depth += 1;
        self.scopes.push(std::collections::HashMap::new());
        body(self);
        self.scopes.pop();
        self.depth -= 1;
    }

    fn while_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        test: &Expr<'src, A>,
        body: &[Stmt<'src, A>],
        has_else: bool,
    ) {
        if has_else {
            let skip = Skip::warn("the else part of a loop is not translated");
            self.todo(stmt.line, &skip, "");
        }
        if self.may_await(test) {
            self.emit("loop {");
            self.indented(|tr| {
                match tr.condition(test) {
                    Ok(condition) => tr.emit(format!("if !({}) {{ break; }}", condition.code)),
                    Err(skip) => {
                        tr.todo(stmt.line, &skip, &py_repr(test));
                        tr.emit("break;");
                    }
                }
                tr.stmts(body);
            });
            self.emit("}");
            return;
        }
        let condition = match self.condition(test) {
            Ok(condition) => condition.code,
            Err(skip) => {
                self.todo(stmt.line, &skip, &py_repr(test));
                "false".to_owned()
            }
        };
        self.emit(format!("while {condition} {{"));
        self.indented(|tr| tr.stmts(body));
        self.emit("}");
    }

    fn for_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        target: &Expr<'src, A>,
        iter: &Expr<'src, A>,
        body: &[Stmt<'src, A>],
        has_else: bool,
    ) {
        if has_else {
            let skip = Skip::warn("the else part of a loop is not translated");
            self.todo(stmt.line, &skip, "");
        }
        let header = match self.for_header(target, iter) {
            Ok(header) => header,
            Err(skip) => {
                self.skip_stmt(stmt, &skip);
                return;
            }
        };
        self.emit(format!("for {} in {} {{", header.pattern, header.iterable));
        self.indented(|tr| {
            for (name, ty) in header.names {
                tr.declare(&name, ty);
            }
            tr.stmts(body);
        });
        self.emit("}");
    }

    /// The pattern, the iterable and the names a `for` binds.
    fn for_header(
        &mut self,
        target: &Expr<'src, A>,
        iter: &Expr<'src, A>,
    ) -> Result<ForHeader, Skip> {
        // Translate Python `enumerate()` loops over a list.
        if let Expr::Call(func, args) = iter {
            if let (Expr::Name(function), [Arg::Pos(inner)]) = (&**func, args.as_slice()) {
                if *function == "enumerate" {
                    let Expr::Tuple(names) = target else {
                        return Err(Skip::warn("enumerate needs an (index, item) target"));
                    };
                    let [Expr::Name(index), Expr::Name(item)] = names.as_slice() else {
                        return Err(Skip::warn("enumerate needs an (index, item) target"));
                    };
                    let list = self.expr(inner)?;
                    let Ty::List(element) = &list.ty else {
                        return Err(Skip::warn("enumerate is translated on a list"));
                    };
                    let (index_rust, item_rust) = (rust_ident(index), rust_ident(item));
                    return Ok(ForHeader {
                        pattern: format!("({index_rust}, {item_rust})"),
                        iterable: format!("{}.iter().enumerate()", list.operand()),
                        names: vec![
                            ((*index).to_owned(), Ty::Int),
                            ((*item).to_owned(), (**element).clone()),
                        ],
                    });
                }
                if *function == "range" {
                    return self.range_header(target, std::slice::from_ref(inner));
                }
            }
            if let (Expr::Name(function), [Arg::Pos(first), Arg::Pos(second)]) =
                (&**func, args.as_slice())
                && *function == "range"
            {
                return self.range_header_of(target, &[first, second]);
            }
        }
        let Expr::Name(name) = target else {
            return Err(Skip::warn("this loop target is not translated"));
        };
        // A list written out: `for x in ["a", "b"]`.
        if let Expr::List(items) | Expr::Tuple(items) = iter {
            let mut iterable = String::from("[");
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    iterable.push_str(", ");
                }
                iterable.push_str(&self.str_arg(item)?);
            }
            iterable.push(']');
            return Ok(ForHeader {
                pattern: rust_ident(name),
                iterable,
                names: vec![((*name).to_owned(), Ty::Str)],
            });
        }
        let list = self.expr(iter)?;
        match &list.ty {
            Ty::List(element) => Ok(ForHeader {
                pattern: rust_ident(name),
                iterable: format!("&{}", list.operand()),
                names: vec![((*name).to_owned(), (**element).clone())],
            }),
            _ => Err(Skip::warn("a loop is translated over a list or a range")),
        }
    }

    fn range_header(
        &mut self,
        target: &Expr<'src, A>,
        args: &[Expr<'src, A>],
    ) -> Result<ForHeader, Skip> {
        let [arg] = args else {
            return Err(Skip::warn("range is translated with one or two bounds"));
        };
        self.range_header_of(target, &[arg])
    }

    fn range_header_of(
        &mut self,
        target: &Expr<'src, A>,
        args: &[&Expr<'src, A>],
    ) -> Result<ForHeader, Skip> {
        let Expr::Name(name) = target else {
            return Err(Skip::warn("this loop target is not translated"));
        };
        let iterable = match args {
            [end] => {
                let end = self.argument(K::Int, end)?;
                format!("0..{end}")
            }
            [start, end] => {
                let start = self.argument(K::Int, start)?;
                let end = self.argument(K::Int, end)?;
                format!("{start}..{end}")
            }
            _ => return Err(Skip::warn("range is translated with one or two bounds")),
        };
        Ok(ForHeader {
            pattern: rust_ident(name),
            iterable,
            names: vec![((*name).to_owned(), Ty::Int)],
        })
    }

    /// `try`/`except` as an async block whose result the handler looks at.
    fn try_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        body: &[Stmt<'src, A>],
        handlers: &[Handler<'src, A>],
        orelse: &[Stmt<'src, A>],
        finalbody: &[Stmt<'src, A>],
    ) {
        let attempt = self.temp("attempt");
        self.emit(format!("let {attempt}: Result<()> = async {{"));
        self.indented(|tr| {
            tr.stmts(body);
            tr.emit("Ok(())");
        });
        self.emit("}");
        self.emit(".await;");
        // `}` and `.await;` are one statement: join them for readability.
        let last = self.out.len();
        if last >= 2
            && let Some((_, text)) = self.out.pop()
            && let Some((_, brace)) = self.out.last_mut()
        {
            brace.push_str(&text);
        }
        if handlers.len() > 1 {
            let skip =
                Skip::warn("only the first except clause is translated: the others are dropped");
            self.todo(stmt.line, &skip, "");
        }
        match handlers.first() {
            None => {
                self.stmts(finalbody);
                self.emit(format!("{attempt}?;"));
                return;
            }
            Some(handler) => {
                let only_pass = handler
                    .body
                    .iter()
                    .all(|inner| matches!(inner.kind, StmtKind::Pass));
                if !only_pass {
                    let head = match handler.name {
                        Some(name) => format!("if let Err({}) = &{attempt} {{", rust_ident(name)),
                        None => format!("if {attempt}.is_err() {{"),
                    };
                    self.emit(head);
                    self.indented(|tr| {
                        if let Some(name) = handler.name {
                            tr.declare(name, Ty::Unknown);
                        }
                        tr.stmts(&handler.body);
                    });
                    self.emit("}");
                }
            }
        }
        if !orelse.is_empty() {
            self.emit(format!("if {attempt}.is_ok() {{"));
            self.indented(|tr| tr.stmts(orelse));
            self.emit("}");
        }
        self.stmts(finalbody);
    }

    /// `with self.frame_switch(x):` as the call builder; other `with` blocks
    /// are kept without the context manager.
    fn with_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        items: &[(Expr<'src, A>, Option<Expr<'src, A>>)],
        body: &[Stmt<'src, A>],
    ) {
        if let [(Expr::Call(func, args), None)] = items
            && self.receiver_method(func) == Some("frame_switch")
        {
            self.frame_switch_stmt(stmt, args, body);
            return;
        }
        if let [(Expr::Call(func, _), target)] = items
            && let Some(is_playwright) = context_manager_is_playwright(func)
        {
            if is_playwright {
                self.cdp = true;
            }
            if let Some(Expr::Name(target_name)) = target {
                self.receivers.insert((*target_name).to_owned());
            }
            for receiver in PLAYWRIGHT_RECEIVERS {
                self.receivers.insert((*receiver).to_owned());
            }
            self.stmts(body);
            return;
        }
        let skip = Skip::warn(
            "this `with` block is not translated: its body follows without the context manager",
        );
        self.skip_stmt(stmt, &skip);
        self.stmts(body);
    }

    fn frame_switch_stmt(
        &mut self,
        stmt: &Stmt<'src, A>,
        args: &[Arg<'src, A>],
        body: &[Stmt<'src, A>],
    ) {
        if self.cdp {
            let selector = match args.first() {
                Some(Arg::Pos(expr)) => self.str_arg(expr),
                _ => Err(Skip::error("frame_switch takes a frame selector")),
            };
            match selector {
                Ok(selector) => {
                    self.flush_notes(stmt.line);
                    let previous = self.active_frame.replace(selector);
                    self.stmts(body);
                    self.active_frame = previous;
                }
                Err(skip) => self.skip_stmt(stmt, &skip),
            }
            return;
        }
        let params = [typed("frame", K::Frame), TIMEOUT];
        let scratch = ScratchArena::<512>::new();
        let frame = bind_in(&params, args, scratch.allocator()).and_then(|bound| {
            let mut out = String::from("sb.frame_switch(");
            let _ = self.write_rust_arguments(&params, &bound, &mut out)?;
            out.push(')');
            Ok(out)
        });
        match frame {
            Ok(frame) => {
                self.flush_notes(stmt.line);
                self.emit(frame);
                self.depth += 1;
                self.emit(".run(async |sb| {");
                self.indented(|tr| {
                    tr.stmts(body);
                    tr.emit("Ok(())");
                });
                self.emit("})");
                self.emit(".await?;");
                self.depth -= 1;
            }
            Err(skip) => self.skip_stmt(stmt, &skip),
        }
    }
}

/// What a `for` loop binds.
struct ForHeader {
    /// The pattern after `for`.
    pattern: String,
    /// The iterable after `in`.
    iterable: String,
    /// The Python names the loop binds and their types.
    names: Vec<(String, Ty)>,
}

/// `sb_cdp.Chrome(..)`: the call that makes a pure CDP browser.
pub(super) fn is_chrome_constructor<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    matches!(expr, Expr::Call(func, _) if func.dotted_eq(&["sb_cdp", "Chrome"]))
}

/// A call that launches a Playwright browser (`p.chromium.launch(...)`).
pub(super) fn is_playwright_launch<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    matches!(expr, Expr::Call(func, _) if func.dotted_ends_with("launch"))
}

/// A call that creates a Playwright page (`browser.new_page(...)`).
pub(super) fn is_playwright_new_page<A: Allocator>(expr: &Expr<'_, A>) -> bool {
    matches!(expr, Expr::Call(func, _) if func.dotted_ends_with("new_page") || func.dotted_ends_with("newPage"))
}

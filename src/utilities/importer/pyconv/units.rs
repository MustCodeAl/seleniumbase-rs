//! Finding the tests in a Python file: classes with test methods, test
//! functions, `with SB(...)` blocks and scripts without deep-cloning the AST.

use std::alloc::Allocator;

use super::ast::{BinOp, ClassDef, Expr, FuncDef, Stmt, StmtKind};
use super::stmt::{is_chrome_constructor, is_playwright_launch, is_playwright_new_page};
use super::tr::{Ty, py_repr};

/// The rows of a parameterized test.
pub(super) struct Cases<'ast> {
    /// The parameter names.
    pub(super) names: Vec<&'ast str>,
    /// The types of the parameters.
    pub(super) types: Vec<Ty>,
    /// The Rust type of each parameter.
    pub(super) rust_types: Vec<&'static str>,
    /// The Rust literals of each row.
    pub(super) rows: Vec<Vec<String>>,
}

/// One test to write, borrowing statements from the parsed AST.
pub(super) struct Unit<'ast, 'src, A: Allocator> {
    /// The Python name (a test method or function), empty for a script.
    pub(super) name: &'src str,
    /// The line of its `def` (or first statement).
    pub(super) line: usize,
    /// Its statements.
    pub(super) body: &'ast [Stmt<'src, A>],
    /// What runs first (`setUp`, module-level assignments).
    pub(super) prologue: Vec<&'ast [Stmt<'src, A>]>,
    /// What runs last (`tearDown`).
    pub(super) epilogue: Vec<&'ast [Stmt<'src, A>]>,
    /// Its parameter rows.
    pub(super) cases: Option<Cases<'ast>>,
    /// `SB(...)` as written, for a comment.
    pub(super) sb_args: Option<String>,
    /// Names, besides `self` and `sb`, that mean the browser.
    pub(super) receivers: Vec<&'src str>,
    /// It drives the pure CDP engine.
    pub(super) cdp: bool,
    /// Marked `@pytest.mark.expected_failure` or `@pytest.mark.xfail`.
    pub(super) expected_failure: bool,
}

/// A helper method defined on a `BaseCase` class, translated into a module `async fn`.
pub(super) struct HelperUnit<'ast, 'src, A: Allocator> {
    /// Python method name.
    pub(super) name: &'src str,
    /// Line of its `def`.
    pub(super) line: usize,
    /// Non-receiver parameter names.
    pub(super) params: Vec<&'src str>,
    /// Inferred parameter types.
    pub(super) param_tys: Vec<Ty>,
    /// Its body statements (docstring stripped).
    pub(super) body: &'ast [Stmt<'src, A>],
    /// Whether the helper drives pure CDP (`Page`) instead of `BaseCase`.
    pub(super) cdp: bool,
}

/// What the module holds.
pub(super) struct Found<'ast, 'src, A: Allocator> {
    /// The module docstring.
    pub(super) doc: Option<&'ast str>,
    /// The helper methods.
    pub(super) helpers: Vec<HelperUnit<'ast, 'src, A>>,
    /// The tests.
    pub(super) units: Vec<Unit<'ast, 'src, A>>,
    /// What was not converted at module level: line and reason.
    pub(super) todos: Vec<(usize, String)>,
}

/// Finds the tests in the statements of a module without cloning AST subtrees.
pub(super) fn discover<'ast, 'src, A: Allocator>(
    stmts: &'ast [Stmt<'src, A>],
) -> Found<'ast, 'src, A> {
    let mut found = Found {
        doc: None,
        helpers: Vec::new(),
        units: Vec::new(),
        todos: Vec::new(),
    };
    let mut rest = stmts;
    if let Some(first) = stmts.first()
        && let StmtKind::Expr(Expr::Str(text)) = &first.kind
    {
        found.doc = Some(text.as_ref());
        rest = &stmts[1..];
    }
    let mut loose: Vec<&'ast Stmt<'src, A>> = Vec::new();
    for stmt in rest {
        match &stmt.kind {
            StmtKind::Import(_) | StmtKind::Pass => {}
            StmtKind::Expr(Expr::Call(func, _)) if func.dotted_eq(&["BaseCase", "main"]) => {}
            StmtKind::If { test, .. } if is_main_check(test) => {}
            StmtKind::ClassDef(class) => class_units(class, &mut found),
            StmtKind::FuncDef(def) => function_unit(def, stmt.line, &mut found),
            StmtKind::With { items, body } if sb_context(items).is_some() => {
                let (args, receiver) = sb_context(items).unwrap_or_default();
                found.units.push(script_unit(
                    "",
                    stmt.line,
                    body.as_slice(),
                    Some(args),
                    receiver,
                ));
            }
            _ => loose.push(stmt),
        }
    }
    attach_loose(&loose, rest, &mut found);
    found
}

/// Statements outside any test: a script of their own when nothing else is a
/// test, else constants for every test.
fn attach_loose<'ast, 'src, A: Allocator>(
    loose: &[&'ast Stmt<'src, A>],
    rest: &'ast [Stmt<'src, A>],
    found: &mut Found<'ast, 'src, A>,
) {
    if loose.is_empty() {
        return;
    }
    if found.units.is_empty() {
        let line = loose.first().map_or(1, |stmt| stmt.line);
        if let (body, Some(args), receiver) = unwrap_sb_with(rest) {
            found
                .units
                .push(script_unit("", line, body, Some(args), receiver));
        } else {
            found
                .units
                .push(script_unit("", line, rest, None, Vec::new()));
        }
        return;
    }
    let mut constants: Vec<&'ast [Stmt<'src, A>]> = Vec::new();
    for &stmt in loose {
        match &stmt.kind {
            StmtKind::Assign { .. } | StmtKind::AnnAssign { .. } => {
                constants.push(std::slice::from_ref(stmt));
            }
            _ => found.todos.push((
                stmt.line,
                "this statement outside a test is not converted".to_owned(),
            )),
        }
    }
    for unit in &mut found.units {
        let mut prologue = constants.clone();
        prologue.append(&mut unit.prologue);
        unit.prologue = prologue;
    }
}

/// `if __name__ == "__main__"`.
fn is_main_check<A: Allocator>(test: &Expr<'_, A>) -> bool {
    match test {
        Expr::Binary(left, BinOp::Eq, right) => {
            let is_name =
                |expr: &Expr<'_, A>| matches!(expr, Expr::Name(name) if *name == "__name__");
            let is_main =
                |expr: &Expr<'_, A>| matches!(expr, Expr::Str(text) if text == "__main__");
            (is_name(left) && is_main(right)) || (is_name(right) && is_main(left))
        }
        _ => false,
    }
}

/// `SB(...) as sb`: the call as written and the name it binds.
fn sb_context<'src, A: Allocator>(
    items: &[(Expr<'src, A>, Option<Expr<'src, A>>)],
) -> Option<(String, Vec<&'src str>)> {
    let [(context @ Expr::Call(func, _), target)] = items else {
        return None;
    };
    let is_context_manager = match &**func {
        Expr::Name(name) => {
            *name == "SB"
                || *name == "Driver"
                || *name == "sync_playwright"
                || *name == "async_playwright"
        }
        Expr::Attr(_, attr) => *attr == "sync_playwright" || *attr == "async_playwright",
        _ => false,
    };
    if !is_context_manager {
        return None;
    }
    let mut receivers: Vec<&'src str> = Vec::with_capacity(6);
    if let Some(Expr::Name(name)) = target {
        receivers.push(*name);
    }
    receivers.extend_from_slice(&["page", "sb", "browser", "context", "p"]);
    Some((py_repr(context), receivers))
}

/// A body that is one `with SB(...)` block gives that block's statements.
fn unwrap_sb_with<'ast, 'src, A: Allocator>(
    stmts: &'ast [Stmt<'src, A>],
) -> (&'ast [Stmt<'src, A>], Option<String>, Vec<&'src str>) {
    let mut only = None;
    for stmt in stmts {
        if !matches!(stmt.kind, StmtKind::Pass | StmtKind::Import(_)) {
            if only.is_some() {
                return (stmts, None, Vec::new());
            }
            only = Some(stmt);
        }
    }
    if let Some(stmt) = only
        && let StmtKind::With { items, body } = &stmt.kind
        && let Some((args, receivers)) = sb_context(items)
    {
        return (body.as_slice(), Some(args), receivers);
    }
    (stmts, None, Vec::new())
}

fn script_unit<'ast, 'src, A: Allocator>(
    name: &'src str,
    line: usize,
    body: &'ast [Stmt<'src, A>],
    sb_args: Option<String>,
    receivers: Vec<&'src str>,
) -> Unit<'ast, 'src, A> {
    let cdp = uses_cdp(body);
    Unit {
        name,
        line,
        body,
        prologue: Vec::new(),
        epilogue: Vec::new(),
        cases: None,
        sb_args,
        receivers,
        cdp,
        expected_failure: false,
    }
}

/// The test methods of a class, with its `setUp` and `tearDown`.
fn class_units<'ast, 'src, A: Allocator>(
    class: &'ast ClassDef<'src, A>,
    found: &mut Found<'ast, 'src, A>,
) {
    let mut prologue: Vec<&'ast [Stmt<'src, A>]> = Vec::new();
    let mut epilogue: Vec<&'ast [Stmt<'src, A>]> = Vec::new();
    for stmt in &class.body {
        if let StmtKind::FuncDef(def) = &stmt.kind {
            match def.name {
                "setUp" | "setup" | "setup_method" => prologue.push(def.body.as_slice()),
                "tearDown" | "teardown" | "teardown_method" => epilogue.push(def.body.as_slice()),
                _ => {}
            }
        }
    }

    let mut class_cdp = false;
    let first_unit = found.units.len();
    for stmt in &class.body {
        match &stmt.kind {
            StmtKind::FuncDef(def) if def.name.starts_with("test") => {
                let mut unit = method_unit(def, stmt.line, found);
                if let Some(unit) = unit.as_mut() {
                    unit.prologue = prologue.clone();
                    unit.epilogue = epilogue.clone();
                    class_cdp |= unit.cdp;
                }
                if let Some(unit) = unit {
                    found.units.push(unit);
                }
            }
            StmtKind::FuncDef(def)
                if !matches!(
                    def.name,
                    "setUp"
                        | "setup"
                        | "setup_method"
                        | "tearDown"
                        | "teardown"
                        | "teardown_method"
                ) =>
            {
                if let Some(helper) = helper_unit(def, stmt.line, &class.body) {
                    found.helpers.push(helper);
                } else {
                    found.todos.push((
                        stmt.line,
                        format!("the helper method '{}' needs manual migration", def.name),
                    ));
                }
            }
            StmtKind::Assign { .. } | StmtKind::AnnAssign { .. } => found.todos.push((
                stmt.line,
                format!("the class attribute in '{}' is not converted", class.name),
            )),
            _ => {}
        }
    }
    if class_cdp {
        for helper in &mut found.helpers {
            helper.cdp = true;
        }
        for unit in &mut found.units[first_unit..] {
            unit.cdp = true;
        }
    }
}

fn helper_unit<'ast, 'src, A: Allocator>(
    def: &'ast FuncDef<'src, A>,
    line: usize,
    class_stmts: &'ast [Stmt<'src, A>],
) -> Option<HelperUnit<'ast, 'src, A>> {
    if !def.decorators.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    for (idx, param) in def.params.iter().enumerate() {
        if idx == 0 && (param.name == "self" || param.name == "sb") {
            continue;
        }
        if param.starred || param.default.is_some() || param.name == "self" || param.name == "sb" {
            return None;
        }
        params.push(param.name);
    }
    let body = strip_docstring(def.body.as_slice());
    let param_tys = infer_helper_param_tys(class_stmts, def.name, params.len());
    let cdp = uses_cdp(body);
    Some(HelperUnit {
        name: def.name,
        line,
        params,
        param_tys,
        body,
        cdp,
    })
}

fn infer_helper_param_tys<A: Allocator>(
    stmts: &[Stmt<'_, A>],
    name: &str,
    count: usize,
) -> Vec<Ty> {
    let mut inferred = vec![None; count];
    for stmt in stmts {
        scan_stmt_calls(stmt, name, &mut inferred);
    }
    inferred
        .into_iter()
        .map(|ty| ty.unwrap_or(Ty::Str))
        .collect()
}

fn scan_stmt_calls<A: Allocator>(stmt: &Stmt<'_, A>, name: &str, inferred: &mut [Option<Ty>]) {
    match &stmt.kind {
        StmtKind::Expr(expr) | StmtKind::Return(Some(expr)) => {
            scan_expr_calls(expr, name, inferred);
        }
        StmtKind::Assign { value, .. }
        | StmtKind::AnnAssign {
            value: Some(value), ..
        }
        | StmtKind::AugAssign { value, .. } => scan_expr_calls(value, name, inferred),
        StmtKind::Assert { test, .. } => scan_expr_calls(test, name, inferred),
        StmtKind::If { test, body, orelse } | StmtKind::While { test, body, orelse } => {
            scan_expr_calls(test, name, inferred);
            for inner in body.iter().chain(orelse.iter()) {
                scan_stmt_calls(inner, name, inferred);
            }
        }
        StmtKind::For {
            iter, body, orelse, ..
        } => {
            scan_expr_calls(iter, name, inferred);
            for inner in body.iter().chain(orelse.iter()) {
                scan_stmt_calls(inner, name, inferred);
            }
        }
        StmtKind::FuncDef(def) => {
            for inner in &def.body {
                scan_stmt_calls(inner, name, inferred);
            }
        }
        StmtKind::With { body, .. } => {
            for inner in body {
                scan_stmt_calls(inner, name, inferred);
            }
        }
        _ => {}
    }
}

fn scan_expr_calls<A: Allocator>(expr: &Expr<'_, A>, name: &str, inferred: &mut [Option<Ty>]) {
    if let Expr::Call(func, args) = expr
        && let Expr::Attr(base, method) = &**func
        && matches!(&**base, Expr::Name(r) if *r == "self" || *r == "sb")
        && *method == name
        && args.len() == inferred.len()
    {
        for (idx, arg) in args.iter().enumerate() {
            if let super::ast::Arg::Pos(val) = arg
                && inferred[idx].is_none()
            {
                inferred[idx] = infer_arg_ty(val);
            }
        }
    }
    match expr {
        Expr::Call(func, args) => {
            scan_expr_calls(func, name, inferred);
            for arg in args {
                match arg {
                    super::ast::Arg::Pos(val) | super::ast::Arg::Kw(_, val) => {
                        scan_expr_calls(val, name, inferred);
                    }
                    super::ast::Arg::Spread(_) => {}
                }
            }
        }
        Expr::Attr(inner, _) | Expr::Unary(_, inner) => scan_expr_calls(inner, name, inferred),
        Expr::Binary(l, _, r) => {
            scan_expr_calls(l, name, inferred);
            scan_expr_calls(r, name, inferred);
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                scan_expr_calls(item, name, inferred);
            }
        }
        _ => {}
    }
}

fn infer_arg_ty<A: Allocator>(expr: &Expr<'_, A>) -> Option<Ty> {
    match expr {
        Expr::Str(_) | Expr::FStr(_) => Some(Ty::Str),
        Expr::Bool(_) => Some(Ty::Bool),
        Expr::Num { float: true, .. } => Some(Ty::Float),
        Expr::Num { float: false, .. } => Some(Ty::Int),
        _ => None,
    }
}

/// A test method as a unit.
fn method_unit<'ast, 'src, A: Allocator>(
    def: &'ast FuncDef<'src, A>,
    line: usize,
    found: &mut Found<'ast, 'src, A>,
) -> Option<Unit<'ast, 'src, A>> {
    let params: Vec<&'src str> = def
        .params
        .iter()
        .filter(|param| !param.starred)
        .map(|param| param.name)
        .filter(|name| *name != "self" && *name != "sb" && *name != "driver")
        .collect();
    let cases = match cases_of(&def.decorators, &params) {
        Ok(cases) => cases,
        Err(message) => {
            found
                .todos
                .push((line, format!("test '{}': {message}", def.name)));
            return None;
        }
    };
    let mut expected_failure = false;
    for decorator in &def.decorators {
        if is_expected_failure(decorator) {
            expected_failure = true;
        } else if !is_parameterization(decorator) {
            found.todos.push((
                line,
                format!("the decorator @{} is not converted", py_repr(decorator)),
            ));
        }
    }
    let body = strip_docstring(def.body.as_slice());
    let cdp = uses_cdp(body);
    Some(Unit {
        name: def.name,
        line,
        body,
        prologue: Vec::new(),
        epilogue: Vec::new(),
        cases,
        sb_args: None,
        receivers: Vec::new(),
        cdp,
        expected_failure,
    })
}

/// A function outside a class: a test, a script, or a helper.
fn function_unit<'ast, 'src, A: Allocator>(
    def: &'ast FuncDef<'src, A>,
    line: usize,
    found: &mut Found<'ast, 'src, A>,
) {
    let is_test = def.name.starts_with("test");
    let (body, sb_args, receivers) = unwrap_sb_with(def.body.as_slice());
    let makes_browser = sb_args.is_some() || uses_cdp(body);
    if !is_test && !makes_browser {
        found.todos.push((
            line,
            format!("the function '{}' needs manual migration", def.name),
        ));
        return;
    }
    let mut unit = if is_test {
        match method_unit(def, line, found) {
            Some(unit) => unit,
            None => return,
        }
    } else {
        let stripped = strip_docstring(body);
        script_unit(def.name, line, stripped, sb_args.clone(), receivers.clone())
    };
    if is_test && sb_args.is_some() {
        unit.body = body;
        let is_playwright = sb_args
            .as_ref()
            .is_some_and(|args| args.contains("playwright"))
            || uses_cdp(unit.body);
        if is_playwright {
            unit.sb_args = None;
            unit.cdp = true;
        } else {
            unit.sb_args = sb_args;
            unit.cdp = uses_cdp(unit.body);
        }
    }
    unit.receivers.extend(receivers);
    found.units.push(unit);
}

/// Returns `body` without a leading docstring statement.
fn strip_docstring<'ast, 'src, A: Allocator>(body: &'ast [Stmt<'src, A>]) -> &'ast [Stmt<'src, A>] {
    if matches!(
        body.first().map(|stmt| &stmt.kind),
        Some(StmtKind::Expr(Expr::Str(_)))
    ) {
        &body[1..]
    } else {
        body
    }
}

/// Whether a decorator makes rows of cases.
fn is_parameterization<A: Allocator>(decorator: &Expr<'_, A>) -> bool {
    let Expr::Call(func, _) = decorator else {
        return false;
    };
    func.dotted_eq(&["parameterized", "expand"])
        || func.dotted_eq(&["pytest", "mark", "parametrize"])
}

/// Whether a decorator marks the test as expected to fail (`@pytest.mark.expected_failure` or `@pytest.mark.xfail`).
fn is_expected_failure<A: Allocator>(decorator: &Expr<'_, A>) -> bool {
    let target = match decorator {
        Expr::Call(func, _) => &**func,
        other => other,
    };
    target.dotted_eq(&["pytest", "mark", "expected_failure"])
        || target.dotted_eq(&["pytest", "mark", "xfail"])
}

/// The rows of `@parameterized.expand([...])` or
/// `@pytest.mark.parametrize("names", [...])`.
fn cases_of<'ast, 'src, A: Allocator>(
    decorators: &'ast [Expr<'src, A>],
    params: &[&'ast str],
) -> Result<Option<Cases<'ast>>, String> {
    for decorator in decorators {
        if !is_parameterization(decorator) {
            continue;
        }
        let Expr::Call(func, args) = decorator else {
            continue;
        };
        let pytest = func.dotted_eq(&["pytest", "mark", "parametrize"]);
        let positional: Vec<&'ast Expr<'src, A>> = args
            .iter()
            .filter_map(|arg| match arg {
                super::ast::Arg::Pos(value) => Some(value),
                _ => None,
            })
            .collect();
        let (names, table) = if pytest {
            let [names, table, ..] = positional.as_slice() else {
                return Err("the parametrize call is not read".to_owned());
            };
            let names: Vec<&'ast str> = match names {
                Expr::Str(text) => text.split(',').map(str::trim).collect(),
                Expr::List(items) | Expr::Tuple(items) => items
                    .iter()
                    .filter_map(|item| match item {
                        Expr::Str(text) => Some(text.as_ref()),
                        _ => None,
                    })
                    .collect(),
                _ => return Err("the parametrize names are not read".to_owned()),
            };
            (names, *table)
        } else {
            let [table, ..] = positional.as_slice() else {
                return Err("the parameterized.expand call is not read".to_owned());
            };
            (params.to_vec(), *table)
        };
        let (Expr::List(rows) | Expr::Tuple(rows)) = table else {
            return Err("the cases are not a list written out".to_owned());
        };
        return build_cases(names, rows).map(Some);
    }
    Ok(None)
}

/// The Rust literal and type of a case value.
fn case_literal<A: Allocator>(expr: &Expr<'_, A>) -> Option<(String, Ty, &'static str)> {
    match expr {
        Expr::Str(text) => Some((format!("{text:?}"), Ty::Str, "&str")),
        Expr::Num { text, float: false } => Some((text.as_ref().to_owned(), Ty::Int, "i64")),
        Expr::Num { text, float: true } => Some((text.as_ref().to_owned(), Ty::Float, "f64")),
        Expr::Bool(value) => Some((value.to_string(), Ty::Bool, "bool")),
        Expr::Unary(super::ast::UnOp::Neg, inner) => {
            let (code, ty, rust) = case_literal(inner)?;
            matches!(ty, Ty::Int | Ty::Float).then(|| (format!("-{code}"), ty, rust))
        }
        _ => None,
    }
}

fn build_cases<'ast, 'src, A: Allocator>(
    names: Vec<&'ast str>,
    rows: &'ast [Expr<'src, A>],
) -> Result<Cases<'ast>, String> {
    let mut table: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    let mut types: Vec<Ty> = Vec::new();
    let mut rust_types: Vec<&'static str> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let cells: Vec<&Expr<'src, A>> = match row {
            Expr::List(items) | Expr::Tuple(items) if names.len() != 1 || items.len() == 1 => {
                items.iter().collect()
            }
            single => vec![single],
        };
        if cells.len() != names.len() {
            return Err(format!(
                "case {} has {} values for {} parameters",
                index + 1,
                cells.len(),
                names.len()
            ));
        }
        let mut literals = Vec::with_capacity(cells.len());
        for (column, cell) in cells.into_iter().enumerate() {
            let Some((code, ty, rust)) = case_literal(cell) else {
                return Err("a case value is not a literal".to_owned());
            };
            if index == 0 {
                types.push(ty);
                rust_types.push(rust);
            } else if types.get(column) != Some(&ty) {
                return Err("the cases mix types in one column".to_owned());
            }
            literals.push(code);
        }
        table.push(literals);
    }
    if table.is_empty() {
        return Err("there are no cases".to_owned());
    }
    Ok(Cases {
        names,
        types,
        rust_types,
        rows: table,
    })
}

/// Whether the statements make a pure CDP browser or call CDP Mode.
pub(super) fn uses_cdp<A: Allocator>(stmts: &[Stmt<'_, A>]) -> bool {
    let mut found = false;
    visit_stmts(stmts, &mut |expr| match expr {
        Expr::Call(func, _) => {
            if is_chrome_constructor(expr)
                || is_playwright_launch(expr)
                || is_playwright_new_page(expr)
            {
                found = true;
            }
            if matches!(&**func, Expr::Attr(_, method) if *method == "activate_cdp_mode" || *method == "new_page" || *method == "newPage")
            {
                found = true;
            }
            if matches!(&**func, Expr::Name(name) if *name == "sync_playwright" || *name == "async_playwright")
            {
                found = true;
            }
            if matches!(&**func, Expr::Attr(_, attr) if *attr == "sync_playwright" || *attr == "async_playwright")
            {
                found = true;
            }
        }
        Expr::Attr(base, name)
            if (*name == "cdp" || *name == "chromium") && matches!(&**base, Expr::Name(_)) =>
        {
            found = true;
        }
        _ => {}
    });
    found
}

/// Calls `visit` on every expression of the statements, outermost first.
fn visit_stmts<'src, A: Allocator>(stmts: &[Stmt<'src, A>], visit: &mut dyn FnMut(&Expr<'src, A>)) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Expr(expr) => visit_expr(expr, visit),
            StmtKind::Assign { targets, value } => {
                for target in targets {
                    visit_expr(target, visit);
                }
                visit_expr(value, visit);
            }
            StmtKind::AugAssign { target, value, .. } => {
                visit_expr(target, visit);
                visit_expr(value, visit);
            }
            StmtKind::AnnAssign { target, value } => {
                visit_expr(target, visit);
                if let Some(value) = value {
                    visit_expr(value, visit);
                }
            }
            StmtKind::Return(Some(value)) | StmtKind::Raise(Some(value)) => {
                visit_expr(value, visit);
            }
            StmtKind::Assert { test, message } => {
                visit_expr(test, visit);
                if let Some(message) = message {
                    visit_expr(message, visit);
                }
            }
            StmtKind::If { test, body, orelse } | StmtKind::While { test, body, orelse } => {
                visit_expr(test, visit);
                visit_stmts(body, visit);
                visit_stmts(orelse, visit);
            }
            StmtKind::For {
                target,
                iter,
                body,
                orelse,
            } => {
                visit_expr(target, visit);
                visit_expr(iter, visit);
                visit_stmts(body, visit);
                visit_stmts(orelse, visit);
            }
            StmtKind::Try {
                body,
                handlers,
                orelse,
                finalbody,
            } => {
                visit_stmts(body, visit);
                for handler in handlers {
                    visit_stmts(&handler.body, visit);
                }
                visit_stmts(orelse, visit);
                visit_stmts(finalbody, visit);
            }
            StmtKind::With { items, body } => {
                for (context, target) in items {
                    visit_expr(context, visit);
                    if let Some(target) = target {
                        visit_expr(target, visit);
                    }
                }
                visit_stmts(body, visit);
            }
            StmtKind::FuncDef(def) => visit_stmts(&def.body, visit),
            StmtKind::ClassDef(class) => visit_stmts(&class.body, visit),
            _ => {}
        }
    }
}

fn visit_expr<'src, A: Allocator>(expr: &Expr<'src, A>, visit: &mut dyn FnMut(&Expr<'src, A>)) {
    visit(expr);
    match expr {
        Expr::Attr(base, _) => visit_expr(base, visit),
        Expr::Call(func, args) => {
            visit_expr(func, visit);
            for arg in args {
                match arg {
                    super::ast::Arg::Pos(value) | super::ast::Arg::Kw(_, value) => {
                        visit_expr(value, visit);
                    }
                    super::ast::Arg::Spread(_) => {}
                }
            }
        }
        Expr::Index(lhs, rhs) | Expr::Binary(lhs, _, rhs) => {
            visit_expr(lhs, visit);
            visit_expr(rhs, visit);
        }
        Expr::Unary(_, operand) => visit_expr(operand, visit),
        Expr::IfExp(cond, then_expr, else_expr) => {
            visit_expr(cond, visit);
            visit_expr(then_expr, visit);
            visit_expr(else_expr, visit);
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                visit_expr(item, visit);
            }
        }
        Expr::Dict(pairs) => {
            for (key, value) in pairs {
                visit_expr(key, visit);
                visit_expr(value, visit);
            }
        }
        Expr::FStr(parts) => {
            for part in parts {
                if let super::ast::FPart::Expr(value) = part {
                    visit_expr(value, visit);
                }
            }
        }
        _ => {}
    }
}

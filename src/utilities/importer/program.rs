//! Finding the tests in a file: `test()` and `it()` calls inside `describe()`
//! groups with their hooks, pytest functions, and scripts (an async IIFE, a
//! `main()` the file calls, codegen's `run(playwright)`, or top-level code).
//!
//! The result is a list of cases, each with the statements to translate in
//! order (setup: the declarations and `before` hooks of its groups; body;
//! teardown: the `after` hooks), plus the statements outside any test that
//! become file-level placeholder comments.

use std::borrow::{Borrow, Cow};
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::rc::Rc;

use super::parser::{Arg, Expr, FnBody, Function, Pattern, Stmt, StmtKind};
use super::translate::Obj;

/// A statement borrowed from the parsed AST, or a synthetic expression statement
/// created for an expression-bodied arrow function (`() => expr`).
#[derive(Debug)]
pub(super) enum StmtRef<'a> {
    Borrowed(&'a Stmt),
    Owned(Rc<Stmt>),
}

impl StmtRef<'_> {
    fn share(&self) -> Self {
        match self {
            Self::Borrowed(stmt) => Self::Borrowed(stmt),
            Self::Owned(stmt) => Self::Owned(Rc::clone(stmt)),
        }
    }
}

impl Deref for StmtRef<'_> {
    type Target = Stmt;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(stmt) => stmt,
            Self::Owned(stmt) => stmt,
        }
    }
}

impl Borrow<Stmt> for StmtRef<'_> {
    fn borrow(&self) -> &Stmt {
        self
    }
}

/// How a test gets its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageBinding<'a> {
    /// A fixture parameter with this name (`async ({ page }) =>`, `def test_x(page)`).
    Name(&'a str),
    /// A global `page` (jest-puppeteer, jest-playwright).
    Global,
    /// The code opens it (`browser.newPage()`).
    Opened,
}

/// One test to generate.
#[derive(Debug)]
pub(super) struct Case<'a> {
    /// The group titles and the test title; empty for a script.
    pub(super) title: Vec<&'a str>,
    /// Why it is ignored, if the source skipped it.
    pub(super) skip: Option<Cow<'a, str>>,
    pub(super) page: PageBinding<'a>,
    /// Other names to bind first: fixtures such as `context`, or a script
    /// function's `playwright` parameter.
    pub(super) objects: Vec<(&'a str, Obj)>,
    pub(super) setup: Vec<StmtRef<'a>>,
    pub(super) body: Vec<StmtRef<'a>>,
    pub(super) teardown: Vec<StmtRef<'a>>,
}

/// The cases of a file and its statements outside any test.
#[derive(Debug, Default)]
pub(super) struct Structure<'a> {
    pub(super) cases: Vec<Case<'a>>,
    pub(super) todos: Vec<(&'a Stmt, String)>,
}

/// What a top-level or group-level statement is.
enum Role<'a> {
    Test {
        title: Option<&'a str>,
        func: Option<&'a Function>,
        skip: Option<String>,
    },
    Describe {
        title: Option<&'a str>,
        func: Option<&'a Function>,
        skip: Option<String>,
    },
    Before(Option<&'a Function>),
    After(Option<&'a Function>),
    /// Configuration that means nothing for the generated test.
    Dropped,
    /// `test.use(...)`.
    Use,
    Other,
}

/// `a.b.c` as `("a", ["b", "c"])`.
fn member_path(expr: &Expr) -> Option<(&str, Vec<&str>)> {
    let mut props = Vec::new();
    let mut current = expr;
    loop {
        match current {
            Expr::Member { object, property } => {
                props.push(property.as_str());
                current = object;
            }
            Expr::Ident(name) => {
                props.reverse();
                return Some((name.as_str(), props));
            }
            _ => return None,
        }
    }
}

fn last_function(args: &[Arg]) -> Option<&Function> {
    args.iter().rev().find_map(|arg| match arg {
        Arg::Pos(Expr::Function(func)) => Some(func.as_ref()),
        _ => None,
    })
}

fn title_of(args: &[Arg]) -> Option<&str> {
    match args.first() {
        Some(Arg::Pos(Expr::Str(title))) => Some(title.as_str()),
        _ => None,
    }
}

fn role(stmt: &Stmt) -> Role<'_> {
    let StmtKind::Expr(expr) = &stmt.kind else {
        return Role::Other;
    };
    let expr = match expr {
        Expr::Await(inner) => inner.as_ref(),
        other => other,
    };
    let Expr::Call { callee, args } = expr else {
        return Role::Other;
    };
    let Some((root, props)) = member_path(callee) else {
        return Role::Other;
    };
    let first = props.first().copied();
    let skipped = props.iter().any(|p| matches!(*p, "skip" | "fixme"));
    let skip_reason = |what: &str| skipped.then(|| format!("skipped with {what} in the source"));
    let func = last_function(args);
    let title = title_of(args);
    match (root, first) {
        ("test", Some("describe")) => {
            if props.contains(&"configure") {
                Role::Dropped
            } else {
                Role::Describe {
                    title,
                    func,
                    skip: skip_reason("test.describe.skip"),
                }
            }
        }
        ("test", Some("beforeEach" | "beforeAll")) => Role::Before(func),
        ("test", Some("afterEach" | "afterAll")) => Role::After(func),
        ("test", Some("use")) => Role::Use,
        ("test", Some("setTimeout" | "slow")) if func.is_none() => Role::Dropped,
        (
            "test" | "it" | "specify",
            None | Some("only" | "skip" | "fixme" | "fail" | "slow" | "concurrent"),
        ) => {
            if root == "test" && first == Some("fail") {
                return Role::Test {
                    title,
                    func,
                    skip: Some("test.fail in the source: it is expected to fail".to_owned()),
                };
            }
            Role::Test {
                title,
                func,
                skip: skip_reason(&format!("{root}.skip")),
            }
        }
        ("xit" | "xtest" | "xspecify", _) => Role::Test {
            title,
            func,
            skip: Some(format!("skipped with {root} in the source")),
        },
        ("fit", _) => Role::Test {
            title,
            func,
            skip: None,
        },
        ("describe" | "context" | "suite" | "fdescribe", _) => Role::Describe {
            title,
            func,
            skip: skip_reason("describe.skip"),
        },
        ("xdescribe" | "xcontext", _) => Role::Describe {
            title,
            func,
            skip: Some(format!("skipped with {root} in the source")),
        },
        ("beforeEach" | "beforeAll" | "before", None) => Role::Before(func),
        ("afterEach" | "afterAll" | "after", None) => Role::After(func),
        ("jest", Some("setTimeout" | "retryTimes"))
        | ("this", Some("timeout" | "retries" | "slow")) => Role::Dropped,
        _ => Role::Other,
    }
}

/// The statements of a function body; an expression body becomes one statement.
fn body_of<'a>(func: &'a Function, line: usize) -> Vec<StmtRef<'a>> {
    match &func.body {
        FnBody::Block(stmts) => stmts.iter().map(StmtRef::Borrowed).collect(),
        FnBody::Expr(expr) => vec![StmtRef::Owned(Rc::new(Stmt {
            line,
            start: func.start,
            end: func.end,
            kind: StmtKind::Expr(expr.as_ref().clone()),
        }))],
    }
}

/// Whether the file declares a variable named `page` (mocha's `let page;`),
/// in which case tests without a fixture use that one, not a global.
fn declares_page(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match &stmt.kind {
        StmtKind::Decl(declarators) => declarators.iter().any(|d| match &d.pattern {
            Pattern::Name(name) => name == "page",
            Pattern::Destructure(names) => names.iter().any(|n| n == "page"),
        }),
        _ => match role(stmt) {
            Role::Describe {
                func: Some(func), ..
            } => match &func.body {
                FnBody::Block(inner) => declares_page(inner),
                FnBody::Expr(_) => false,
            },
            _ => false,
        },
    })
}

/// Whether the surrounding scope already binds `page` locally (`let page;`).
#[derive(Clone, Copy, Eq, PartialEq)]
enum PageScope {
    DeclaredInGroup,
    NotDeclared,
}

/// The page binding and the other fixtures of a test function.
fn fixtures<'a>(
    func: &'a Function,
    page_scope: PageScope,
) -> (PageBinding<'a>, Vec<(&'a str, Obj)>) {
    let mut objects = Vec::new();
    let mut page = None;
    for param in &func.params {
        let names: Vec<&'a str> = match &param.name {
            Some(name) => vec![name.as_str()],
            None => param.fields.iter().map(String::as_str).collect(),
        };
        for name in names {
            match name {
                "page" => page = Some(PageBinding::Name(name)),
                "context" => objects.push((name, Obj::Context)),
                "browser" => objects.push((name, Obj::Browser)),
                "playwright" => objects.push((name, Obj::Launcher)),
                _ => {}
            }
        }
    }
    let page = page.unwrap_or(
        if func.params.is_empty() && page_scope == PageScope::NotDeclared {
            PageBinding::Global
        } else {
            PageBinding::Opened
        },
    );
    (page, objects)
}

#[derive(Default)]
struct Group<'a> {
    titles: Vec<&'a str>,
    setup: Vec<StmtRef<'a>>,
    teardown_scopes: Vec<Vec<StmtRef<'a>>>,
    skip: Option<String>,
}

fn push_todo<'a>(out: &mut Structure<'a>, stmt: &'a Stmt, reason: impl Into<String>) {
    out.todos.push((stmt, reason.into()));
}

/// The structure of a JavaScript or TypeScript file.
pub(super) fn js(stmts: &[Stmt]) -> Structure<'_> {
    let mut out = Structure::default();
    let has_tests = stmts
        .iter()
        .any(|stmt| matches!(role(stmt), Role::Test { .. } | Role::Describe { .. }));
    if has_tests {
        let page_scope = if declares_page(stmts) {
            PageScope::DeclaredInGroup
        } else {
            PageScope::NotDeclared
        };
        let mut group = Group::default();
        walk_group(stmts, &mut group, page_scope, &mut out);
    } else {
        js_script(stmts, &mut out);
    }
    out
}

fn walk_group<'a>(
    stmts: &'a [Stmt],
    group: &mut Group<'a>,
    page_scope: PageScope,
    out: &mut Structure<'a>,
) {
    // Hooks apply to every test of their group, wherever they are written,
    // so they are gathered first. Inner teardown runs before outer teardown.
    let setup_len = group.setup.len();
    let mut teardown = Vec::new();
    for stmt in stmts {
        match role(stmt) {
            Role::Before(Some(func)) => group.setup.extend(body_of(func, stmt.line)),
            Role::After(Some(func)) => teardown.extend(body_of(func, stmt.line)),
            Role::Use => group.setup.push(StmtRef::Borrowed(stmt)),
            Role::Other => match &stmt.kind {
                StmtKind::Decl(_) | StmtKind::Assign { .. } | StmtKind::Ignored => {
                    group.setup.push(StmtRef::Borrowed(stmt));
                }
                _ => {}
            },
            _ => {}
        }
    }
    group.teardown_scopes.push(teardown);
    for stmt in stmts {
        match role(stmt) {
            Role::Test { title, func, skip } => {
                let (Some(title), Some(func)) = (title, func) else {
                    push_todo(
                        out,
                        stmt,
                        "a test without a literal title and a function is not converted",
                    );
                    continue;
                };
                let (page, objects) = fixtures(func, page_scope);
                let mut titles = Vec::with_capacity(group.titles.len() + 1);
                titles.extend_from_slice(&group.titles);
                titles.push(title);
                out.cases.push(Case {
                    title: titles,
                    skip: skip
                        .map(Cow::Owned)
                        .or_else(|| group.skip.as_deref().map(|s| Cow::Owned(s.to_owned()))),
                    page,
                    objects,
                    setup: group.setup.iter().map(StmtRef::share).collect(),
                    body: body_of(func, stmt.line),
                    teardown: group
                        .teardown_scopes
                        .iter()
                        .rev()
                        .flat_map(|scope| scope.iter().map(StmtRef::share))
                        .collect(),
                });
            }
            Role::Describe { title, func, skip } => {
                let Some(func) = func else {
                    push_todo(
                        out,
                        stmt,
                        "a describe() without a function is not converted",
                    );
                    continue;
                };
                group.titles.push(title.unwrap_or_default());
                let replaced_skip = skip.map(|new_skip| group.skip.replace(new_skip));
                if let FnBody::Block(body) = &func.body {
                    walk_group(body, group, page_scope, out);
                }
                if let Some(prev_skip) = replaced_skip {
                    group.skip = prev_skip;
                }
                group.titles.pop();
            }
            Role::Before(None) | Role::After(None) => push_todo(
                out,
                stmt,
                "a hook whose function is not written in place is not converted",
            ),
            Role::Use | Role::Before(Some(_)) | Role::After(Some(_)) | Role::Dropped => {}
            Role::Other => match &stmt.kind {
                StmtKind::Decl(_)
                | StmtKind::Assign { .. }
                | StmtKind::Ignored
                | StmtKind::Comment(_) => {}
                StmtKind::FuncDef { name, .. } => push_todo(
                    out,
                    stmt,
                    format!("the helper function `{name}` is not converted"),
                ),
                StmtKind::Unsupported(what) => {
                    push_todo(out, stmt, format!("{what} is not converted"));
                }
                _ => push_todo(out, stmt, "a statement outside any test is not converted"),
            },
        }
    }
    group.teardown_scopes.pop();
    group.setup.truncate(setup_len);
}

/// An immediately called function: `(async () => {...})()`, also with
/// `.catch(...)`, `.then(...)` or `.finally(...)` after it.
fn iife(expr: &Expr) -> Option<&Function> {
    let expr = match expr {
        Expr::Await(inner) | Expr::Unary { operand: inner, .. } => inner.as_ref(),
        other => other,
    };
    match expr {
        Expr::Call { callee, args } if args.is_empty() => match callee.as_ref() {
            Expr::Function(func) => Some(func),
            _ => None,
        },
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Member { object, property }
                if matches!(property.as_str(), "catch" | "then" | "finally") =>
            {
                iife(object)
            }
            _ => None,
        },
        _ => None,
    }
}

/// The name of a top-level function a statement calls: `main()`,
/// `main().catch(...)`, `await run(playwright)`, `asyncio.run(main())`.
fn called_function(expr: &Expr) -> Option<&str> {
    let expr = match expr {
        Expr::Await(inner) => inner.as_ref(),
        other => other,
    };
    let Expr::Call { callee, args } = expr else {
        return None;
    };
    match callee.as_ref() {
        Expr::Ident(name) => Some(name.as_str()),
        Expr::Member { object, property } => match (object.as_ref(), property.as_str()) {
            (Expr::Ident(module), "run") if module == "asyncio" => match args.as_slice() {
                [Arg::Pos(inner)] => called_function(inner),
                _ => None,
            },
            (inner, "catch" | "then" | "finally") => called_function(inner),
            _ => None,
        },
        _ => None,
    }
}

fn js_script<'a>(stmts: &'a [Stmt], out: &mut Structure<'a>) {
    let functions: HashMap<&str, &Function> = stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::FuncDef { name, func, .. } => Some((name.as_str(), func)),
            _ => None,
        })
        .collect();
    let mut used = HashSet::new();
    let mut body = Vec::new();
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::FuncDef { .. } | StmtKind::Comment(_) => {}
            StmtKind::Expr(expr) => {
                if let Some(func) = iife(expr) {
                    body.extend(body_of(func, stmt.line));
                } else if let Some((name, func)) = called_function(expr)
                    .and_then(|name| functions.get(name).map(|func| (name, *func)))
                {
                    if used.insert(name) {
                        body.extend(body_of(func, stmt.line));
                    }
                } else {
                    body.push(StmtRef::Borrowed(stmt));
                }
            }
            _ => body.push(StmtRef::Borrowed(stmt)),
        }
    }
    for stmt in stmts {
        if let StmtKind::FuncDef { name, .. } = &stmt.kind
            && !used.contains(name.as_str())
        {
            push_todo(
                out,
                stmt,
                format!("the helper function `{name}` is not converted"),
            );
        }
    }
    let meaningful = body
        .iter()
        .any(|stmt| !matches!(stmt.kind, StmtKind::Ignored | StmtKind::Comment(_)));
    if meaningful {
        out.cases.push(Case {
            title: Vec::new(),
            skip: None,
            page: PageBinding::Opened,
            objects: Vec::new(),
            setup: Vec::new(),
            body,
            teardown: Vec::new(),
        });
    }
}

/// Whether the statements open a page (`new_page()` / `newPage()`), looking
/// inside `with` blocks.
fn opens_page<S: Borrow<Stmt>>(stmts: &[S]) -> bool {
    stmts.iter().any(|stmt| match &stmt.borrow().kind {
        StmtKind::Assign { value, .. } => is_new_page(value),
        StmtKind::Decl(declarators) => declarators
            .iter()
            .any(|d| d.init.as_ref().is_some_and(is_new_page)),
        StmtKind::With { items, body } => {
            items.iter().any(|(item, _)| is_new_page(item)) || opens_page(body)
        }
        StmtKind::IfMain(body) => opens_page(body),
        _ => false,
    })
}

fn is_new_page(expr: &Expr) -> bool {
    let expr = match expr {
        Expr::Await(inner) => inner.as_ref(),
        other => other,
    };
    matches!(expr, Expr::Call { callee, .. }
        if matches!(callee.as_ref(), Expr::Member { property, .. } if property == "new_page" || property == "newPage"))
}

/// What a pytest decorator does to a test: skip it, or nothing; `Err` for a
/// decorator that changes the test in a way that is not converted.
fn pytest_decorator(decorator: &Expr) -> Result<Option<Cow<'_, str>>, String> {
    let (target, args) = match decorator {
        Expr::Call { callee, args } => (callee.as_ref(), args.as_slice()),
        other => (other, &[][..]),
    };
    let Some((root, props)) = member_path(target) else {
        return Err("a decorator that is not converted".to_owned());
    };
    match (root, props.as_slice()) {
        ("pytest", ["mark", "skip"]) => {
            let reason = args.iter().find_map(|arg| match arg {
                Arg::Kw(key, Expr::Str(reason)) if key == "reason" => {
                    Some(Cow::Borrowed(reason.as_str()))
                }
                Arg::Pos(Expr::Str(reason)) => Some(Cow::Borrowed(reason.as_str())),
                _ => None,
            });
            Ok(Some(reason.unwrap_or(Cow::Borrowed(
                "skipped with pytest.mark.skip in the source",
            ))))
        }
        (
            "pytest",
            [
                "mark",
                mark @ ("skipif" | "xfail" | "parametrize" | "usefixtures" | "flaky"),
            ],
        ) => Err(format!("the pytest.mark.{mark} decorator is not converted")),
        ("pytest", ["mark", ..]) => Ok(None),
        _ => Err("a decorator that is not converted".to_owned()),
    }
}

/// The structure of a Python file.
pub(super) fn python(stmts: &[Stmt]) -> Structure<'_> {
    let mut out = Structure::default();
    let functions: HashMap<&str, &Function> = stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::FuncDef { name, func, .. } => Some((name.as_str(), func)),
            _ => None,
        })
        .collect();
    let mut setup = Vec::new();
    let mut loose = Vec::new();
    let mut tests = Vec::new();
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::FuncDef {
                name,
                func,
                decorators,
            } if name.starts_with("test") => tests.push((stmt, name, func, decorators)),
            StmtKind::FuncDef { .. } | StmtKind::Comment(_) | StmtKind::Ignored => {}
            StmtKind::Assign {
                target: Expr::Ident(_),
                value: Expr::Str(_) | Expr::Num(_) | Expr::Bool(_),
            } => setup.push(stmt),
            _ => loose.push(stmt),
        }
    }
    let mut used: HashSet<&str> = HashSet::new();
    for (stmt, name, func, decorators) in &tests {
        let mut skip = None;
        for decorator in decorators.iter() {
            match pytest_decorator(decorator) {
                Ok(Some(reason)) => skip = Some(reason),
                Ok(None) => {}
                Err(reason) => push_todo(&mut out, stmt, reason),
            }
        }
        let (page, objects) = fixtures(func, PageScope::DeclaredInGroup);
        out.cases.push(Case {
            title: vec![name.as_str()],
            skip,
            page,
            objects,
            setup: setup.iter().copied().map(StmtRef::Borrowed).collect(),
            body: body_of(func, stmt.line),
            teardown: Vec::new(),
        });
        used.insert(name.as_str());
    }
    if tests.is_empty() {
        let mut objects = Vec::new();
        let loose_refs: Vec<StmtRef<'_>> = loose.iter().copied().map(StmtRef::Borrowed).collect();
        let body = resolve_entries(&loose_refs, &functions, &mut used, &mut objects, 0);
        let meaningful = body
            .iter()
            .any(|stmt| !matches!(stmt.kind, StmtKind::Ignored | StmtKind::Comment(_)));
        if meaningful {
            out.cases.push(Case {
                title: Vec::new(),
                skip: None,
                page: PageBinding::Opened,
                objects,
                setup: setup.into_iter().map(StmtRef::Borrowed).collect(),
                body,
                teardown: Vec::new(),
            });
        }
    } else {
        for stmt in loose {
            let reason = match &stmt.kind {
                StmtKind::Unsupported(what) => format!("{what} is not converted"),
                _ => "a statement outside any test is not converted".to_owned(),
            };
            out.todos.push((stmt, reason));
        }
    }
    for stmt in stmts {
        if let StmtKind::FuncDef {
            name, decorators, ..
        } = &stmt.kind
        {
            if used.contains(name.as_str()) {
                continue;
            }
            let fixture = decorators.iter().any(|d| {
                member_path(match d {
                    Expr::Call { callee, .. } => callee,
                    other => other,
                })
                .is_some_and(|(root, props)| root == "pytest" && props.first() == Some(&"fixture"))
            });
            let reason = if fixture {
                format!("the pytest fixture `{name}` is not converted")
            } else {
                format!("the helper function `{name}` is not converted")
            };
            push_todo(&mut out, stmt, reason);
        }
    }
    out
}

/// The statements a script runs: calls to the file's functions are replaced
/// by the body of the function that opens the page (codegen's `run`), and
/// functions that only call others (`main`) are followed through.
fn resolve_entries<'a>(
    stmts: &[StmtRef<'a>],
    functions: &HashMap<&'a str, &'a Function>,
    used: &mut HashSet<&'a str>,
    objects: &mut Vec<(&'a str, Obj)>,
    depth: usize,
) -> Vec<StmtRef<'a>> {
    let mut out = Vec::new();
    if depth > 16 {
        return stmts.iter().map(StmtRef::share).collect();
    }
    for stmt in stmts {
        match stmt {
            StmtRef::Borrowed(Stmt {
                kind: StmtKind::IfMain(body),
                ..
            }) => {
                let refs: Vec<StmtRef<'a>> = body.iter().map(StmtRef::Borrowed).collect();
                out.extend(resolve_entries(&refs, functions, used, objects, depth + 1));
            }
            StmtRef::Borrowed(Stmt {
                kind: StmtKind::With { body, .. },
                ..
            }) if !opens_page(body) => {
                let refs: Vec<StmtRef<'a>> = body.iter().map(StmtRef::Borrowed).collect();
                out.extend(resolve_entries(&refs, functions, used, objects, depth + 1));
            }
            other => match &other.kind {
                StmtKind::Expr(expr) => {
                    let target = called_function(expr)
                        .and_then(|name| functions.get_key_value(name).map(|(k, f)| (*k, *f)));
                    match target {
                        Some((name, func)) if !used.contains(name) => {
                            used.insert(name);
                            let body = body_of(func, other.line);
                            if opens_page(&body) {
                                for param in &func.params {
                                    if let Some(param) = &param.name {
                                        objects.push((param.as_str(), Obj::Launcher));
                                    }
                                }
                                out.extend(body);
                            } else {
                                out.extend(resolve_entries(
                                    &body,
                                    functions,
                                    used,
                                    objects,
                                    depth + 1,
                                ));
                            }
                        }
                        Some(_) => {}
                        None => out.push(other.share()),
                    }
                }
                _ => out.push(other.share()),
            },
        }
    }
    out
}

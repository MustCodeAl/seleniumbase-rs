//! Converting Python SeleniumBase tests into Rust tests.
//!
//! [`convert`] reads a Python file with a small parser ([`parse`]), finds the
//! tests in it ([`units`]: classes with test methods, `def test_*`
//! functions, `with SB(...)` blocks and scripts), and writes each as an
//! rstest fixture test, the form `sbrs mkfile` writes:
//!
//! ```text
//! #[rstest]
//! #[tokio::test]
//! async fn name(sb: Sb) -> Result<()> {
//!     sb.run(async |sb| { ... Ok(()) }).await
//! }
//! ```
//!
//! A script that drives CDP Mode (`sb_cdp.Chrome()`, `sb.cdp.*`,
//! `activate_cdp_mode()`) becomes a pure CDP test (`sb_cdp: SbCdp`, `Page`
//! and `Locator` calls).
//!
//! The Python methods and their Rust calls are in [`table`] (the `BaseCase`
//! methods) and [`cdp`] (the pure CDP calls); the tests check both against the
//! real signatures. What is not translated stays as a placeholder comment with a
//! diagnostic, so nothing is dropped silently.

mod ast;
mod cdp;
mod expr;
#[rustfmt::skip]
mod generated;
mod helpers;
mod parse;
mod stmt;
mod table;
#[cfg(test)]
mod tests;
mod tr;

pub(crate) use tr::one_line;
mod units;

use std::alloc::Allocator;
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;

use helpers::{WrittenHelper, translate_helpers, write_helper};
use tr::{Tr, rust_ident};
use units::{Cases, Unit};

use crate::common::arena::BumpArena;
use crate::utilities::importer::script_import_options::{ImportDiagnostic, ImportSeverity};

/// A converted file.
pub(crate) struct Converted {
    /// The Rust source.
    pub(crate) rust: String,
    /// What was not converted.
    pub(crate) diagnostics: Vec<ImportDiagnostic>,
}

/// One test, written.
struct Written<'src> {
    /// The Rust function name.
    name: String,
    /// The body lines: indentation level and text.
    lines: Vec<(usize, String)>,
    /// A pure CDP test.
    cdp: bool,
    /// The `sb_cdp` names its lines use.
    imports: BTreeSet<&'static str>,
    /// The cases of a parameterized test.
    cases: Option<Cases<'src>>,
    /// Marked `@pytest.mark.expected_failure` or `@pytest.mark.xfail`.
    expected_failure: bool,
}

/// Converts a Python SeleniumBase file; `test_name` names the test when the
/// file holds one.
pub(crate) fn convert(source: &str, test_name: &str) -> Converted {
    let mut diagnostics = Vec::new();
    let arena = BumpArena::<8192>::new();
    let module = match parse::parse_module_in(source, arena.allocator()) {
        Ok(module) => module,
        Err(error) => {
            let message = format!("could not read the file: {}", error.message);
            diagnostics.push(ImportDiagnostic {
                line: error.line,
                severity: ImportSeverity::Error,
                message: message.clone(),
            });
            let written = Written {
                name: fn_ident(test_name),
                lines: vec![(0, format!("// TODO(source line {}): {message}", error.line))],
                cdp: false,
                imports: BTreeSet::new(),
                cases: None,
                expected_failure: false,
            };
            return Converted {
                rust: render(None, test_name, &[], &[], &[written]),
                diagnostics,
            };
        }
    };
    let found = units::discover(&module.stmts);
    let mut todos = Vec::with_capacity(found.todos.len());
    for (line, message) in &found.todos {
        diagnostics.push(ImportDiagnostic {
            line: *line,
            severity: ImportSeverity::Warning,
            message: message.clone(),
        });
        todos.push(format!("// TODO(source line {line}): {message}"));
    }
    let mut taken = HashSet::with_capacity(found.units.len() + found.helpers.len());
    let (helpers_map, written_helpers) = translate_helpers(
        &module,
        source,
        &found.helpers,
        &mut diagnostics,
        &mut taken,
        &mut todos,
    );
    let single = found.units.len() == 1;
    let mut written = Vec::with_capacity(found.units.len().max(1));
    for (index, unit) in found.units.iter().enumerate() {
        let base = if single {
            test_name.to_owned()
        } else if unit.name.is_empty() {
            format!("{test_name}_{}", index + 1)
        } else {
            unit.name.to_owned()
        };
        let name = unique(fn_ident(&base), &mut taken);
        let mut tr = Tr::new(
            &mut diagnostics,
            &module.comments,
            &module.code_lines,
            source,
            Tr::cdp_call,
        );
        tr.register_helpers(helpers_map.iter().map(|(&k, v)| (k, v)));
        translate_unit(&mut tr, unit);
        let (lines, imports) = tr.finish();
        written.push(Written {
            name,
            lines,
            cdp: unit.cdp,
            imports,
            cases: None,
            expected_failure: unit.expected_failure,
        });
    }
    for (written, unit) in written.iter_mut().zip(found.units) {
        written.cases = unit.cases;
    }
    if written.is_empty() {
        written.push(Written {
            name: fn_ident(test_name),
            lines: vec![(0, "// TODO: no test was found in this file".to_owned())],
            cdp: false,
            imports: BTreeSet::new(),
            cases: None,
            expected_failure: false,
        });
        diagnostics.push(ImportDiagnostic {
            line: 1,
            severity: ImportSeverity::Warning,
            message: "no test was found in this file".to_owned(),
        });
    }
    diagnostics.sort_by_key(|diagnostic| diagnostic.line);
    Converted {
        rust: render(found.doc, test_name, &todos, &written_helpers, &written),
        diagnostics,
    }
}

/// Translates the statements of one test into `tr`.
fn translate_unit<'ast, 'src, A: Allocator>(tr: &mut Tr<'_, 'src, A>, unit: &Unit<'ast, 'src, A>) {
    tr.configure_unit(unit.cdp, &unit.receivers);
    if let Some(cases) = &unit.cases {
        for (name, ty) in cases.names.iter().zip(&cases.types) {
            tr.declare(name, ty.clone());
        }
    }
    if let Some(args) = &unit.sb_args {
        tr.emit(format!(
            "// {args}: the browser settings come from the SB_* variables and the settings file"
        ));
    }
    tr.disable_comments();
    for block in &unit.prologue {
        tr.stmts(block);
    }
    let floor = if unit.name.is_empty() { 0 } else { unit.line };
    tr.enable_comments(floor);
    tr.stmts(unit.body);
    tr.disable_comments();
    for block in &unit.epilogue {
        tr.stmts(block);
    }
}

/// A file of one fixture test whose body is `lines` (a statement or comment
/// each), for the Selenium reading of `import_python`.
pub(crate) fn render_lines(test_name: &str, lines: &[String]) -> String {
    let written = Written {
        name: fn_ident(test_name),
        lines: lines.iter().map(|line| (0, line.clone())).collect(),
        cdp: false,
        imports: BTreeSet::new(),
        cases: None,
        expected_failure: false,
    };
    render(None, test_name, &[], &[], &[written])
}

/// A Rust function name for a test.
fn fn_ident(name: &str) -> String {
    rust_ident(&name.to_ascii_lowercase())
}

/// `name`, or `name_2`, `name_3`... when it is taken.
fn unique(name: String, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.clone();
    let mut count = 1;
    while !taken.insert(candidate.clone()) {
        count += 1;
        candidate = format!("{name}_{count}");
    }
    candidate
}

/// Writes four spaces per indentation level into `out`.
fn write_indent(out: &mut String, level: usize) {
    const SPACES: &str = "                                                                ";
    let mut remaining = level * 4;
    while remaining > 0 {
        let chunk = remaining.min(SPACES.len());
        out.push_str(&SPACES[..chunk]);
        remaining -= chunk;
    }
}

/// The whole Rust file.
fn render(
    doc: Option<&str>,
    test_name: &str,
    todos: &[String],
    helpers: &[WrittenHelper],
    tests: &[Written<'_>],
) -> String {
    let estimated: usize = 512
        + todos.iter().map(|t| t.len() + 1).sum::<usize>()
        + tests
            .iter()
            .map(|t| {
                t.lines
                    .iter()
                    .map(|(l, s)| l * 4 + s.len() + 16)
                    .sum::<usize>()
                    + 128
            })
            .sum::<usize>();
    let mut out = String::with_capacity(estimated);
    match doc {
        Some(doc) if !doc.trim().is_empty() => {
            for line in doc.trim_matches('\n').lines() {
                let line = line.trim_end();
                if line.is_empty() {
                    out.push_str("//!\n");
                } else {
                    out.push_str("//! ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        _ => {
            let _ = write!(
                out,
                "//! Converted from Python by `sbrs import-python`. Run it with `cargo test --test {test_name}`\n\
                 //! when this file is in your crate's `tests/` folder; `SB_HEADLESS=true` runs it\n\
                 //! without a window. A comment marks each statement it could not convert.\n"
            );
        }
    }
    out.push('\n');

    let base = tests.iter().any(|test| !test.cdp);
    let base_helper = helpers.iter().any(|helper| !helper.cdp);
    let cdp = tests.iter().any(|test| test.cdp);
    let mut cdp_imports: BTreeSet<&str> = tests
        .iter()
        .flat_map(|test| test.imports.iter().copied())
        .chain(
            helpers
                .iter()
                .flat_map(|helper| helper.imports.iter().copied()),
        )
        .collect();
    if helpers.iter().any(|helper| helper.cdp) {
        cdp_imports.insert("Page");
    }
    if cdp_imports.len() == 1 {
        if let Some(name) = cdp_imports.iter().next() {
            out.push_str("use seleniumbase_rs::sb_cdp::");
            out.push_str(name);
            out.push_str(";\n");
        }
    } else if !cdp_imports.is_empty() {
        out.push_str("use seleniumbase_rs::sb_cdp::{");
        for (idx, name) in cdp_imports.iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            out.push_str(name);
        }
        out.push_str("};\n");
    }
    out.push_str("use seleniumbase_rs::testing::{rstest");
    if base {
        out.push_str(", sb");
    }
    if cdp {
        out.push_str(", sb_cdp");
    }
    if base {
        out.push_str(", Sb");
    }
    if cdp {
        out.push_str(", SbCdp");
    }
    out.push_str("};\n");
    let need_result = !helpers.is_empty()
        || tests.iter().any(|test| {
            !test.expected_failure
                || test
                    .lines
                    .iter()
                    .any(|(_, line)| crate::utilities::importer::emit::mentions(line, "Result"))
        });
    out.push_str("use seleniumbase_rs::");
    if base_helper || need_result {
        out.push_str("{tokio");
        if base_helper {
            out.push_str(", BaseCase");
        }
        if need_result {
            out.push_str(", Result");
        }
        out.push_str("};\n");
    } else {
        out.push_str("tokio;\n");
    }
    if !todos.is_empty() {
        out.push('\n');
    }

    for todo in todos {
        out.push_str(todo);
        out.push('\n');
    }
    for helper in helpers {
        out.push('\n');
        write_helper(&mut out, helper);
    }
    for test in tests {
        out.push('\n');
        write_test(&mut out, test);
    }
    out
}

/// Renders one converted `#[rstest]` / `#[tokio::test]` function directly into `out`.
fn write_test(out: &mut String, test: &Written<'_>) {
    out.push_str("#[rstest]\n");
    if let Some(cases) = &test.cases {
        for row in &cases.rows {
            out.push_str("#[case(");
            for (idx, cell) in row.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                out.push_str(cell);
            }
            out.push_str(")]\n");
        }
    }
    out.push_str("#[tokio::test]\n");
    if test.expected_failure {
        out.push_str("#[should_panic]\n");
    }
    let (fixture, base_level) = if test.cdp {
        ("sb_cdp: SbCdp", 3)
    } else {
        ("sb: Sb", 2)
    };
    out.push_str("async fn ");
    out.push_str(&test.name);
    out.push('(');
    out.push_str(fixture);
    if let Some(cases) = &test.cases {
        for (name, rust_type) in cases.names.iter().zip(&cases.rust_types) {
            out.push_str(", #[case] ");
            out.push_str(&rust_ident(name));
            out.push_str(": ");
            out.push_str(rust_type);
        }
    }
    if test.expected_failure {
        out.push_str(") {\n");
    } else {
        out.push_str(") -> Result<()> {\n");
    }
    if test.cdp {
        out.push_str("    sb_cdp\n        .run(async |page| {\n");
    } else {
        out.push_str("    sb.run(async |sb| {\n");
    }
    for (level, text) in &test.lines {
        if text.is_empty() {
            out.push('\n');
        } else {
            write_indent(out, base_level + level);
            out.push_str(text);
            out.push('\n');
        }
    }
    write_indent(out, base_level);
    out.push_str("Ok(())\n");
    if test.cdp {
        if test.expected_failure {
            out.push_str("        })\n        .await\n        .unwrap();\n}\n");
        } else {
            out.push_str("        })\n        .await\n}\n");
        }
    } else if test.expected_failure {
        out.push_str("    })\n    .await\n    .unwrap();\n}\n");
    } else {
        out.push_str("    })\n    .await\n}\n");
    }
}

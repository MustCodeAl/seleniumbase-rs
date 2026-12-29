//! Converting Playwright and Puppeteer tests and scripts into Rust tests for
//! the pure CDP engine (`sb_cdp`).
//!
//! [`import_playwright`] reads `@playwright/test` files, `playwright codegen`
//! output and pytest-playwright, sync and async Python scripts.
//! [`import_puppeteer`] reads Puppeteer scripts, jest-puppeteer and Mocha
//! tests, and the Chrome DevTools Recorder's JSON export. Both write one
//! `#[tokio::test]` per test that launches a `sb_cdp::Browser`
//! and drives its page with `sb_cdp::Page` and
//! `sb_cdp::Locator` calls, the way
//! `ActionRecorder::to_cdp_test`
//! writes a recording.
//!
//! Anything the importer does not convert (request interception, event
//! handlers, popups, loops, conditionals, helper functions, page objects,
//! fixtures other than the page) is kept in place as a
//! placeholder comment (`playwright` or `puppeteer`) with an
//! [`ImportDiagnostic`] naming its line, so nothing is dropped silently;
//! [`ScriptImport::is_complete`] is then `false`. `docs/guides/migrate/playwright.mdx`
//! and `docs/guides/migrate/puppeteer.mdx` list every mapping.
//!
//! The input is untrusted. It is read by a small hand-written tokenizer and
//! parser with bounded nesting and size, and text from it reaches the Rust only
//! inside string literals and comments, both escaped, or as identifiers made of
//! `a-z`, `0-9` and `_`.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::utilities::importer::{import_playwright, ScriptImportOptions};
//!
//! let source = r#"
//! import { test, expect } from '@playwright/test';
//! test('shop has a title', async ({ page }) => {
//!   await page.goto('https://example.com/');
//!   await expect(page).toHaveTitle('Example Domain');
//! });
//! "#;
//! let imported = import_playwright(source, &ScriptImportOptions::default())?;
//! assert!(imported.is_complete());
//! assert!(imported.rust.contains("async fn shop_has_a_title()"));
//! assert!(imported.rust.contains("page.goto(\"https://example.com/\").await?;"));
//! assert!(imported.rust.contains("page.expect().to_have_title(\"Example Domain\").await?;"));
//! # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
//! ```

mod emit;
mod lexer;
mod parser;
mod program;
/// Python-to-Rust AST converter shared by `python_importer` and web/CLI tooling.
pub mod pyconv;
mod recorder;
mod script_import;
pub(crate) mod script_import_options;

mod selector;
mod translate;

use crate::error::ErrorKind;
use std::collections::HashSet;

pub use script_import::ScriptImport;
pub use script_import_options::{
    ImportDiagnostic, ImportSeverity, ScriptImportOptions, ScriptLanguage,
};

use crate::SeleniumBaseError;
use crate::common::arena::{BumpArena, ScratchArena};

use emit::{TestOut, Tool};
use lexer::Dialect;
use program::PageBinding;
use translate::{Flavor, Translator, Var};

/// The largest source file the importers read: 2 MB.
pub const MAX_SOURCE_BYTES: usize = 2 * 1024 * 1024;

/// Converts Playwright tests or a Playwright script (JavaScript, TypeScript
/// or Python) into Rust tests for the pure CDP engine.
///
/// # Errors
///
/// Returns [`ErrorKind::Unsupported`] for a source larger than
/// [`MAX_SOURCE_BYTES`] or a Recorder JSON file, and
/// [`ErrorKind::Parse`] when the source cannot be tokenized (a string
/// or comment that is never closed). Statements the importer does not convert
/// are not errors: they become unconverted placeholder comments and diagnostics.
pub fn import_playwright(
    source: &str,
    options: &ScriptImportOptions,
) -> Result<ScriptImport, SeleniumBaseError> {
    import(Tool::Playwright, source, options)
}

/// Converts Puppeteer scripts, jest-puppeteer or Mocha tests (JavaScript or
/// TypeScript), or a Chrome DevTools Recorder JSON export, into Rust tests
/// for the pure CDP engine.
///
/// # Errors
///
/// As [`import_playwright`]; Python is refused, as Puppeteer has no Python
/// API.
pub fn import_puppeteer(
    source: &str,
    options: &ScriptImportOptions,
) -> Result<ScriptImport, SeleniumBaseError> {
    import(Tool::Puppeteer, source, options)
}

fn import(
    tool: Tool,
    source: &str,
    options: &ScriptImportOptions,
) -> Result<ScriptImport, SeleniumBaseError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(SeleniumBaseError::unsupported(format!(
            "the source is {} bytes; the importer reads at most {MAX_SOURCE_BYTES} bytes (2 MB)",
            source.len()
        )));
    }
    let language = options
        .language
        .unwrap_or_else(|| ScriptLanguage::detect(source));
    let (flavor, tag) = match tool {
        Tool::Playwright => (Flavor::Playwright, "Playwright"),
        Tool::Puppeteer => (Flavor::Puppeteer, "Puppeteer"),
    };
    match (tool, language) {
        (Tool::Playwright, ScriptLanguage::RecorderJson) => {
            return Err(SeleniumBaseError::unsupported("a Chrome Recorder JSON export is a Puppeteer recording: use `sbrs import-puppeteer`"
                .to_owned()))
        }
        (Tool::Puppeteer, ScriptLanguage::Python) => {
            return Err(SeleniumBaseError::unsupported("Puppeteer has no Python API: use `sbrs import-playwright` for Playwright Python"
                .to_owned()))
        }
        _ => {}
    }
    let python = language == ScriptLanguage::Python;
    let dialect = if python { Dialect::Python } else { Dialect::Js };
    let bump = BumpArena::<32768>::new();
    let scratch = ScratchArena::<8192, _>::with_fallback(bump.allocator());
    let lexed = lexer::tokenize_in(source, dialect, scratch.allocator()).map_err(|error| {
        SeleniumBaseError::from(ErrorKind::Parse {
            input: format!("line {}: {}", error.line, error.message),
            expected: format!("{} the importer can read", language.name()),
        })
    })?;
    let mut translator = Translator::new(flavor, dialect, source);
    let mut tests = Vec::new();
    let mut file_todos = Vec::new();
    let mut names = HashSet::new();
    let mut add_test =
        |base: String, ignore: Option<String>, lines, names: &mut HashSet<String>| {
            let mut name = base.clone();
            let mut n = 2;
            while !names.insert(name.clone()) {
                name = format!("{base}_{n}");
                n += 1;
            }
            tests.push(TestOut {
                name,
                ignore,
                lines,
            });
        };
    let fallback = emit::test_ident(&options.test_name, "imported_test");

    if language == ScriptLanguage::RecorderJson {
        let value = parser::parse_value(&lexed).map_err(|message| {
            SeleniumBaseError::from(ErrorKind::Parse {
                input: message,
                expected: "a Chrome Recorder JSON export".to_owned(),
            })
        })?;
        let spans = recorder::step_spans(&lexed);
        translator.begin();
        translator.bind_page("page");
        let title = recorder::translate(&value, &spans, &mut translator).map_err(|message| {
            SeleniumBaseError::from(ErrorKind::Parse {
                input: message,
                expected: "a Chrome Recorder JSON export".to_owned(),
            })
        })?;
        let lines = translator.finish();
        let name = title.map_or_else(|| fallback.clone(), |t| emit::test_ident(&t, &fallback));
        add_test(name, None, lines, &mut names);
    } else {
        let stmts = parser::parse(&lexed, dialect);
        let structure = if python {
            program::python(&stmts)
        } else {
            program::js(&stmts)
        };
        for (stmt, reason) in &structure.todos {
            file_todos.push(translator.file_todo(stmt, reason));
        }
        for case in &structure.cases {
            translator.begin();
            for (name, obj) in &case.objects {
                translator.bind(name, Var::Object(*obj));
            }
            match &case.page {
                PageBinding::Name(name) => translator.bind_page(name),
                PageBinding::Global => {
                    translator.bind_page("page");
                    translator.bind("browser", Var::Object(translate::Obj::Browser));
                    translator.bind("context", Var::Object(translate::Obj::Context));
                }
                PageBinding::Opened => {}
            }
            translator.run(&case.setup);
            translator.run(&case.body);
            translator.run(&case.teardown);
            let lines = translator.finish();
            let name = if case.title.is_empty() {
                fallback.clone()
            } else {
                emit::test_ident(&case.title.join(" "), &fallback)
            };
            add_test(
                name,
                case.skip.as_deref().map(str::to_owned),
                lines,
                &mut names,
            );
        }
        if structure.cases.is_empty() {
            translator.warn_empty(tag);
        }
    }
    let (rust, diagnostics) = translator.render_script(tool, &tests, &file_todos);
    Ok(ScriptImport {
        rust,
        diagnostics,
        language,
        tests: tests.into_iter().map(|test| test.name).collect(),
    })
}

// Named so that `cargo test playwright` (and `puppeteer`) selects them.
#[cfg(test)]
#[path = "tests.rs"]
mod playwright_puppeteer_tests;

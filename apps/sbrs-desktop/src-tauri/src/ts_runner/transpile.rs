//! Pure-Rust TypeScript-to-JavaScript transpilation via `oxc` with 1-based line:column diagnostics.

use std::path::Path;

use oxc_allocator::Allocator;
use oxc_codegen::Codegen;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{TransformOptions, Transformer};

/// Transpiles TypeScript or JavaScript source into executable JavaScript.
///
/// Strips TypeScript syntax and wraps the emitted body in an async IIFE when top-level `await`
/// is present so scripts can `await sbrs.*` directly without boilerplate.
///
/// # Errors
///
/// Returns a human-readable diagnostic string with 1-based `line:col` locations when parsing,
/// semantic validation, or TypeScript transformation reports errors.
pub fn transpile_ts_to_js(source: &str, filename: &str) -> Result<String, String> {
    let source_path = Path::new(filename);
    let source_type = resolve_source_type(source_path);
    let allocator = Allocator::default();

    let parsed = Parser::new(&allocator, source, source_type).parse();
    if parsed.diagnostics.has_errors() || parsed.fatal_error {
        let mut lines = Vec::new();
        for diag in parsed.diagnostics.errors() {
            lines.push(format_single_diagnostic(
                filename,
                source,
                &diag.message,
                diag.labels.first().map(|label| label.offset()),
            ));
        }
        return Err(finish_diagnostics(filename, lines));
    }

    let mut program = parsed.program;
    let semantic_ret = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .with_excess_capacity(2.0)
        .with_enum_eval(true)
        .build(&program);
    if semantic_ret.diagnostics.has_errors() {
        let mut lines = Vec::new();
        for diag in semantic_ret.diagnostics.errors() {
            lines.push(format_single_diagnostic(
                filename,
                source,
                &diag.message,
                diag.labels.first().map(|label| label.offset()),
            ));
        }
        return Err(finish_diagnostics(filename, lines));
    }

    let scoping = semantic_ret.semantic.into_scoping();
    let transform_options = TransformOptions::default();
    let transform_ret = Transformer::new(&allocator, source_path, &transform_options)
        .build_with_scoping(scoping, &mut program);
    if transform_ret.diagnostics.has_errors() {
        let mut lines = Vec::new();
        for diag in transform_ret.diagnostics.errors() {
            lines.push(format_single_diagnostic(
                filename,
                source,
                &diag.message,
                diag.labels.first().map(|label| label.offset()),
            ));
        }
        return Err(finish_diagnostics(filename, lines));
    }

    let generated = Codegen::new().build(&program).code;
    if contains_top_level_await(&generated) {
        Ok(wrap_in_async_iife(&generated))
    } else {
        Ok(generated)
    }
}

/// Resolves a filename into an Oxc [`SourceType`], defaulting to TypeScript with module syntax
/// enabled so top-level `await` parses cleanly.
fn resolve_source_type(path: &Path) -> SourceType {
    let base = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    // Module mode allows top-level `await` during parsing; strict JS/TS files retain their language.
    if base.is_commonjs() || base.is_typescript_definition() {
        base
    } else {
        base.with_module(true)
    }
}

/// Formats one Oxc diagnostic as `filename:line:col: message`.
fn format_single_diagnostic(
    filename: &str,
    source: &str,
    message: &str,
    byte_offset: Option<u32>,
) -> String {
    match byte_offset.and_then(|offset| usize::try_from(offset).ok()) {
        Some(offset) => {
            let (line, col) = byte_offset_to_line_col(source, offset);
            format!("{filename}:{line}:{col}: {message}")
        }
        None => format!("{filename}: {message}"),
    }
}

fn finish_diagnostics(filename: &str, lines: Vec<String>) -> String {
    if lines.is_empty() {
        format!("{filename}: failed to transpile TypeScript source")
    } else {
        lines.join("\n")
    }
}

/// Wraps transpiled JavaScript in an async IIFE so QuickJS global eval returns a Promise
/// and executes top-level `await` statements sequentially.
fn wrap_in_async_iife(js: &str) -> String {
    format!("(async () => {{\n{js}\n}})();\n")
}

/// Returns `true` when `js` contains an `await` keyword outside string literals, comments,
/// template chunks, and nested function/arrow bodies.
fn contains_top_level_await(js: &str) -> bool {
    let bytes = js.as_bytes();
    let len = bytes.len();
    let mut i = 0_usize;
    let mut brace_depth = 0_usize;
    let mut paren_depth = 0_usize;
    let mut fn_brace_depths: Vec<usize> = Vec::new();
    let mut pending_fn_body = false;

    while i < len {
        let b = bytes[i];
        match b {
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i = skip_line_comment(bytes, i + 2);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_block_comment(bytes, i + 2);
            }
            b'\'' | b'"' => {
                i = skip_quoted(bytes, i);
            }
            b'`' => {
                i = skip_template(bytes, i);
            }
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'=' if i + 1 < len && bytes[i + 1] == b'>' => {
                pending_fn_body = true;
                i += 2;
            }
            b'{' => {
                brace_depth += 1;
                if pending_fn_body {
                    fn_brace_depths.push(brace_depth);
                    pending_fn_body = false;
                }
                i += 1;
            }
            b'}' => {
                if fn_brace_depths.last().copied() == Some(brace_depth) {
                    fn_brace_depths.pop();
                }
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
            }
            b';' if pending_fn_body && paren_depth == 0 => {
                pending_fn_body = false;
                i += 1;
            }
            b if is_ident_start(b) => {
                let start = i;
                i += 1;
                while i < len && is_ident_part(bytes[i]) {
                    i += 1;
                }
                let word = &js[start..i];
                let prev_non_ws = prev_non_whitespace(bytes, start);
                let is_property = prev_non_ws == Some(b'.');

                if !is_property && word == "function" {
                    pending_fn_body = true;
                } else if !is_property && word == "await" && fn_brace_depths.is_empty() {
                    return true;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    false
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
}

fn is_ident_part(byte: u8) -> bool {
    is_ident_start(byte) || byte.is_ascii_digit()
}

fn prev_non_whitespace(bytes: &[u8], before: usize) -> Option<u8> {
    bytes[..before]
        .iter()
        .rev()
        .copied()
        .find(|b| !b.is_ascii_whitespace())
}

fn skip_line_comment(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn skip_block_comment(bytes: &[u8], mut i: usize) -> usize {
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_template(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == b'`' {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Converts a 0-based byte offset in `source` into a 1-based `(line, column)` pair.
pub(crate) fn byte_offset_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = clamp_char_boundary(source, byte_offset);
    let prefix = &source[..clamped];
    let mut line = 1_usize;
    let mut col = 1_usize;
    for ch in prefix.chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn clamp_char_boundary(source: &str, offset: usize) -> usize {
    let mut idx = offset.min(source.len());
    while idx > 0 && !source.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

//! Multi-line statement splitter for JavaScript/TypeScript and Python test scripts.

use std::borrow::Cow;

/// Comment/block syntax style for [`split_statements`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementStyle {
    /// JavaScript / TypeScript (`//`, `/* ... */`, block headers ending in `{`).
    Js,
    /// Python (`#` comments).
    Python,
}

/// A logical multi-line statement paired with its 1-based starting line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatement {
    /// 1-based line number where the statement begins.
    pub line: usize,
    /// Trimmed statement text with line continuations joined by spaces.
    pub text: String,
}

fn strip_js_comments(line: &str, in_block_comment: &mut bool) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    while i < bytes.len() {
        if *in_block_comment {
            if let Some(rel_end) = line[i..].find("*/") {
                *in_block_comment = false;
                i += rel_end + 2;
                continue;
            }
            break;
        }
        let Some(ch) = line[i..].chars().next() else {
            break;
        };
        if let Some(q) = quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if ch == '/' && bytes.get(i + 1) == Some(&b'*') {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_python_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (idx, ch) in line.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"') {
            quote = Some(ch);
            continue;
        }
        if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn paren_delta(text: &str) -> isize {
    let mut delta: isize = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in text.chars() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
        } else if matches!(ch, '(' | '[') {
            delta += 1;
        } else if matches!(ch, ')' | ']') {
            delta -= 1;
        }
    }
    delta
}

fn is_js_block_header(stripped: &str) -> bool {
    let Some(before_brace) = stripped.trim_end().strip_suffix('{') else {
        return false;
    };
    let trimmed = before_brace.trim_end();
    trimmed.ends_with("=>") || trimmed.ends_with(')')
}

/// Groups multiline calls into logical statements with 1-based starting line numbers.
#[must_use]
pub fn split_statements(source: &str, style: StatementStyle) -> Vec<SourceStatement> {
    let mut out = Vec::new();
    let mut buffer = String::new();
    let mut start_line: usize = 1;
    let mut paren_balance: isize = 0;
    let mut in_block_comment = false;

    let flush = |buf: &mut String, bal: &mut isize, line: usize, dst: &mut Vec<SourceStatement>| {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            dst.push(SourceStatement {
                line,
                text: trimmed.to_owned(),
            });
        }
        buf.clear();
        *bal = 0;
    };

    for (idx, line) in source.split('\n').enumerate() {
        let raw_line = line.strip_suffix('\r').unwrap_or(line);
        let cleaned = match style {
            StatementStyle::Js => Cow::Owned(strip_js_comments(raw_line, &mut in_block_comment)),
            StatementStyle::Python => Cow::Borrowed(strip_python_comment(raw_line)),
        };
        let stripped = cleaned.trim();
        if stripped.is_empty() {
            if !buffer.is_empty() && paren_balance <= 0 {
                flush(&mut buffer, &mut paren_balance, start_line, &mut out);
            }
            continue;
        }
        if buffer.is_empty() {
            start_line = idx + 1;
            buffer.push_str(stripped);
        } else {
            buffer.push(' ');
            buffer.push_str(stripped);
        }
        paren_balance += paren_delta(stripped);
        let block_header = style == StatementStyle::Js && is_js_block_header(stripped);
        if block_header || (paren_balance <= 0 && !stripped.ends_with('.')) {
            flush(&mut buffer, &mut paren_balance, start_line, &mut out);
        }
    }
    if !buffer.is_empty() {
        flush(&mut buffer, &mut paren_balance, start_line, &mut out);
    }
    out
}

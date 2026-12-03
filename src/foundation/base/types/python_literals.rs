//! Python dictionary/literal conversion and comment stripping.

/// The line without a trailing `# comment`.
///
/// A `#` starts a comment only at the start of the line or after whitespace;
/// inside a word, as in the cosmetic rule `example.net##.advert`, it does not.
pub(crate) fn strip_comment(line: &str) -> &str {
    let mut after_space = true;
    for (index, c) in line.char_indices() {
        if c == '#' && after_space {
            return &line[..index];
        }
        after_space = c.is_whitespace();
    }
    line
}

/// Python literal text as JSON text: single-quoted strings become double-quoted,
/// `True`, `False` and `None` become `true`, `false` and `null`, and a comma
/// before a closing bracket is dropped.
pub(crate) fn python_literal_to_json(text: &str) -> String {
    convert_python_literal(text, /* strip_comments = */ false)
}

/// The Python dictionary literal in `text` written as JSON, or `None` when the
/// text holds no braces.
///
/// Takes everything from the first `{` to the last `}` and drops `#` comments.
pub(crate) fn python_dict_to_json(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end >= start)
        .then(|| convert_python_literal(&text[start..=end], /* strip_comments = */ true))
}

fn convert_python_literal(text: &str, strip_comments: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => push_python_string(&mut out, &mut chars, c),
            '#' if strip_comments => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '}' | ']' => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(c);
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut word = String::from(c);
                while let Some(next) = chars.peek().copied() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        word.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push_str(match word.as_str() {
                    "True" => "true",
                    "False" => "false",
                    "None" => "null",
                    other => other,
                });
            }
            other => out.push(other),
        }
    }
    out
}

fn push_python_string(
    out: &mut String,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    quote: char,
) {
    out.push('"');
    while let Some(inner) = chars.next() {
        match inner {
            '\\' => match chars.next() {
                // `\'` is just an apostrophe in JSON.
                Some('\'') => out.push('\''),
                Some(escaped) => {
                    out.push('\\');
                    out.push(escaped);
                }
                None => out.push('\\'),
            },
            ch if ch == quote => break,
            // A double quote inside a single-quoted string needs escaping in JSON.
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
}

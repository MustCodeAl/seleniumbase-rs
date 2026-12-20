//! Editing Hermes's `config.yaml` without external YAML dependencies, keeping comments,
//! key order, and unrelated top-level sections intact.
//!
//! The format follows Hermes's MCP documentation
//! (<https://hermes-agent.nousresearch.com/docs/user-guide/features/mcp/>):
//! top-level `mcp_servers:` mapping with `command`, `args`, and optional `env`.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use seleniumbase_rs::SeleniumBaseError;

use super::entry::{Decision, Entry, Existing, LaunchSpec, decide};
use super::fsx;
use super::jsonfile::Applied;
use super::report::{EntryReport, InstallError, Preview, Problem, Status};
use super::tomlfile::{KEY, Op};

#[derive(Debug)]
struct ServerBlock {
    name: String,
    start_line: usize,
    end_line: usize,
    spec: Option<LaunchSpec>,
}

#[derive(Debug)]
struct ParsedDoc {
    lines: Vec<String>,
    trailing_newline: bool,
    section_line: Option<usize>,
    section_end: usize,
    indent: usize,
    servers: Vec<ServerBlock>,
}

fn load_text(path: &Path) -> Result<Option<String>, Problem> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Problem::Failed(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

fn leading_spaces(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut count = 0;
    for &b in bytes {
        if b == b' ' {
            count += 1;
        } else if b == b'\t' {
            return None;
        } else {
            break;
        }
    }
    Some(count)
}

fn is_blank_or_comment(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.is_empty() || trimmed.starts_with('#')
}

fn strip_inline_comment(raw: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let bytes = raw.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if b == b'#' && !in_single && !in_double && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return raw[..i].trim_end();
        }
    }
    raw.trim_end()
}

fn split_key_value(trimmed: &str) -> Option<(String, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let bytes = trimmed.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if b == b':' && !in_single && !in_double {
            let after = &trimmed[i + 1..];
            if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                let key = unquote_scalar(trimmed[..i].trim())?;
                return Some((key, after.trim()));
            }
        }
    }
    None
}

fn unquote_scalar(raw: &str) -> Option<String> {
    let val = strip_inline_comment(raw).trim();
    if val.len() >= 2 && val.starts_with('\'') && val.ends_with('\'') {
        return Some(val[1..val.len() - 1].replace("''", "'"));
    }
    if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
        let inner = &val[1..val.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                other => out.push(other),
            }
        }
        return Some(out);
    }
    Some(val.to_owned())
}

fn parse_flow_list(raw: &str) -> Option<Vec<String>> {
    let val = strip_inline_comment(raw).trim();
    let inner = val.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut start = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, b) in inner.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if b == b',' && !in_single && !in_double {
            items.push(unquote_scalar(inner[start..i].trim())?);
            start = i + 1;
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(unquote_scalar(tail)?);
    }
    Some(items)
}

fn parse_server_block(lines: &[String], base_indent: usize) -> Option<LaunchSpec> {
    let mut command: Option<String> = None;
    let mut args: Vec<String> = Vec::new();
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        if is_blank_or_comment(line) {
            i += 1;
            continue;
        }
        let indent = leading_spaces(line)?;
        if indent <= base_indent {
            i += 1;
            continue;
        }
        let (key, rest) = split_key_value(line.trim_start())?;
        let rest_clean = strip_inline_comment(rest).trim();
        match key.as_str() {
            "url" => return None,
            "command" => {
                if rest_clean.is_empty() {
                    return None;
                }
                command = unquote_scalar(rest_clean);
                i += 1;
            }
            "args" => {
                if !rest_clean.is_empty() {
                    args = parse_flow_list(rest_clean)?;
                    i += 1;
                } else {
                    i += 1;
                    while i < lines.len() {
                        let sub = &lines[i];
                        if is_blank_or_comment(sub) {
                            i += 1;
                            continue;
                        }
                        let sub_indent = leading_spaces(sub)?;
                        if sub_indent <= indent {
                            break;
                        }
                        let trimmed = sub.trim_start();
                        let item = trimmed.strip_prefix("- ")?;
                        args.push(unquote_scalar(item.trim())?);
                        i += 1;
                    }
                }
            }
            "env" => {
                if !rest_clean.is_empty() {
                    if rest_clean != "{}" {
                        return None;
                    }
                    i += 1;
                } else {
                    i += 1;
                    while i < lines.len() {
                        let sub = &lines[i];
                        if is_blank_or_comment(sub) {
                            i += 1;
                            continue;
                        }
                        let sub_indent = leading_spaces(sub)?;
                        if sub_indent <= indent {
                            break;
                        }
                        let (env_k, env_v) = split_key_value(sub.trim_start())?;
                        env.insert(env_k, unquote_scalar(env_v)?);
                        i += 1;
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    Some(LaunchSpec {
        command: command?,
        args,
        env,
    })
}

fn parse_doc(text: &str) -> Result<ParsedDoc, SeleniumBaseError> {
    let trailing_newline = text.ends_with('\n');
    let lines: Vec<String> = if text.is_empty() {
        Vec::new()
    } else {
        text.lines().map(str::to_owned).collect()
    };
    let mut section_line = None;
    for (idx, line) in lines.iter().enumerate() {
        if is_blank_or_comment(line) {
            continue;
        }
        let Some(indent) = leading_spaces(line) else {
            return Err(SeleniumBaseError::parse(
                "config.yaml",
                "contains tab indentation",
            ));
        };
        if indent == 0
            && let Some((key, rest)) = split_key_value(line)
            && key == KEY
        {
            let clean = strip_inline_comment(rest).trim();
            if !clean.is_empty() && clean != "{}" {
                return Err(SeleniumBaseError::parse(
                    "config.yaml",
                    format!("`{KEY}` is not a mapping"),
                ));
            }
            section_line = Some(idx);
            break;
        }
    }
    let Some(sec_idx) = section_line else {
        return Ok(ParsedDoc {
            lines,
            trailing_newline,
            section_line: None,
            section_end: 0,
            indent: 2,
            servers: Vec::new(),
        });
    };
    let mut section_end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(sec_idx + 1) {
        if is_blank_or_comment(line) {
            continue;
        }
        let Some(indent) = leading_spaces(line) else {
            return Err(SeleniumBaseError::parse(
                "config.yaml",
                "contains tab indentation",
            ));
        };
        if indent == 0 {
            section_end = idx;
            break;
        }
    }
    let mut child_indent: Option<usize> = None;
    let mut server_starts: Vec<(usize, String)> = Vec::new();
    for (idx, line) in lines.iter().enumerate().take(section_end).skip(sec_idx + 1) {
        if is_blank_or_comment(line) {
            continue;
        }
        let indent = leading_spaces(line)
            .ok_or_else(|| SeleniumBaseError::parse("config.yaml", "contains tab indentation"))?;
        let base = match child_indent {
            Some(b) => b,
            None => {
                child_indent = Some(indent);
                indent
            }
        };
        if indent == base {
            let (name, _) = split_key_value(line.trim_start()).ok_or_else(|| {
                SeleniumBaseError::parse("config.yaml", format!("invalid YAML entry under `{KEY}`"))
            })?;
            server_starts.push((idx, name));
        }
    }
    let indent = child_indent.unwrap_or(2);
    let mut servers = Vec::with_capacity(server_starts.len());
    for (pos, (start, name)) in server_starts.iter().enumerate() {
        let mut end = server_starts
            .get(pos + 1)
            .map_or(section_end, |(next, _)| *next);
        while end > *start + 1 && is_blank_or_comment(&lines[end - 1]) {
            end -= 1;
        }
        let spec = parse_server_block(&lines[*start + 1..end], indent);
        servers.push(ServerBlock {
            name: name.clone(),
            start_line: *start,
            end_line: end,
            spec,
        });
    }
    Ok(ParsedDoc {
        lines,
        trailing_newline,
        section_line: Some(sec_idx),
        section_end,
        indent,
        servers,
    })
}

fn quote_yaml(value: &str) -> String {
    let needs_quote = value.is_empty()
        || value.starts_with(' ')
        || value.ends_with(' ')
        || matches!(
            value,
            "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off"
        )
        || value.bytes().any(|b| {
            matches!(
                b,
                b':' | b'#'
                    | b'{'
                    | b'}'
                    | b'['
                    | b']'
                    | b','
                    | b'&'
                    | b'*'
                    | b'?'
                    | b'|'
                    | b'-'
                    | b'<'
                    | b'>'
                    | b'='
                    | b'!'
                    | b'%'
                    | b'@'
                    | b'`'
                    | b'"'
                    | b'\''
                    | b'\n'
                    | b'\r'
                    | b'\t'
                    | b'\\'
            )
        });
    if !needs_quote {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn render_entry(entry: &Entry, base_indent: usize) -> Vec<String> {
    let pad = " ".repeat(base_indent);
    let inner = " ".repeat(base_indent + 2);
    let item = " ".repeat(base_indent + 4);
    let mut out = Vec::new();
    out.push(format!("{pad}{}:", quote_yaml(&entry.name)));
    out.push(format!(
        "{inner}command: {}",
        quote_yaml(&entry.spec.command)
    ));
    if entry.spec.args.is_empty() {
        out.push(format!("{inner}args: []"));
    } else {
        out.push(format!("{inner}args:"));
        for arg in &entry.spec.args {
            out.push(format!("{item}- {}", quote_yaml(arg)));
        }
    }
    if !entry.spec.env.is_empty() {
        out.push(format!("{inner}env:"));
        for (k, v) in &entry.spec.env {
            out.push(format!("{item}{}: {}", quote_yaml(k), quote_yaml(v)));
        }
    }
    out
}

/// The YAML that registers `entries`, for a dry run and for a file to edit by hand.
pub fn snippet(entries: &[&Entry]) -> String {
    let mut lines = vec![format!("{KEY}:")];
    for entry in entries {
        lines.extend(render_entry(entry, 2));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// The entries in the YAML file at `path`.
///
/// # Errors
///
/// A message saying why the file could not be read.
pub fn read_existing(path: &Path) -> Result<Existing, InstallError> {
    let Some(text) = load_text(path).map_err(|p| match p {
        Problem::Failed(msg) => InstallError::ConfigRead(msg),
        Problem::Refused { reason, .. } => InstallError::ConfigRead(reason),
    })?
    else {
        return Ok(Existing::new());
    };
    let parsed = parse_doc(&text)
        .map_err(|why| InstallError::ConfigRead(format!("{}: {why:#}", path.display())))?;
    Ok(parsed
        .servers
        .into_iter()
        .map(|s| (s.name, s.spec))
        .collect())
}

/// Applies `ops` to the YAML file at `path` in one read and one write, or shows them when
/// `dry_run` is set.
///
/// # Errors
///
/// [`Problem::Refused`] when the file is not valid YAML for Hermes; [`Problem::Failed`] when it
/// cannot be read or written.
pub fn apply(path: &Path, ops: &[Op<'_>], dry_run: bool) -> Result<Applied, Problem> {
    let text = load_text(path)?.unwrap_or_default();
    let parsed = parse_doc(&text).map_err(|why| {
        Problem::refused(format!(
            "{}: {why:#}, so sbrs-mcp does not rewrite it",
            path.display()
        ))
    })?;
    let existing: Existing = parsed
        .servers
        .iter()
        .map(|s| (s.name.clone(), s.spec.clone()))
        .collect();
    let mut reports = Vec::new();
    let mut write: Vec<&Entry> = Vec::new();
    let mut remove: Vec<&str> = Vec::new();
    for op in ops {
        match *op {
            Op::Upsert { entry, force } => {
                let status = match decide(existing.get(&entry.name), &entry.spec, force) {
                    Decision::Add => Status::Added,
                    Decision::Replace => Status::Replaced,
                    Decision::Unchanged => Status::Unchanged,
                    Decision::Conflict => Status::Conflict,
                };
                if matches!(status, Status::Added | Status::Replaced) {
                    write.push(entry);
                }
                reports.push(EntryReport {
                    name: entry.name.clone(),
                    status,
                });
            }
            Op::Remove { name } => {
                let status = if existing.contains_key(name) {
                    remove.push(name);
                    Status::Removed
                } else {
                    Status::Absent
                };
                reports.push(EntryReport {
                    name: name.to_owned(),
                    status,
                });
            }
        }
    }
    if write.is_empty() && remove.is_empty() {
        return Ok(Applied {
            reports,
            preview: Vec::new(),
        });
    }
    if dry_run {
        let mut preview = Vec::new();
        if !write.is_empty() {
            preview.push(Preview::Snippet {
                heading: format!("would write to {}", path.display()),
                text: snippet(&write),
            });
        }
        if !remove.is_empty() {
            preview.push(Preview::Snippet {
                heading: format!("would remove from {}", path.display()),
                text: remove
                    .iter()
                    .map(|name| format!("{KEY}.{name}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            });
        }
        return Ok(Applied { reports, preview });
    }
    let updated = rewrite_yaml(&parsed, &write, &remove);
    fsx::replace(path, updated.as_bytes())
        .map_err(|e| Problem::Failed(format!("cannot write {}: {e:#}", path.display())))?;
    Ok(Applied {
        reports,
        preview: Vec::new(),
    })
}

fn rewrite_yaml(parsed: &ParsedDoc, write: &[&Entry], remove: &[&str]) -> String {
    let Some(sec_idx) = parsed.section_line else {
        let mut lines = parsed.lines.clone();
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(format!("{KEY}:"));
        for entry in write {
            lines.extend(render_entry(entry, 2));
        }
        let mut out = lines.join("\n");
        out.push('\n');
        return out;
    };

    let mut lines = parsed.lines.clone();
    // Normalize `mcp_servers: {}` to `mcp_servers:` if we are adding entries.
    if !write.is_empty() && lines[sec_idx].contains("{}") {
        lines[sec_idx] = format!("{KEY}:");
    }

    // Apply removals and replacements from bottom to top so line indices remain valid.
    let mut edits: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for block in &parsed.servers {
        if remove.contains(&block.name.as_str()) {
            edits.push((block.start_line, block.end_line, Vec::new()));
        } else if let Some(entry) = write.iter().find(|e| e.name == block.name) {
            edits.push((
                block.start_line,
                block.end_line,
                render_entry(entry, parsed.indent),
            ));
        }
    }
    edits.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut section_end = parsed.section_end;
    for (start, end, replacement) in edits {
        let removed_len = end - start;
        let added_len = replacement.len();
        lines.splice(start..end, replacement);
        section_end = section_end + added_len - removed_len;
    }

    // Append new entries that were not already present.
    let new_entries: Vec<&Entry> = write
        .iter()
        .copied()
        .filter(|e| !parsed.servers.iter().any(|b| b.name == e.name))
        .collect();
    if !new_entries.is_empty() {
        let mut insert_at = section_end;
        while insert_at > sec_idx + 1 && is_blank_or_comment(&lines[insert_at - 1]) {
            insert_at -= 1;
        }
        let mut inserted = Vec::new();
        for entry in new_entries {
            inserted.extend(render_entry(entry, parsed.indent));
        }
        lines.splice(insert_at..insert_at, inserted);
    }

    let mut out = lines.join("\n");
    if parsed.trailing_newline || !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn sample_entry(name: &str) -> Entry {
        let mut env = BTreeMap::new();
        env.insert("SB_HEADLESS".to_owned(), "1".to_owned());
        Entry {
            name: name.to_owned(),
            spec: LaunchSpec {
                command: "/usr/local/bin/sbrs-mcp".to_owned(),
                args: vec!["--server".to_owned(), "cdp".to_owned()],
                env,
            },
        }
    }

    #[test]
    fn creates_and_preserves_unrelated_yaml_sections() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.yaml");
        fs::write(
            &path,
            "# Hermes config\nmodel: nousresearch/hermes-3\ntemperature: 0.7\n",
        )
        .expect("write");

        let e = sample_entry("seleniumbase");
        let applied = apply(
            &path,
            &[Op::Upsert {
                entry: &e,
                force: false,
            }],
            false,
        )
        .expect("apply");
        assert_eq!(applied.reports[0].status, Status::Added);

        let content = fs::read_to_string(&path).expect("read");
        assert!(content.contains("# Hermes config"));
        assert!(content.contains("model: nousresearch/hermes-3"));
        assert!(content.contains("mcp_servers:\n  seleniumbase:\n"));

        let existing = read_existing(&path).expect("read_existing");
        assert_eq!(existing.get("seleniumbase"), Some(&Some(e.spec.clone())));

        let removed = apply(
            &path,
            &[Op::Remove {
                name: "seleniumbase",
            }],
            false,
        )
        .expect("remove");
        assert_eq!(removed.reports[0].status, Status::Removed);
        assert!(read_existing(&path).expect("after").is_empty());
    }
}

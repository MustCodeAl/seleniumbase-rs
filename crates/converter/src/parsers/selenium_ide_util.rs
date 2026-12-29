//! URL resolution and value-extraction helpers for Selenium IDE `.side` files.

use serde_json::{Map, Value};

use crate::parsers::common::parse_number_literal;
use crate::steps::Step;

fn has_http_scheme(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || url
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

fn normalize_dot_segments(path: &str) -> String {
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&stack.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// Resolves a Selenium IDE `open` target relative to a `.side` project `base_url`.
pub(crate) fn resolve_side_url(base_url: &str, target: &str) -> String {
    if target.is_empty() {
        return base_url.to_owned();
    }
    if has_http_scheme(target) || base_url.is_empty() {
        return target.to_owned();
    }
    let Some(scheme_end) = base_url.find("://") else {
        return target.to_owned();
    };
    let scheme = &base_url[..scheme_end];
    if let Some(rest) = target.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let after_scheme = &base_url[scheme_end + 3..];
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let origin = &base_url[..scheme_end + 3 + authority_end];
    let base_tail = &after_scheme[authority_end..];
    let base_no_hash = base_tail.split('#').next().unwrap_or("");
    let base_path = base_no_hash.split('?').next().unwrap_or("");

    if target.starts_with('#') {
        return format!("{origin}{base_no_hash}{target}");
    }
    if target.starts_with('?') {
        let p = if base_path.is_empty() { "/" } else { base_path };
        return format!("{origin}{p}{target}");
    }
    let (target_path, suffix) = match target.find(['?', '#']) {
        Some(idx) => (&target[..idx], &target[idx..]),
        None => (target, ""),
    };
    let merged = if target_path.starts_with('/') {
        normalize_dot_segments(target_path)
    } else {
        let dir = match base_path.rfind('/') {
            Some(slash) => &base_path[..=slash],
            None => "/",
        };
        normalize_dot_segments(&format!("{dir}{target_path}"))
    };
    format!("{origin}{merged}{suffix}")
}

pub(crate) fn apply_side_select(step: &mut Step, raw_value: &str) {
    if let Some(label) = raw_value.strip_prefix("label=") {
        step.text = Some(label.to_owned());
    } else if let Some(val) = raw_value.strip_prefix("value=") {
        step.value = Some(val.to_owned());
    } else if let Some(raw_idx) = raw_value.strip_prefix("index=")
        && let Some(idx) = parse_number_literal(raw_idx)
        && idx >= 0.0
    {
        step.index = Some(idx.trunc());
    } else if let Some(id) = raw_value.strip_prefix("id=") {
        step.value = Some(id.to_owned());
    } else {
        step.text = Some(raw_value.to_owned());
    }
}

pub(crate) fn pick_command_target(cmd: &Map<String, Value>) -> String {
    if let Some(target) = cmd.get("target").and_then(Value::as_str)
        && !target.trim().is_empty()
    {
        return target.to_owned();
    }
    if let Some(targets) = cmd.get("targets").and_then(Value::as_array) {
        for candidate in targets {
            if let Some(arr) = candidate.as_array()
                && let Some(first) = arr.first().and_then(Value::as_str)
                && !first.trim().is_empty()
            {
                return first.to_owned();
            }
        }
    }
    String::new()
}

pub(crate) fn value_as_string(val: Option<&Value>) -> String {
    match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn parse_window_size(raw: &str) -> Option<(f64, f64)> {
    let trimmed = raw.trim();
    let sep = trimmed.find(['x', 'X', ','])?;
    let w_str = trimmed[..sep].trim();
    let h_str = trimmed[sep + 1..].trim();
    if w_str.is_empty()
        || h_str.is_empty()
        || !w_str.bytes().all(|b| b.is_ascii_digit())
        || !h_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let w = w_str.parse::<f64>().ok()?;
    let h = h_str.parse::<f64>().ok()?;
    Some((w, h))
}

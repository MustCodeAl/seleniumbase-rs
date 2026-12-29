//! Pure text parsers for `Cargo.toml`, Rust test functions, and Gherkin `.feature` files.

use std::fs;
use std::path::Path;

use super::{
    DiscoveredFeature, DiscoveredScenario, DiscoveredTestCase, DiscoveryError, io_err, to_posix_rel,
};

pub(super) fn parse_cargo_toml(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(text) = fs::read_to_string(path) else {
        return (None, None);
    };
    let mut in_package = false;
    let mut name = None;
    let mut version = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("name")
            && let Some(val) = extract_toml_string(rest)
        {
            name = Some(val);
        } else if let Some(rest) = trimmed.strip_prefix("version")
            && let Some(val) = extract_toml_string(rest)
        {
            version = Some(val);
        }
    }
    (name, version)
}

fn extract_toml_string(after_key: &str) -> Option<String> {
    let trimmed = after_key.trim_start();
    let val = trimmed.strip_prefix('=')?.trim();
    let quoted = val.strip_prefix('"')?.split('"').next()?;
    if quoted.is_empty() {
        None
    } else {
        Some(quoted.to_owned())
    }
}

fn is_test_attribute(trimmed: &str) -> bool {
    let Some(inner) = trimmed.strip_prefix("#[").and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    let attr_path = inner.split(['(', ' ']).next().unwrap_or("").trim();
    matches!(attr_path, "test" | "rstest")
        || attr_path.ends_with("::test")
        || attr_path.ends_with("::rstest")
}

pub(super) fn parse_test_functions(path: &Path) -> Vec<DiscoveredTestCase> {
    let Ok(source) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut cases = Vec::new();
    let mut saw_test_attr = false;
    let mut saw_ignore_attr = false;
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("#[") {
            if is_test_attribute(trimmed) {
                saw_test_attr = true;
            }
            if trimmed.starts_with("#[ignore") {
                saw_ignore_attr = true;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if saw_test_attr {
            if let Some(fn_name) = parse_fn_name(trimmed) {
                cases.push(DiscoveredTestCase {
                    name: fn_name,
                    line: idx + 1,
                    ignored: saw_ignore_attr,
                });
            }
            saw_test_attr = false;
            saw_ignore_attr = false;
        } else {
            saw_ignore_attr = false;
        }
    }
    cases
}

fn parse_fn_name(line: &str) -> Option<String> {
    let rest = line.strip_prefix("pub ").unwrap_or(line).trim_start();
    let rest = rest.strip_prefix("async ").unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix("fn ")?.trim_start();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() { None } else { Some(name) }
}

fn scenario_header(trimmed: &str) -> Option<(&str, bool)> {
    trimmed
        .strip_prefix("Scenario Outline:")
        .or_else(|| trimmed.strip_prefix("Scenario Template:"))
        .map(|rest| (rest.trim(), true))
        .or_else(|| {
            trimmed
                .strip_prefix("Scenario:")
                .map(|rest| (rest.trim(), false))
        })
}

pub(super) fn parse_feature_file(
    root: &Path,
    path: &Path,
) -> Result<DiscoveredFeature, DiscoveryError> {
    let text = fs::read_to_string(path).map_err(|source| io_err(path, source))?;
    let rel = to_posix_rel(root, path);
    let mut feature_name = String::new();
    let mut feature_tags = Vec::new();
    let mut pending_tags = Vec::new();
    let mut scenarios = Vec::new();

    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('@') {
            for tok in trimmed.split_whitespace() {
                if let Some(tag) = tok.strip_prefix('@')
                    && !tag.is_empty()
                {
                    pending_tags.push(tag.to_owned());
                }
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Feature:") {
            feature_name = rest.trim().to_owned();
            feature_tags = std::mem::take(&mut pending_tags);
        } else if let Some((title, outline)) = scenario_header(trimmed) {
            let name = title.to_owned();
            let mut tags = feature_tags.clone();
            tags.extend(std::mem::take(&mut pending_tags));
            scenarios.push(DiscoveredScenario {
                filter: scenario_filter(&name),
                name,
                line: idx + 1,
                outline,
                tags,
            });
        } else {
            pending_tags.clear();
        }
    }

    Ok(DiscoveredFeature {
        path: rel,
        name: feature_name,
        tags: feature_tags,
        scenarios,
    })
}

/// Converts a scenario title to its snake_case `cargo test` filter name.
#[must_use]
pub fn scenario_filter(title: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = true;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    out.trim_end_matches('_').to_owned()
}

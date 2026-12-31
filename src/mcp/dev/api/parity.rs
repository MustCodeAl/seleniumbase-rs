//! `parity_lookup` and embedded `parity/api.toml` query/summary helpers.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::{Map, Value, json};

use super::{MAX_LIMIT, folded_eq};
use crate::error::closest_match;
use crate::mcp::ToolDef;
use crate::mcp::dev::NoBrowser;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::json_output;
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// The manifest of Python names, `parity/api.toml`.
const PARITY_TOML: &str = include_str!("../../../../parity/api.toml");

/// Default number of entries returned in `parity_lookup` listing mode.
const DEFAULT_LIST_LIMIT: usize = 25;

/// Accepted `status` filter values for `parity_lookup`.
const PARITY_STATUSES: [&str; 6] = [
    "implemented",
    "composed",
    "not-applicable",
    "planned",
    "missing",
    "partial",
];

/// Accepted `surface` filter values matching sections in `parity/api.toml`.
const PARITY_SURFACES: [&str; 10] = [
    "basecase",
    "cdp",
    "driver",
    "cli",
    "options_pytest",
    "options_sb",
    "options_driver",
    "mcp_cdp",
    "mcp_driver",
    "mcp_sb",
];

/// Returns the `parity_lookup` tool definition for `seleniumbase-dev`.
pub(super) fn tool() -> ToolDef<NoBrowser> {
    ToolDef::new(
        "parity_lookup",
        "Parity Lookup",
        "Look up a Python SeleniumBase 4.60.4 name (a BaseCase or sb.cdp method, a Driver() \
         method, a command, an option or an upstream MCP tool) and say what this library has \
         for it: its status (implemented, composed, not-applicable, planned), the Rust path, \
         and notes on any difference in behavior. With no exact match, lists close names. \
         Alternatively omit `python_name` and pass `status` and/or `surface` to list matching \
         parity entries capped by `limit`.",
        Effect::Inspect,
        Schema::new()
            .optional(
                "python_name",
                Prop::string(
                    "The Python name, such as `click`, `self.assert_text`, `sb.cdp.gui_click_x_y` \
                     or `uc_open_with_reconnect` (optional when `status` or `surface` is given)",
                ),
            )
            .optional(
                "status",
                Prop::choice(
                    &PARITY_STATUSES,
                    "Filter or list entries by parity status (`implemented`, `composed`, \
                     `not-applicable`, `planned`, `missing` for planned/unimplemented entries, \
                     or `partial` for entries with documented divergence)",
                ),
            )
            .optional(
                "surface",
                Prop::choice(
                    &PARITY_SURFACES,
                    "Filter or list entries in one Python API surface (`basecase`, `cdp`, \
                     `driver`, `cli`, `options_*`, `mcp_*`)",
                ),
            )
            .optional(
                "limit",
                Prop::integer("Most matches to return when listing by status or surface, 1 to 50")
                    .min(1.0)
                    .default(25),
            ),
        |_, args| std::future::ready(parity_lookup(&args)),
    )
}

/// The parsed manifest, in file order of its sections.
fn parity() -> &'static toml::Table {
    static PARITY: OnceLock<toml::Table> = OnceLock::new();
    PARITY.get_or_init(|| {
        PARITY_TOML.parse().unwrap_or_else(|error| {
            tracing::error!(%error, "embedded parity manifest TOML failed to parse");
            toml::Table::new()
        })
    })
}

/// What a section of the manifest lists, in words.
fn surface_meaning(surface: &str) -> &'static str {
    match surface {
        "basecase" => "a method of Python BaseCase and SB() (self.click, sb.click)",
        "cdp" => "a method of Python CDP Mode (sb.cdp.click)",
        "driver" => "a method of Python Driver()",
        "cli" => "a Python SeleniumBase command (sbase, seleniumbase)",
        "options_pytest" => "a pytest option of Python SeleniumBase",
        "options_sb" => "a keyword argument of Python SB()",
        "options_driver" => "a keyword argument of Python Driver()",
        "mcp_cdp" => "a tool of the upstream cdp MCP server",
        "mcp_driver" => "a tool of the upstream driver MCP server",
        "mcp_sb" => "a tool of the upstream sb MCP server",
        _ => "a Python name",
    }
}

/// `raw` as a bare Python name, and the section it is limited to, when the
/// prefix says so: `self.click` and `sb.click()` are `click`; `sb.cdp.click`
/// is `click` in `cdp`; `sbase mkdir` is `mkdir` in `cli`.
fn normalize(raw: &str) -> (String, Option<&'static str>) {
    let mut name = raw.trim();
    name = name.split('(').next().unwrap_or(name).trim();
    name = name.trim_start_matches("await ").trim();
    let mut section = None;
    loop {
        let before = name.len();
        for prefix in ["self.", "sb.", "SB.", "BaseCase.", "sb_cdp."] {
            name = name.strip_prefix(prefix).unwrap_or(name);
        }
        if let Some(rest) = name.strip_prefix("cdp.") {
            name = rest;
            section = Some("cdp");
        } else if let Some(rest) = name.strip_prefix("driver.") {
            name = rest;
            section = Some("driver");
        }
        for prefix in ["sbase ", "seleniumbase ", "sbrs "] {
            if let Some(rest) = name.strip_prefix(prefix) {
                name = rest.trim();
                section = Some("cli");
            }
        }
        if name.len() == before {
            break;
        }
    }
    (name.to_owned(), section)
}

/// One entry of the manifest as the tool shows it.
fn entry_json(surface: &str, name: &str, entry: &toml::Table) -> Value {
    let mut shown = Map::new();
    shown.insert("python_name".into(), Value::from(name));
    shown.insert("section".into(), Value::from(surface));
    shown.insert("is".into(), Value::from(surface_meaning(surface)));
    for key in ["status", "rust", "note", "reason", "divergence"] {
        if let Some(text) = entry.get(key).and_then(toml::Value::as_str) {
            shown.insert(key.into(), Value::from(text));
        }
    }
    Value::Object(shown)
}

/// Every entry of the manifest as `(section, name, entry)`.
fn entries(table: &toml::Table) -> impl Iterator<Item = (&str, &str, &toml::Table)> {
    table.iter().flat_map(|(surface, names)| {
        names
            .as_table()
            .into_iter()
            .flat_map(move |names| names.iter())
            .filter_map(move |(name, entry)| {
                entry
                    .as_table()
                    .map(|entry| (surface.as_str(), name.as_str(), entry))
            })
    })
}

/// Returns whether `entry` matches the requested `status` filter.
fn status_matches(wanted: &str, entry: &toml::Table) -> bool {
    let actual = entry
        .get("status")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    match wanted {
        "missing" => matches!(actual, "planned" | "missing"),
        "partial" => actual == "partial" || entry.get("divergence").is_some(),
        other => actual == other,
    }
}

/// Builds a compact JSON summary of `parity/api.toml` for `sbrs://dev/parity`.
pub(in crate::mcp::dev) fn summary() -> Value {
    summary_of(parity())
}

/// Iterates over every `(surface, name, entry)` in the embedded `parity/api.toml` manifest.
pub(in crate::mcp::dev) fn all_entries()
-> impl Iterator<Item = (&'static str, &'static str, &'static toml::Table)> {
    entries(parity())
}

fn summary_of(table: &toml::Table) -> Value {
    let mut by_status: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_surface: BTreeMap<&str, usize> = BTreeMap::new();
    let mut total = 0usize;
    for (surface, _, entry) in entries(table) {
        total += 1;
        *by_surface.entry(surface).or_default() += 1;
        let status = entry
            .get("status")
            .and_then(toml::Value::as_str)
            .unwrap_or("unknown");
        *by_status.entry(status).or_default() += 1;
    }
    json!({
        "python_version": crate::UPSTREAM_SELENIUMBASE_VERSION,
        "total": total,
        "by_status": by_status,
        "by_surface": by_surface,
    })
}

/// Lists manifest entries matching optional `status` and `surface` filters, capped at `limit`.
fn list_entries(
    table: &toml::Table,
    status: Option<&str>,
    surface: Option<&str>,
    limit: usize,
) -> Value {
    let mut total = 0usize;
    let mut shown = Vec::new();
    for (entry_surface, name, entry) in entries(table) {
        if surface.is_some_and(|wanted| wanted != entry_surface) {
            continue;
        }
        if status.is_some_and(|wanted| !status_matches(wanted, entry)) {
            continue;
        }
        total += 1;
        if shown.len() < limit {
            shown.push(entry_json(entry_surface, name, entry));
        }
    }
    let truncated = total > shown.len();
    let mut result = json!({
        "python_version": crate::UPSTREAM_SELENIUMBASE_VERSION,
        "mode": "list",
        "total": total,
        "returned": shown.len(),
        "truncated": truncated,
        "matches": shown,
    });
    if let Some(status) = status {
        result["status"] = Value::from(status);
    }
    if let Some(surface) = surface {
        result["surface"] = Value::from(surface);
    }
    if truncated {
        result["note"] = Value::from(format!(
            "{} more entries were cut by limit; filter by `surface` or `status`, or raise `limit`.",
            total - shown.len()
        ));
    }
    result
}

/// The answer for `raw` from `table`: exact matches, close names and the
/// nearest spelling, optionally narrowed by `status` and `surface`.
fn lookup_filtered(
    table: &toml::Table,
    raw: &str,
    status: Option<&str>,
    surface_filter: Option<&str>,
) -> Value {
    let (name, prefix_section) = normalize(raw);
    let matches_filters = |surface: &str, entry: &toml::Table| {
        prefix_section.is_none_or(|wanted| wanted == surface)
            && surface_filter.is_none_or(|wanted| wanted == surface)
            && status.is_none_or(|wanted| status_matches(wanted, entry))
    };
    let exact: Vec<Value> = entries(table)
        .filter(|(surface, entry_name, entry)| {
            matches_filters(surface, entry) && *entry_name == name
        })
        .map(|(surface, name, entry)| entry_json(surface, name, entry))
        .collect();
    let lower = name.to_lowercase();
    let exact = if exact.is_empty() {
        entries(table)
            .filter(|(surface, entry_name, entry)| {
                matches_filters(surface, entry) && folded_eq(entry_name, &lower)
            })
            .map(|(surface, name, entry)| entry_json(surface, name, entry))
            .collect()
    } else {
        exact
    };
    let mut result = json!({
        "python_name": raw,
        "looked_up": name,
        "python_version": crate::UPSTREAM_SELENIUMBASE_VERSION,
        "found": !exact.is_empty(),
        "matches": exact,
    });
    if result["found"] == Value::Bool(true) {
        return result;
    }
    let close: Vec<Value> = entries(table)
        .filter(|(surface, entry_name, entry)| {
            matches_filters(surface, entry)
                && !lower.is_empty()
                && (entry_name.to_lowercase().contains(&lower)
                    || (entry_name.len() >= 4 && lower.contains(&entry_name.to_lowercase())))
        })
        .take(10)
        .map(|(surface, name, entry)| entry_json(surface, name, entry))
        .collect();
    let nearest = closest_match(
        &name,
        entries(table)
            .filter(|(surface, _, entry)| matches_filters(surface, entry))
            .map(|(_, name, _)| name),
    );
    result["close_matches"] = Value::from(close);
    if let Some(nearest) = nearest {
        result["did_you_mean"] = Value::from(nearest);
    }
    result["note"] = Value::from(format!(
        "No Python SeleniumBase {} name matches exactly. The close matches contain the name, \
         or look like a typo of it; find_api searches the Rust methods by name or by what they do.",
        crate::UPSTREAM_SELENIUMBASE_VERSION,
    ));
    result
}

fn opt_choice<'a>(
    args: &Args,
    name: &str,
    allowed: &[&'a str],
) -> Result<Option<&'a str>, ToolError> {
    if args.opt_str(name)?.is_some()
        && let Some(&fallback) = allowed.first()
    {
        args.choice(name, allowed, fallback).map(Some)
    } else {
        Ok(None)
    }
}

fn parity_lookup(args: &Args) -> Result<Output, ToolError> {
    let raw = args.opt_str("python_name")?;
    let status = opt_choice(args, "status", &PARITY_STATUSES)?;
    let surface = opt_choice(args, "surface", &PARITY_SURFACES)?;
    let limit = match args.opt_usize("limit")? {
        None => DEFAULT_LIST_LIMIT,
        Some(n) if (1..=MAX_LIMIT).contains(&n) => n,
        Some(_) => {
            return Err(ToolError::invalid(
                "limit",
                format!("must be between 1 and {MAX_LIMIT}"),
            ));
        }
    };

    if let Some(raw) = raw {
        if raw.trim().is_empty() {
            return Err(ToolError::invalid("python_name", "give a Python name"));
        }
        return json_output(lookup_filtered(parity(), raw, status, surface));
    }

    if status.is_some() || surface.is_some() {
        return json_output(list_entries(parity(), status, surface, limit));
    }

    Err(ToolError::invalid(
        "python_name",
        "give a Python name, or filter by `status` or `surface`",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(table: &toml::Table, raw: &str) -> Value {
        lookup_filtered(table, raw, None, None)
    }

    fn manifest() -> toml::Table {
        r#"
[basecase."click"]
status = "implemented"
rust = "BaseCase::click"

[basecase."assert_text"]
status = "implemented"
rust = "BaseCase::assert_text"

[basecase."uc_open_with_reconnect"]
status = "composed"
rust = "BaseCase::uc_open"
note = "Reconnects after the page loads."
divergence = "The reconnect time is fixed."

[basecase."legacy_only"]
status = "not-applicable"
reason = "Python-only helper."

[cdp."click"]
status = "implemented"
rust = "Page::click"

[cli."mkdir"]
status = "implemented"
rust = "sbrs mkdir"

[basecase."get_pdf_text"]
status = "planned"
note = "Needs the pdf feature."
"#
        .parse()
        .expect("parse value")
    }

    #[test]
    fn prefixes_and_calls_are_stripped_from_a_python_name() {
        assert_eq!(normalize("self.click"), ("click".into(), None));
        assert_eq!(normalize("sb.click('#a')"), ("click".into(), None));
        assert_eq!(
            normalize("await sb.assert_text(x)"),
            ("assert_text".into(), None)
        );
        assert_eq!(normalize("sb.cdp.click"), ("click".into(), Some("cdp")));
        assert_eq!(normalize("sbase mkdir"), ("mkdir".into(), Some("cli")));
        assert_eq!(normalize("  click  "), ("click".into(), None));
    }

    #[test]
    fn an_exact_name_gives_the_status_and_the_rust_path_in_every_section() {
        let table = manifest();
        let answer = lookup(&table, "self.click");
        assert_eq!(answer["found"], true);
        let sections: Vec<&str> = answer["matches"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .map(|m| {
                m["section"]
                    .as_str()
                    .expect("JSON value should be a string")
            })
            .collect();
        assert_eq!(sections, ["basecase", "cdp"]);
        assert_eq!(answer["matches"][0]["rust"], "BaseCase::click");
        assert_eq!(answer["matches"][0]["status"], "implemented");
        assert_eq!(
            answer["python_version"],
            crate::UPSTREAM_SELENIUMBASE_VERSION
        );

        let only_cdp = lookup(&table, "sb.cdp.click");
        assert_eq!(
            only_cdp["matches"]
                .as_array()
                .expect("JSON value should be an array")
                .len(),
            1
        );
        assert_eq!(only_cdp["matches"][0]["rust"], "Page::click");
    }

    #[test]
    fn notes_and_divergence_come_with_the_entry() {
        let answer = lookup(&manifest(), "uc_open_with_reconnect");
        assert_eq!(answer["matches"][0]["status"], "composed");
        assert_eq!(
            answer["matches"][0]["note"],
            "Reconnects after the page loads."
        );
        assert_eq!(
            answer["matches"][0]["divergence"],
            "The reconnect time is fixed."
        );
    }

    #[test]
    fn with_no_exact_name_the_answer_lists_close_ones_and_the_nearest_spelling() {
        let answer = lookup(&manifest(), "asert_text");
        assert_eq!(answer["found"], false);
        assert_eq!(answer["did_you_mean"], "assert_text");

        let answer = lookup(&manifest(), "reconnect");
        assert_eq!(answer["found"], false);
        let close = answer["close_matches"]
            .as_array()
            .expect("JSON value should be an array");
        assert_eq!(close[0]["python_name"], "uc_open_with_reconnect");
    }

    #[test]
    fn list_entries_filters_by_status_surface_and_caps_by_limit() {
        let table = manifest();

        let missing = list_entries(&table, Some("missing"), None, 10);
        assert_eq!(missing["mode"], "list");
        assert_eq!(missing["total"], 1);
        assert_eq!(missing["matches"][0]["python_name"], "get_pdf_text");

        let partial = list_entries(&table, Some("partial"), None, 10);
        assert_eq!(partial["total"], 1);
        assert_eq!(
            partial["matches"][0]["python_name"],
            "uc_open_with_reconnect"
        );

        let na = list_entries(&table, Some("not-applicable"), Some("basecase"), 10);
        assert_eq!(na["total"], 1);
        assert_eq!(na["matches"][0]["python_name"], "legacy_only");

        let capped = list_entries(&table, Some("implemented"), None, 2);
        assert_eq!(capped["total"], 4);
        assert_eq!(capped["returned"], 2);
        assert_eq!(capped["truncated"], true);
        assert!(
            capped["note"]
                .as_str()
                .expect("JSON value should be a string")
                .contains("2 more entries")
        );

        let cdp_only = list_entries(&table, None, Some("cdp"), 10);
        assert_eq!(cdp_only["total"], 1);
        assert_eq!(cdp_only["matches"][0]["python_name"], "click");
    }

    #[test]
    fn summary_counts_entries_by_status_and_surface() {
        let report = summary_of(&manifest());
        assert_eq!(report["total"], 7);
        assert_eq!(report["by_status"]["implemented"], 4);
        assert_eq!(report["by_status"]["composed"], 1);
        assert_eq!(report["by_status"]["not-applicable"], 1);
        assert_eq!(report["by_status"]["planned"], 1);
        assert_eq!(report["by_surface"]["basecase"], 5);
        assert_eq!(report["by_surface"]["cdp"], 1);
        assert_eq!(report["by_surface"]["cli"], 1);
    }

    #[test]
    fn the_embedded_manifest_knows_click() {
        let answer = lookup(parity(), "click");
        assert_eq!(answer["found"], true, "{answer}");
    }

    #[tokio::test]
    async fn parity_lookup_supports_listing_mode_and_rejects_bad_arguments() {
        let host = crate::mcp::dev::host(crate::mcp::Settings::new("out"));
        let args = |value: Value| {
            value
                .as_object()
                .cloned()
                .expect("expected cloned option value")
        };

        let listed = host
            .call(
                "parity_lookup",
                args(json!({ "status": "not-applicable", "surface": "basecase", "limit": 3 })),
            )
            .await
            .expect("invoke call");
        let payload = listed.as_json().expect("as json should succeed");
        assert_eq!(payload["mode"], "list");
        assert!(
            payload["returned"]
                .as_u64()
                .expect("JSON value should be u64")
                <= 3
        );

        for bad in [
            json!({}),
            json!({ "python_name": "  " }),
            json!({ "status": "bogus" }),
            json!({ "surface": "bogus" }),
            json!({ "surface": "cdp", "limit": 0 }),
            json!({ "surface": "cdp", "limit": 51 }),
        ] {
            let err = host
                .call("parity_lookup", args(bad.clone()))
                .await
                .expect_err("call task should fail");
            assert!(
                matches!(err, ToolError::InvalidArgument { .. }),
                "{bad}: {err}"
            );
        }
    }
}

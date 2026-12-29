//! Accessibility and interactive-element snapshotting for `sbrs session snapshot`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use seleniumbase_rs::SeleniumBaseError;
use seleniumbase_rs::sb_cdp::Page;
use serde_json::{Value, json};

/// Maximum DOM elements included in one snapshot to keep output bounded on huge pages.
const MAX_SNAPSHOT_ELEMENTS: usize = 500;

/// One element captured in a page snapshot with a stable ref (`e1`, `e2`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnapshotElement {
    pub(crate) ref_id: String,
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) tag: String,
    pub(crate) selector: String,
    pub(crate) value: Option<String>,
    pub(crate) href: Option<String>,
    pub(crate) disabled: bool,
    pub(crate) checked: Option<bool>,
    pub(crate) interactive: bool,
    pub(crate) depth: usize,
}

impl SnapshotElement {
    /// Serializes this snapshot element to JSON.
    #[must_use]
    pub(crate) fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("ref".to_owned(), json!(self.ref_id));
        obj.insert("role".to_owned(), json!(self.role));
        obj.insert("name".to_owned(), json!(self.name));
        obj.insert("tag".to_owned(), json!(self.tag));
        obj.insert("selector".to_owned(), json!(self.selector));
        if let Some(value) = &self.value {
            obj.insert("value".to_owned(), json!(value));
        }
        if let Some(href) = &self.href {
            obj.insert("href".to_owned(), json!(href));
        }
        if self.disabled {
            obj.insert("disabled".to_owned(), json!(true));
        }
        if let Some(checked) = self.checked {
            obj.insert("checked".to_owned(), json!(checked));
        }
        obj.insert("interactive".to_owned(), json!(self.interactive));
        obj.insert("depth".to_owned(), json!(self.depth));
        Value::Object(obj)
    }

    fn matches_query(&self, needle_lower: &str) -> bool {
        let hit = |haystack: &str| contains_ci(haystack, needle_lower);
        hit(&self.ref_id)
            || hit(&self.role)
            || hit(&self.name)
            || hit(&self.tag)
            || hit(&self.selector)
            || self.href.as_deref().is_some_and(hit)
            || self.value.as_deref().is_some_and(hit)
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if needle_lower.is_ascii() {
        let n = needle_lower.as_bytes();
        let h = haystack.as_bytes();
        return h.len() >= n.len()
            && h.windows(n.len())
                .any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
    }
    haystack
        .to_lowercase()
        .contains(&needle_lower.to_lowercase())
}

/// Complete page snapshot returned by `sbrs session snapshot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageSnapshot {
    pub(crate) session: String,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) full: bool,
    pub(crate) find: Option<String>,
    pub(crate) elements: Vec<SnapshotElement>,
}

/// Captures a DOM/accessibility snapshot of `page` over CDP and applies optional `--find` filtering.
pub(crate) async fn capture_snapshot(
    page: &Page,
    session: &str,
    full: bool,
    find: Option<&str>,
) -> Result<PageSnapshot, SeleniumBaseError> {
    let url = page.url().await?;
    let title = page.title().await?;
    let script = build_snapshot_script(full, MAX_SNAPSHOT_ELEMENTS);
    let raw = page.evaluate(&script).await?;
    let parsed = parse_raw_elements(&raw);
    let elements = filter_elements(parsed, find);
    Ok(PageSnapshot {
        session: session.to_owned(),
        url,
        title,
        full,
        find: find
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_owned),
        elements,
    })
}

/// Parses raw JS snapshot items into sequentially numbered [`SnapshotElement`] values (`e1`, `e2`, ...).
#[must_use]
pub(crate) fn parse_raw_elements(raw: &Value) -> Vec<SnapshotElement> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut elements = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let selector = obj
            .get("selector")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if selector.is_empty() {
            continue;
        }
        let role = obj
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("generic")
            .trim()
            .to_owned();
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let tag = obj
            .get("tag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let value = obj.get("value").and_then(Value::as_str).map(str::to_owned);
        let href = obj
            .get("href")
            .and_then(Value::as_str)
            .filter(|h| !h.is_empty())
            .map(str::to_owned);
        let disabled = obj
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let checked = obj.get("checked").and_then(Value::as_bool);
        let interactive = obj
            .get("interactive")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let depth = obj
            .get("depth")
            .and_then(Value::as_u64)
            .and_then(|d| usize::try_from(d).ok())
            .unwrap_or(0);
        let ref_id = format!("e{}", elements.len() + 1);
        elements.push(SnapshotElement {
            ref_id,
            role,
            name,
            tag,
            selector: selector.to_owned(),
            value,
            href,
            disabled,
            checked,
            interactive,
            depth,
        });
    }
    elements
}

/// Filters `elements` case-insensitively when `find` is a non-empty substring.
#[must_use]
pub(crate) fn filter_elements(
    elements: Vec<SnapshotElement>,
    find: Option<&str>,
) -> Vec<SnapshotElement> {
    let Some(query) = find.map(str::trim).filter(|q| !q.is_empty()) else {
        return elements;
    };
    let needle = query.to_ascii_lowercase();
    elements
        .into_iter()
        .filter(|el| el.matches_query(&needle))
        .collect()
}

/// Builds a `ref -> selector` lookup table from `elements` to persist on the session.
#[must_use]
pub(crate) fn ref_map(elements: &[SnapshotElement]) -> BTreeMap<String, String> {
    elements
        .iter()
        .map(|el| (el.ref_id.clone(), el.selector.clone()))
        .collect()
}

/// Renders `snapshot` as a human-readable outline with refs, roles, names, and state badges.
#[must_use]
pub(crate) fn format_text(snapshot: &PageSnapshot) -> String {
    let mut out = String::new();
    let title = if snapshot.title.is_empty() {
        "(untitled)"
    } else {
        snapshot.title.as_str()
    };
    let _ = writeln!(out, "Page: {title} ({})", snapshot.url);
    if let Some(query) = &snapshot.find {
        let _ = writeln!(
            out,
            "Filter: \"{query}\" ({} matches)",
            snapshot.elements.len()
        );
    }
    if snapshot.elements.is_empty() {
        let _ = writeln!(out, "  (no matching elements)");
        return out;
    }
    for el in &snapshot.elements {
        let indent = "  ".repeat(el.depth.min(6) + 1);
        let _ = write!(out, "{indent}[{}] {}", el.ref_id, el.role);
        if !el.name.is_empty() {
            let _ = write!(out, " {:?}", el.name);
        }
        if let Some(value) = &el.value
            && !value.is_empty()
        {
            let _ = write!(out, " value={value:?}");
        }
        if let Some(href) = &el.href {
            let _ = write!(out, " -> {href}");
        }
        if let Some(checked) = el.checked {
            let _ = write!(out, " [{}]", if checked { "checked" } else { "unchecked" });
        }
        if el.disabled {
            let _ = write!(out, " [disabled]");
        }
        let _ = writeln!(out);
    }
    out
}

/// Serializes `snapshot` as structured JSON for `sbrs session snapshot --json`.
#[must_use]
pub(crate) fn to_json(snapshot: &PageSnapshot) -> Value {
    json!({
        "session": snapshot.session,
        "url": snapshot.url,
        "title": snapshot.title,
        "full": snapshot.full,
        "find": snapshot.find,
        "count": snapshot.elements.len(),
        "elements": snapshot.elements.iter().map(SnapshotElement::to_json).collect::<Vec<_>>(),
    })
}

fn build_snapshot_script(full: bool, limit: usize) -> String {
    let scope = if full {
        seleniumbase_rs::js_code::dom_a11y::SnapshotScope::Full
    } else {
        seleniumbase_rs::js_code::dom_a11y::SnapshotScope::Interactive
    };
    seleniumbase_rs::js_code::dom_a11y::snapshot_script(scope, limit)
}

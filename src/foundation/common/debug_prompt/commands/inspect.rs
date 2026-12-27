use serde_json::Value;

use super::super::PromptPage;
use super::super::render::{highlight_html, highlight_json, render_table};
use super::format::ColorMode;
use crate::common::color::{palette, sanitize};
use crate::error::SeleniumBaseError;

/// Whether evaluated JSON values are formatted across multiple lines or on one line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum JsonFormat {
    Compact,
    Pretty,
}

/// Whether `text_script` reads visible text or outer HTML.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DomReadKind {
    VisibleText,
    OuterHtml,
}

/// The expression `find` evaluates: the total match count, up to 10 matching
/// elements (tag, id, class, visibility, enabled state, text), and the first
/// element's bounding box and viewport status, or the selector's syntax error.
pub(in crate::common::debug_prompt) fn find_script(selector: &str) -> String {
    let selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        "(function(s){{var n;try{{n=document.querySelectorAll(s)}}catch(e){{return {{error:String(e)}}}}\
         var items=[],limit=Math.min(n.length,10);\
         for(var i=0;i<limit;i++){{var e=n[i],b=e.getBoundingClientRect(),c=getComputedStyle(e);\
         var cls=typeof e.className==='string'?e.className.trim():(e.getAttribute&&e.getAttribute('class')||'').trim();\
         items.push({{index:i+1,tag:e.tagName.toLowerCase(),id:e.id||'',className:cls,\
         visible:!!(b.width&&b.height)&&c.visibility!=='hidden'&&c.display!=='none',\
         enabled:!e.disabled,\
         text:(e.innerText||e.textContent||'').trim().replace(/\\s+/g,' ').slice(0,120)}})}};\
         var r={{selector:s,count:n.length,items:items}};\
         if(n.length){{var fb=n[0].getBoundingClientRect();\
         r.firstBox=[Math.round(fb.x),Math.round(fb.y),Math.round(fb.width),Math.round(fb.height)];\
         r.inViewport=fb.bottom>0&&fb.right>0&&fb.top<innerHeight&&fb.left<innerWidth}}\
         return r}})({selector})"
    )
}

/// The expression `cookies` evaluates: every non-HttpOnly cookie visible to
/// `document.cookie` as `{name, value}` objects.
const fn cookies_script() -> &'static str {
    "(function(){var raw=document.cookie||'';if(!raw.trim())return [];\
     return raw.split(';').map(function(p){var i=p.indexOf('=');\
     if(i<0)return {name:p.trim(),value:''};\
     return {name:p.slice(0,i).trim(),value:p.slice(i+1).trim()}}).filter(function(c){return c.name.length>0})})()"
}

/// The expression `storage` evaluates: all keys and values from `localStorage`
/// and `sessionStorage`, catching security errors on restricted origins.
const fn storage_script() -> &'static str {
    "(function(){var rows=[];function collect(area,store){try{\
     for(var i=0;i<store.length;i++){var k=store.key(i);\
     if(k!==null)rows.push({area:area,key:k,value:String(store.getItem(k)||'')})}}\
     catch(e){rows.push({area:area,key:'<inaccessible>',value:String(e)})}}\
     collect('local',window.localStorage);collect('session',window.sessionStorage);return rows})()"
}

/// The expression `text` and `html` evaluate: the first 2000 characters of the
/// visible text or the HTML of `selector`, or of the whole page when it is empty.
fn text_script(selector: &str, kind: DomReadKind) -> String {
    let selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_owned());
    let read = match kind {
        DomReadKind::OuterHtml => "e.outerHTML",
        DomReadKind::VisibleText => "(e.innerText||e.textContent||'')",
    };
    format!(
        "(function(s){{var e;try{{e=s?document.querySelector(s):\
         (document.body||document.documentElement)}}catch(x){{return 'error: '+x}}\
         if(!e)return 'no element matches '+s;\
         var t=String({read});return t.length>2000?t.slice(0,2000)+' ... ('+t.length+' characters)':t}})({selector})"
    )
}

/// Formats an evaluation failure safely with optional color on the label.
fn format_eval_error(error: &SeleniumBaseError, color: ColorMode) -> String {
    format!(
        "{} {}",
        palette::ERROR.paint("error:", color.is_colored()),
        sanitize(&error.to_string())
    )
}

/// The value of `expression` as JSON (highlighted when `color` is colored), or the error.
pub(super) async fn evaluate(
    page: &dyn PromptPage,
    expression: &str,
    format: JsonFormat,
    color: ColorMode,
) -> String {
    // A trailing `;` is fine at a prompt, but not inside `return (..)`.
    let expression = expression.trim_end_matches(|c: char| c == ';' || c.is_whitespace());
    match page.evaluate(expression).await {
        Ok(value) => {
            let json = match format {
                JsonFormat::Pretty => {
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                }
                JsonFormat::Compact => value.to_string(),
            };
            highlight_json(&json, color.is_colored())
        }
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `text [css]` and returns sanitized plain text.
pub(super) async fn evaluate_text(
    page: &dyn PromptPage,
    selector: &str,
    color: ColorMode,
) -> String {
    match page
        .evaluate(&text_script(selector, DomReadKind::VisibleText))
        .await
    {
        Ok(Value::String(text)) => sanitize(&text),
        Ok(value) => highlight_json(&value.to_string(), color.is_colored()),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `html [css]` and returns syntax-highlighted HTML when `color` is colored.
pub(super) async fn evaluate_html(
    page: &dyn PromptPage,
    selector: &str,
    color: ColorMode,
) -> String {
    match page
        .evaluate(&text_script(selector, DomReadKind::OuterHtml))
        .await
    {
        Ok(Value::String(html)) => highlight_html(&html, color.is_colored()),
        Ok(value) => highlight_json(&value.to_string(), color.is_colored()),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `find <css>` and renders matching elements as a Unicode table.
pub(super) async fn inspect_find(
    page: &dyn PromptPage,
    selector: &str,
    color: ColorMode,
) -> String {
    match page.evaluate(&find_script(selector)).await {
        Ok(value) => format_find_result(selector, &value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `cookies` / `ck` and renders a `Name | Value` Unicode table.
pub(super) async fn inspect_cookies(page: &dyn PromptPage, color: ColorMode) -> String {
    match page.evaluate(cookies_script()).await {
        Ok(value) => format_cookies_result(&value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `storage` / `ls` and renders an `Area | Key | Value` Unicode table.
pub(super) async fn inspect_storage(page: &dyn PromptPage, color: ColorMode) -> String {
    match page.evaluate(storage_script()).await {
        Ok(value) => format_storage_result(&value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

fn non_empty_or_dash(value: Option<&str>) -> String {
    match value.map(str::trim) {
        Some(text) if !text.is_empty() => text.to_owned(),
        _ => "-".to_owned(),
    }
}

fn bool_cell(value: Option<bool>) -> String {
    match value {
        Some(true) => "yes".to_owned(),
        Some(false) => "no".to_owned(),
        None => "-".to_owned(),
    }
}

fn format_coord(value: &Value) -> String {
    if let Some(int_val) = value.as_i64() {
        return int_val.to_string();
    }
    if let Some(float_val) = value.as_f64()
        && float_val.is_finite()
    {
        let rounded = float_val.round();
        let normalized = if rounded == 0.0 { 0.0 } else { rounded };
        return format!("{normalized:.0}");
    }
    "0".to_owned()
}

/// Formats the structured JSON returned by `find_script` as a summary line
/// and a Unicode table of up to 10 matched elements.
fn format_find_result(selector: &str, value: &Value, color: ColorMode) -> String {
    const HEADERS: [&str; 7] = ["#", "Tag", "Id", "Class", "Vis", "En", "Text"];
    const WIDTHS: [usize; 7] = [3, 12, 18, 22, 3, 3, 36];
    let colored = color.is_colored();

    if let Some(err) = value.get("error").and_then(Value::as_str) {
        return format!(
            "{} {}",
            palette::ERROR.paint("selector error:", colored),
            sanitize(err)
        );
    }
    let Some(count) = value.get("count").and_then(Value::as_u64) else {
        if value.is_null() {
            return render_table(
                &HEADERS,
                &[],
                &WIDTHS,
                &format!("no elements matched {}", sanitize(selector)),
                colored,
            );
        }
        let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
        return highlight_json(&pretty, colored);
    };

    let items = value
        .get("items")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let shown = u64::try_from(items.len()).unwrap_or(u64::MAX);
    let showing = if count > shown {
        format!("{count} matches, showing first {}", items.len())
    } else if count == 1 {
        "1 match".to_owned()
    } else {
        format!("{count} matches")
    };
    let mut header = format!(
        "find {} ({showing})",
        palette::STEP.paint(sanitize(selector), colored)
    );
    if let Some([x, y, width, height]) = value
        .get("firstBox")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        let x = format_coord(x);
        let y = format_coord(y);
        let width_str = format_coord(width);
        let height_str = format_coord(height);
        let vp = match value.get("inViewport").and_then(Value::as_bool) {
            Some(true) => "in viewport",
            Some(false) => "off-screen",
            None => "viewport unknown",
        };
        header.push_str(&format!(
            "  first box: ({x}, {y}) {width_str}x{height_str} [{vp}]"
        ));
    }

    let rows: Vec<Vec<String>> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let num = item
                .get("index")
                .and_then(Value::as_u64)
                .map_or_else(|| (idx + 1).to_string(), |n| n.to_string());
            let tag = non_empty_or_dash(item.get("tag").and_then(Value::as_str));
            let id = non_empty_or_dash(item.get("id").and_then(Value::as_str));
            let class = non_empty_or_dash(item.get("className").and_then(Value::as_str));
            let visible = bool_cell(item.get("visible").and_then(Value::as_bool));
            let enabled = bool_cell(item.get("enabled").and_then(Value::as_bool));
            let text = item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            vec![num, tag, id, class, visible, enabled, text]
        })
        .collect();

    let table = render_table(
        &HEADERS,
        &rows,
        &WIDTHS,
        &format!("no elements matched {}", sanitize(selector)),
        colored,
    );
    format!("{header}\n{table}")
}

/// Formats `cookies_script` output (or a raw `document.cookie` string) as a
/// `Name | Value` Unicode table.
fn format_cookies_result(value: &Value, color: ColorMode) -> String {
    const EMPTY: &str =
        "No cookies visible to JavaScript (HttpOnly cookies are hidden from document.cookie).";
    let rows: Vec<Vec<String>> = match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str)?.trim();
                if name.is_empty() {
                    return None;
                }
                let val = item
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                Some(vec![name.to_owned(), val])
            })
            .collect(),
        Value::String(raw) => raw
            .split(';')
            .filter_map(|part| {
                let part = part.trim();
                if part.is_empty() {
                    return None;
                }
                let (name, val) = part.split_once('=').unwrap_or((part, ""));
                let name = name.trim();
                if name.is_empty() {
                    return None;
                }
                Some(vec![name.to_owned(), val.trim().to_owned()])
            })
            .collect(),
        _ => Vec::new(),
    };
    const COOKIE_COL_WIDTHS: [usize; 2] = [28, 56];
    let table = render_table(
        &["Name", "Value"],
        &rows,
        &COOKIE_COL_WIDTHS,
        EMPTY,
        color.is_colored(),
    );
    if rows.is_empty() {
        table
    } else {
        format!(
            "Cookies ({} visible to JS; HttpOnly cookies omitted)\n{table}",
            rows.len()
        )
    }
}

/// Formats `storage_script` output as an `Area | Key | Value` Unicode table.
fn format_storage_result(value: &Value, color: ColorMode) -> String {
    const EMPTY: &str = "No entries in localStorage or sessionStorage.";
    let rows: Vec<Vec<String>> = value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let area = item.get("area").and_then(Value::as_str)?;
                    let key = item.get("key").and_then(Value::as_str)?;
                    let val = item
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    Some(vec![area.to_owned(), key.to_owned(), val])
                })
                .collect()
        })
        .unwrap_or_default();
    const STORAGE_COL_WIDTHS: [usize; 3] = [10, 28, 48];
    let table = render_table(
        &["Area", "Key", "Value"],
        &rows,
        &STORAGE_COL_WIDTHS,
        EMPTY,
        color.is_colored(),
    );
    if rows.is_empty() {
        table
    } else {
        let unit = if rows.len() == 1 { "entry" } else { "entries" };
        format!("Web Storage ({} {unit})\n{table}", rows.len())
    }
}

//! The viewer of a trace: one self-contained HTML file.
//!
//! Everything in a trace that came from a page or a caller is untrusted, and
//! the file is opened in a browser, so this module is where it is made safe:
//! the data goes in as JSON that cannot end its `<script>` element, the viewer's
//! own script is fixed and builds the page with `textContent`, the file carries
//! a Content-Security-Policy that lets only that script run and loads nothing,
//! and the one HTML string from a page (a DOM snapshot) is shown in a frame with
//! an empty `sandbox`.

use base64::Engine as _;
use ring::digest::{SHA256, digest};
use serde_json::Value;

use crate::error::SeleniumBaseError;

/// The script that draws the data. Fixed: it is the only script the page's
/// policy allows, by hash.
const VIEWER_JS: &str = include_str!("viewer.js");

/// The viewer's style sheet.
const VIEWER_CSS: &str = include_str!("viewer.css");

/// `value` as JSON that is safe inside `<script type="application/json">`.
///
/// `serde_json` writes `<`, `>` and `&` as they are, so a console line holding
/// `</script><script>` would end the element and start another. Outside a string
/// JSON has none of these characters, so writing each as a `\u` escape changes
/// nothing for `JSON.parse` and nothing for the HTML parser to find. U+2028 and
/// U+2029 are escaped too, for the sake of any reader that treats them as line
/// ends.
///
/// # Errors
///
/// [`ErrorKind::Json`](crate::ErrorKind::Json) if the value cannot be serialised.
pub(super) fn script_json(value: &Value) -> Result<String, SeleniumBaseError> {
    let json = serde_json::to_string(value)?;
    let mut safe = String::with_capacity(json.len());
    let mut last = 0;
    for (idx, ch) in json.char_indices() {
        let escaped = match ch {
            '<' => "\\u003c",
            '>' => "\\u003e",
            '&' => "\\u0026",
            '\u{2028}' => "\\u2028",
            '\u{2029}' => "\\u2029",
            _ => continue,
        };
        safe.push_str(&json[last..idx]);
        safe.push_str(escaped);
        last = idx + ch.len_utf8();
    }
    safe.push_str(&json[last..]);
    Ok(safe)
}

/// The Content-Security-Policy of the file: nothing loads (`default-src
/// 'none'`), the one script is allowed by its hash, inline styles are allowed
/// (the viewer's and a snapshot's), and images are allowed only as `data:` URIs
/// (the screenshots).
fn policy() -> &'static str {
    static POLICY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    POLICY.get_or_init(|| {
        let hash = base64::engine::general_purpose::STANDARD
            .encode(digest(&SHA256, VIEWER_JS.as_bytes()).as_ref());
        format!(
            "default-src 'none'; script-src 'sha256-{hash}'; style-src 'unsafe-inline'; img-src data:"
        )
    })
}

/// The viewer for `data` (see `Trace` for its shape) as the text of an HTML file.
///
/// # Errors
///
/// [`ErrorKind::Json`](crate::ErrorKind::Json) if the data cannot be serialised.
pub(super) fn render(data: &Value) -> Result<String, SeleniumBaseError> {
    let policy = policy();
    let data = script_json(data)?;
    Ok(format!(
        "<!doctype html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Trace</title>\n\
         <style>{VIEWER_CSS}</style>\n\
         </head>\n\
         <body>\n\
         <div id=\"app\"></div>\n\
         <script type=\"application/json\" id=\"trace-data\">{data}</script>\n\
         <script>{VIEWER_JS}</script>\n\
         </body>\n\
         </html>\n"
    ))
}

/// The bytes a screenshot of `len` bytes takes inside the viewer's data: its
/// base64 text between quotes.
pub(super) fn screenshot_len(len: usize) -> usize {
    len.div_ceil(3).saturating_mul(4).saturating_add(2)
}

/// The bytes `text` takes inside the viewer's data, quotes included: the
/// exact length of the escaping `serde_json` + [`script_json`] apply, without allocating.
pub(super) fn text_len(text: &str) -> usize {
    let mut len: usize = 2; // opening and closing JSON quotes
    for ch in text.chars() {
        let delta = match ch {
            '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => 6,
            other => other.len_utf8(),
        };
        len = len.saturating_add(delta);
    }
    len
}

#[cfg(test)]
mod tests {
    use crate::sb_cdp::trace::viewer::*;
    use serde_json::json;

    /// Data with the strings a hostile page or caller would use.
    fn hostile() -> Value {
        json!({
            "version": 1,
            "started_at": "</script><script>alert('start')</script>",
            "duration_ms": 10,
            "actions": [{
                "id": 1,
                "name": "click",
                "selector": "#a\"></script><img src=x onerror=alert(1)><script>alert('selector')</script>",
                "detail": "<!-- not a comment",
                "start_ms": 0,
                "end_ms": 5,
                "ok": false,
                "error": "</SCRIPT ><script>alert('error')</script>",
                "url": "https://evil.test/?q=</script><script>alert(1)</script>",
                "title": "</title><script>alert('title')</script>",
                "screenshot": null,
                "snapshot": "<!doctype html><script>alert('snapshot')</script><body onload=alert(1)>",
            }],
            "console": [
                { "at_ms": 1, "level": "error", "text": "</script><script>alert('console')</script>", "action": 1 },
                { "at_ms": 2, "level": "log", "text": "line\u{2028}separator \u{2029} & <b>bold</b>" },
            ],
            "network": [],
            "limits": {},
        })
    }

    /// How often `needle` occurs in `text`, ignoring ASCII case.
    fn count(text: &str, needle: &str) -> usize {
        text.to_ascii_lowercase().matches(needle).count()
    }

    #[test]
    fn json_for_a_script_element_has_no_markup_characters() {
        let json = script_json(&hostile()).expect("script json should succeed");

        for forbidden in ['<', '>', '&', '\u{2028}', '\u{2029}'] {
            assert!(!json.contains(forbidden), "{forbidden:?} in {json}");
        }
        assert!(json.contains("\\u003c/script\\u003e"));
    }

    #[test]
    fn the_escaped_json_reads_back_as_the_same_value() {
        let data = hostile();

        let json = script_json(&data).expect("script json should succeed");

        assert_eq!(
            serde_json::from_str::<Value>(&json).expect("parse JSON string"),
            data
        );
    }

    #[test]
    fn the_size_of_a_picture_in_the_viewer_is_counted_exactly() {
        let bytes: Vec<u8> = (0..=255).collect();
        for len in [0, 1, 2, 3, 4, 100, 255] {
            let text = base64::engine::general_purpose::STANDARD.encode(&bytes[..len]);
            let json = script_json(&Value::String(text)).expect("script json should succeed");
            assert_eq!(screenshot_len(len), json.len(), "{len} bytes");
        }
        let html = "<p class=\"a\">x & y</p>\n\u{2028}é\\";
        let json =
            script_json(&Value::String(html.to_owned())).expect("script json should succeed");
        assert_eq!(text_len(html), json.len());
        // Markup grows a lot: `<` and `>` become six bytes each.
        assert!(text_len(html) > html.len() + 10);
    }

    #[test]
    fn a_hostile_console_line_and_selector_cannot_open_a_script() {
        let html = render(&hostile()).expect("render page");

        // The data element and the viewer script, and no other.
        assert_eq!(count(&html, "<script"), 2, "{html}");
        assert_eq!(count(&html, "</script"), 2, "{html}");
        assert_eq!(count(&html, "<style"), 1);
        assert_eq!(count(&html, "<img"), 0);
        assert_eq!(count(&html, "<iframe"), 0);
        assert_eq!(count(&html, "<!--"), 0);
        assert!(!html.contains("<b>"), "markup in page data was not escaped");
    }

    #[test]
    fn the_data_element_comes_before_the_viewer_script_and_holds_the_data() {
        let html = render(&hostile()).expect("render page");

        let data_at = html
            .find("id=\"trace-data\"")
            .expect("matching item should exist");
        let script_at = html.rfind("<script>").expect("rfind should succeed");
        assert!(data_at < script_at);
        let start = html[data_at..]
            .find('>')
            .expect("matching item should exist")
            + data_at
            + 1;
        let end = html[start..]
            .find("</script>")
            .expect("matching item should exist")
            + start;
        assert_eq!(
            serde_json::from_str::<Value>(&html[start..end]).expect("parse JSON string"),
            hostile()
        );
    }

    #[test]
    fn the_policy_names_the_hash_of_the_script_in_the_file() {
        let html = render(&json!({})).expect("render page");

        let open = html.rfind("<script>").expect("rfind should succeed") + "<script>".len();
        let close = html.rfind("</script>").expect("rfind should succeed");
        let hash = base64::engine::general_purpose::STANDARD
            .encode(digest(&SHA256, &html.as_bytes()[open..close]).as_ref());
        assert!(
            html.contains(&format!("script-src 'sha256-{hash}';")),
            "no policy for the hash {hash}"
        );
    }

    #[test]
    fn the_policy_loads_nothing_and_runs_no_other_script() {
        let policy = policy();

        assert!(policy.starts_with("default-src 'none';"), "{policy}");
        assert!(policy.contains("script-src 'sha256-"));
        for allowed in [
            "unsafe-eval",
            "connect-src",
            "frame-src",
            "https:",
            "http:",
            "*",
        ] {
            assert!(!policy.contains(allowed), "{allowed} in {policy}");
        }
        assert!(
            !policy.contains("script-src 'unsafe-inline'"),
            "inline scripts must be allowed by hash only"
        );
    }

    #[test]
    fn the_file_refers_to_nothing_outside_itself() {
        let html = render(&json!({ "actions": [] })).expect("render page");

        for external in [
            "http://", "https://", "//cdn", "<link", "@import", "url(", "src=\"", "href=",
        ] {
            assert!(!html.contains(external), "{external:?} in the viewer");
        }
    }

    #[test]
    fn the_viewer_script_cannot_end_its_element_or_start_a_comment() {
        let lowered = VIEWER_JS.to_ascii_lowercase();

        assert!(!lowered.contains("</script"));
        assert!(!lowered.contains("<!--"));
        assert!(!VIEWER_CSS.to_ascii_lowercase().contains("</style"));
    }

    /// The viewer's code, without its comment lines.
    fn viewer_code() -> String {
        VIEWER_JS
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_viewer_script_builds_the_page_without_markup_from_data() {
        let code = viewer_code();

        for forbidden in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
            "new Function",
            "setTimeout(\"",
            "setTimeout('",
            "createContextualFragment",
            "DOMParser",
            "location",
            "window.open",
            "fetch(",
            "XMLHttpRequest",
            "import(",
        ] {
            assert!(
                !code.contains(forbidden),
                "{forbidden} in the viewer script"
            );
        }
    }

    #[test]
    fn a_snapshot_goes_only_into_a_frame_with_an_empty_sandbox() {
        let code = viewer_code();

        // One frame is made, one document is given to it, and the sandbox is set
        // (empty) before that. No sandbox token is ever added.
        assert_eq!(code.matches("srcdoc").count(), 1);
        assert_eq!(code.matches("el('iframe'").count(), 1);
        let sandbox = code
            .find("setAttribute('sandbox', '')")
            .expect("matching item should exist");
        assert!(sandbox < code.find("srcdoc").expect("matching item should exist"));
        assert!(!code.contains("allow-"));
        assert!(!code.contains("sandbox = "));
        assert!(!code.contains("sandbox.add"));
        // The frame is given the policy again, so it loads nothing.
        assert!(code.contains("default-src 'none'"));
    }
}

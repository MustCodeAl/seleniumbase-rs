//! SVG post-processing for diagrams exported via `--render`.
//!
//! Upgrades `sebastian`'s raw SVG output with:
//! - Markdown `**bold**` and `*italic*` expansion inside node labels (matching Mermaid.js v11)
//! - Styled uppercase eyebrow tags on structured multi-line cards
//! - Floating solid colored pill badges on dashed cluster containers
//! - Crisp scoped typography and subtle card elevation

/// Polishes a rendered SVG document for crisp visual presentation.
#[must_use]
pub(crate) fn polish_rendered_svg(svg: &str, id: &str) -> String {
    let with_labels = format_markdown_labels(svg);
    let (with_pills, needs_top_pad) = upgrade_dashed_cluster_pills(&with_labels);
    let with_viewbox = if needs_top_pad {
        expand_viewbox_top(&with_pills, 14.0)
    } else {
        with_pills
    };
    inject_polish_css(&with_viewbox, id)
}

fn format_markdown_labels(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len() + 256);
    let mut rest = svg;

    while let Some(span_start) = rest.find("<span ") {
        out.push_str(&rest[..span_start]);
        let after_start = &rest[span_start..];
        let Some(tag_end) = after_start.find('>') else {
            out.push_str(after_start);
            return out;
        };
        let open_tag = &after_start[..=tag_end];
        let body_and_rest = &after_start[tag_end + 1..];
        let Some(close_idx) = body_and_rest.find("</span>") else {
            out.push_str(after_start);
            return out;
        };

        out.push_str(open_tag);
        let inner = &body_and_rest[..close_idx];
        if open_tag.contains("nodeLabel") {
            let is_md = open_tag.contains("markdown-node-label");
            let formatted = expand_inline_markdown(inner);
            if is_md {
                out.push_str(&wrap_leading_eyebrow(&formatted));
            } else {
                out.push_str(&formatted);
            }
        } else {
            out.push_str(inner);
        }
        out.push_str("</span>");
        rest = &body_and_rest[close_idx + "</span>".len()..];
    }

    out.push_str(rest);
    out
}

fn expand_inline_markdown(input: &str) -> String {
    let bolded = replace_delimited(input, "**", "<strong>", "</strong>");
    replace_delimited(&bolded, "*", "<em>", "</em>")
}

fn replace_delimited(input: &str, delim: &str, open_tag: &str, close_tag: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    let mut rest = input;

    while let Some(start) = rest.find(delim) {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + delim.len()..];
        if let Some(end) = after_open.find(delim) {
            let inner = &after_open[..end];
            if !inner.is_empty() && !inner.contains('<') && !inner.contains('>') {
                out.push_str(open_tag);
                out.push_str(inner);
                out.push_str(close_tag);
                rest = &after_open[end + delim.len()..];
                continue;
            }
        }
        out.push_str(delim);
        rest = after_open;
    }

    out.push_str(rest);
    out
}

fn wrap_leading_eyebrow(html: &str) -> String {
    let Some(after_p) = html.strip_prefix("<p>") else {
        return html.to_owned();
    };
    let Some((first_line, tail)) = after_p.split_once("<br /><strong>") else {
        return html.to_owned();
    };
    let trimmed = first_line.trim();
    if is_eyebrow_label(trimmed) {
        format!("<p><span class=\"sbrs-eyebrow\">{trimmed}</span><br /><strong>{tail}")
    } else {
        html.to_owned()
    }
}

fn is_eyebrow_label(text: &str) -> bool {
    if text.is_empty() || text.len() > 28 {
        return false;
    }
    let has_upper = text.chars().any(|c| c.is_ascii_uppercase());
    let valid_chars = text.chars().all(|c| {
        c.is_ascii_uppercase()
            || c.is_ascii_digit()
            || matches!(c, ' ' | '-' | '/' | '.' | ':' | '_')
    });
    has_upper && valid_chars
}

fn upgrade_dashed_cluster_pills(svg: &str) -> (String, bool) {
    let mut out = String::with_capacity(svg.len() + 256);
    let mut rest = svg;
    let mut raised_any = false;
    let marker = "<g class=\"cluster\"";

    while let Some(idx) = rest.find(marker) {
        out.push_str(&rest[..idx]);
        let segment = &rest[idx..];
        let Some(end_idx) = find_cluster_group_end(segment) else {
            out.push_str(segment);
            return (out, raised_any);
        };
        let cluster_xml = &segment[..end_idx];
        if let Some(upgraded) = try_upgrade_cluster_pill(cluster_xml) {
            out.push_str(&upgraded);
            raised_any = true;
        } else {
            out.push_str(cluster_xml);
        }
        rest = &segment[end_idx..];
    }

    out.push_str(rest);
    (out, raised_any)
}

fn find_cluster_group_end(segment: &str) -> Option<usize> {
    let close_label = segment.find("</foreignObject></g></g>")?;
    Some(close_label + "</foreignObject></g></g>".len())
}

fn try_upgrade_cluster_pill(cluster_xml: &str) -> Option<String> {
    if !cluster_xml.contains("stroke-dasharray:") {
        return None;
    }
    let stroke_color = extract_css_prop(cluster_xml, "stroke:")?;
    let label_marker = "<g class=\"cluster-label\" transform=\"translate(";
    let label_pos = cluster_xml.find(label_marker)?;
    let after_translate = &cluster_xml[label_pos + label_marker.len()..];
    let paren_end = after_translate.find(")\">")?;
    let coords = &after_translate[..paren_end];
    let (x_str, y_str) = coords.split_once(',')?;
    let x: f64 = x_str.trim().parse().ok()?;
    let y: f64 = y_str.trim().parse().ok()?;

    let fo_body = &after_translate[paren_end + ")\">".len()..];
    let width = extract_xml_attr_f64(fo_body, "width=")?;
    let height = extract_xml_attr_f64(fo_body, "height=")?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }

    let pill_y = y - (height / 2.0) - 2.0;
    let pill_w = width + 24.0;
    let pill_h = height + 6.0;
    let pill_rect = format!(
        "<rect class=\"sbrs-cluster-pill\" x=\"-12\" y=\"-3\" width=\"{pill_w:.2}\" height=\"{pill_h:.2}\" rx=\"999\" ry=\"999\" style=\"fill:{stroke_color} !important;stroke:{stroke_color} !important;stroke-width:0 !important\"/>"
    );
    let white_fo = force_white_label_text(fo_body);

    let mut rebuilt = String::with_capacity(cluster_xml.len() + 160);
    rebuilt.push_str(&cluster_xml[..label_pos]);
    rebuilt.push_str(&format!(
        "<g class=\"cluster-label\" transform=\"translate({x:.2}, {pill_y:.2})\">{pill_rect}{white_fo}"
    ));
    Some(rebuilt)
}

fn extract_css_prop(xml: &str, key: &str) -> Option<String> {
    let start = xml.find(key)? + key.len();
    let tail = &xml[start..];
    let end = tail.find([';', '"']).unwrap_or(tail.len());
    let raw = tail[..end].trim();
    let cleaned = raw.strip_suffix("!important").unwrap_or(raw).trim();
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(cleaned.to_owned())
    }
}

fn extract_xml_attr_f64(xml: &str, attr_eq: &str) -> Option<f64> {
    let pos = xml.find(attr_eq)? + attr_eq.len();
    let after = xml[pos..].strip_prefix('"')?;
    let end = after.find('"')?;
    after[..end].trim().parse().ok()
}

fn force_white_label_text(fo_xml: &str) -> String {
    if let Some(pos) = fo_xml.find("style=\"color:") {
        let after = &fo_xml[pos + "style=\"".len()..];
        if let Some(end) = after.find('"') {
            let mut out = String::with_capacity(fo_xml.len() + 32);
            out.push_str(&fo_xml[..pos]);
            out.push_str("style=\"color:#FFFFFF !important;font-weight:700\"");
            out.push_str(&after[end + 1..]);
            return out;
        }
    }
    fo_xml.replacen(
        "<span class=\"nodeLabel\"",
        "<span class=\"nodeLabel\" style=\"color:#FFFFFF !important;font-weight:700\"",
        1,
    )
}

fn expand_viewbox_top(svg: &str, pad: f64) -> String {
    let marker = "viewBox=\"";
    let Some(start) = svg.find(marker) else {
        return svg.to_owned();
    };
    let val_start = start + marker.len();
    let Some(end_rel) = svg[val_start..].find('"') else {
        return svg.to_owned();
    };
    let parts: Vec<f64> = svg[val_start..val_start + end_rel]
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect();
    if parts.len() != 4 {
        return svg.to_owned();
    }
    let min_x = parts[0];
    let min_y = parts[1] - pad;
    let width = parts[2];
    let height = parts[3] + pad;
    let mut out = String::with_capacity(svg.len() + 16);
    out.push_str(&svg[..val_start]);
    out.push_str(&format!("{min_x} {min_y} {width} {height}"));
    out.push_str(&svg[val_start + end_rel..]);
    out
}

fn inject_polish_css(svg: &str, id: &str) -> String {
    let Some(style_close) = svg.find("</style>") else {
        return svg.to_owned();
    };
    let extra = format!(
        "#{id}{{text-rendering:optimizeLegibility;-webkit-font-smoothing:antialiased;}}\
         #{id} .sbrs-eyebrow{{font-size:10.5px;font-weight:700;letter-spacing:0.06em;opacity:0.86;}}\
         #{id} .markdown-node-label strong{{font-weight:700;font-size:14.5px;}}\
         #{id} .node rect,#{id} .node polygon{{filter:drop-shadow(0 1px 2px rgba(15,23,42,0.06));}}\
         #{id} .edgeLabel foreignObject{{overflow:visible;}}\
         #{id} .edgeLabel .labelBkg{{border-radius:6px;padding:1px 6px;}}\
         #{id} .sbrs-cluster-pill{{filter:drop-shadow(0 1px 2px rgba(15,23,42,0.14));}}"
    );
    let mut out = String::with_capacity(svg.len() + extra.len());
    out.push_str(&svg[..style_close]);
    out.push_str(&extra);
    out.push_str(&svg[style_close..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_markdown_bold_italic_and_eyebrow() {
        let raw = r#"<svg id="d1" viewBox="0 0 200 100"><style>#d1{}</style><span class="nodeLabel markdown-node-label"><p>STEP 1<br />**bridge**<br />*A Rust crate.*</p></span></svg>"#;
        let out = polish_rendered_svg(raw, "d1");
        assert!(
            out.contains(
                r#"<span class="sbrs-eyebrow">STEP 1</span><br /><strong>bridge</strong>"#
            )
        );
        assert!(out.contains("<em>A Rust crate.</em>"));
        assert!(out.contains("#d1 .sbrs-eyebrow"));
    }

    #[test]
    fn upgrades_dashed_cluster_header_to_floating_pill_and_expands_viewbox() {
        let raw = concat!(
            r#"<svg id="d2" viewBox="0 0 400 200"><style>#d2{}</style>"#,
            r#"<g class="cluster" id="d2-GO" data-look="classic">"#,
            r#"<rect style="fill:#FFFBF7 !important;stroke:#C2410C !important;stroke-dasharray:6 4 !important" x="20" y="8" width="360" height="180"/>"#,
            r#"<g class="cluster-label" transform="translate(150, 8)">"#,
            r#"<foreignObject width="100" height="20">"#,
            r#"<div xmlns="http://www.w3.org/1999/xhtml"><span class="nodeLabel" style="color:#9A3412 !important"><p>**go**</p></span></div>"#,
            r#"</foreignObject></g></g></svg>"#,
        );
        let out = polish_rendered_svg(raw, "d2");
        assert!(out.contains(r#"class="sbrs-cluster-pill""#));
        assert!(out.contains("fill:#C2410C !important"));
        assert!(out.contains(r#"color:#FFFFFF !important"#));
        assert!(out.contains(r#"viewBox="0 -14 400 214""#));
        assert!(out.contains("<strong>go</strong>"));
    }
}

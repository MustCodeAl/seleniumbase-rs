//! Rule evaluation and accessible-name computation for [`super::HtmlInspector`].

use std::alloc::Allocator;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use scraper::{ElementRef, Html};

use super::selectors::{self, Selectors};
use super::{InspectionIssue, InspectionSeverity};
use crate::common::arena::{ArenaText, ScratchArena};

/// Link texts that say nothing out of context.
const GENERIC_LINK_TEXTS: [&str; 6] =
    ["click here", "here", "read more", "more", "link", "details"];

/// Targets that name the main content, for skip links that do not say "skip".
const MAIN_CONTENT_IDS: [&str; 4] = ["maincontent", "main-content", "main", "content"];

/// The namespace of HTML elements, as the parser records it.
const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// Runs every built-in inspection rule in documented order.
pub(super) fn run_all(document: &Html) -> Vec<InspectionIssue> {
    let sel = selectors::compiled();
    let ids = collect_ids(document, sel);
    let mut inspection = Inspection {
        document,
        sel,
        ids,
        issues: Vec::new(),
    };

    inspection.document_metadata();
    inspection.skip_link();
    inspection.viewport();
    inspection.images();
    inspection.interactive_names();
    inspection.nested_interactives();
    inspection.form_labels();
    inspection.radio_groups();
    inspection.duplicate_ids();
    inspection.invalid_references();
    inspection.headings();
    inspection.tables();
    inspection.landmarks();
    inspection.link_text();

    inspection.issues
}

/// The state shared by the checks of one inspection.
struct Inspection<'a> {
    document: &'a Html,
    sel: &'static Selectors,
    ids: BTreeMap<&'a str, Vec<IdElement>>,
    issues: Vec<InspectionIssue>,
}

fn push_issue(
    issues: &mut Vec<InspectionIssue>,
    rule: &str,
    severity: InspectionSeverity,
    message: impl Into<String>,
    selector: Option<String>,
) {
    issues.push(InspectionIssue {
        rule: rule.to_owned(),
        severity,
        message: message.into(),
        selector,
    });
}

impl<'a> Inspection<'a> {
    fn issue(
        &mut self,
        rule: &str,
        severity: InspectionSeverity,
        message: impl Into<String>,
        selector: Option<String>,
    ) {
        push_issue(&mut self.issues, rule, severity, message, selector);
    }

    fn document_metadata(&mut self) {
        if self
            .document
            .select(&self.sel.document.html)
            .next()
            .and_then(|element| element.value().attr("lang"))
            .is_none_or(|lang| lang.trim().is_empty())
        {
            self.issue(
                "document-lang",
                InspectionSeverity::Error,
                "The html element needs a non-empty lang attribute.",
                Some("html".to_owned()),
            );
        }

        // The document's title is its first HTML `title` element. An SVG
        // `<title>` (the tooltip of a drawing) matches the same selector but
        // is not the page title.
        if self
            .document
            .select(&self.sel.document.title)
            .find(|element| &*element.value().name.ns == HTML_NAMESPACE)
            .is_none_or(|element| !has_text(&element))
        {
            self.issue(
                "document-title",
                InspectionSeverity::Error,
                "The document needs a non-empty title.",
                Some("title".to_owned()),
            );
        }
    }

    fn images(&mut self) {
        for image in self
            .document
            .select(&self.sel.interactive.img)
            .filter(|image| image.value().attr("alt").is_none())
        {
            push_issue(
                &mut self.issues,
                "image-alt",
                InspectionSeverity::Error,
                "Image is missing an alt attribute. Use alt=\"\" for decorative images.",
                Some(element_selector(&image)),
            );
        }
    }

    fn interactive_names(&mut self) {
        let mut scratch = ScratchArena::<1024>::new();
        for element in self.document.select(&self.sel.interactive.interactive) {
            let empty = {
                let mut name = scratch.text();
                write_accessible_name(&self.ids, self.sel, &element, &mut name);
                name.is_empty()
            };
            scratch.reset();
            if empty {
                push_issue(
                    &mut self.issues,
                    "interactive-name",
                    InspectionSeverity::Error,
                    "Link or button has no static accessible name.",
                    Some(element_selector(&element)),
                );
            }
        }
    }

    fn form_labels(&mut self) {
        let labels_for: HashSet<&str> = self
            .document
            .select(&self.sel.forms.label_for)
            .filter_map(|label| label.value().attr("for"))
            .collect();
        let mut scratch = ScratchArena::<1024>::new();
        for control in self.document.select(&self.sel.forms.form_controls) {
            let labelled_by_id = control
                .value()
                .attr("id")
                .is_some_and(|id| labels_for.contains(id));
            if labelled_by_id || has_wrapping_label(&control) {
                continue;
            }
            let unnamed = {
                let mut name = scratch.text();
                write_accessible_name(&self.ids, self.sel, &control, &mut name);
                name.is_empty()
            };
            scratch.reset();
            if unnamed {
                push_issue(
                    &mut self.issues,
                    "form-control-label",
                    InspectionSeverity::Error,
                    "Form control needs a label, aria-label, or valid aria-labelledby reference.",
                    Some(element_selector(&control)),
                );
            }
        }
    }

    fn duplicate_ids(&mut self) {
        for (&id, elements) in &self.ids {
            let count = elements.len();
            if count > 1 {
                let mut selector = String::with_capacity(id.len() + 8);
                selector.push_str(r#"[id=""#);
                write_escaped_attribute(&mut selector, id);
                selector.push_str(r#""]"#);
                push_issue(
                    &mut self.issues,
                    "duplicate-id",
                    InspectionSeverity::Error,
                    format!("ID '{id}' is used {count} times."),
                    Some(selector),
                );
            }
        }
    }

    fn headings(&mut self) {
        let mut previous: Option<u8> = None;
        let mut h1_count = 0_usize;

        for heading in self.document.select(&self.sel.structure.headings) {
            let level = heading.value().name()[1..]
                .parse::<u8>()
                .unwrap_or_else(|error| {
                    tracing::debug!(%error, tag = %heading.value().name(), "unexpected heading tag level");
                    1
                });
            if level == 1 {
                h1_count += 1;
            }
            if !has_text(&heading) {
                push_issue(
                    &mut self.issues,
                    "empty-heading",
                    InspectionSeverity::Warning,
                    format!("h{level} element has no accessible text."),
                    Some(element_selector(&heading)),
                );
            }
            if let Some(previous_level) =
                previous.filter(|previous_level| level > previous_level + 1)
            {
                push_issue(
                    &mut self.issues,
                    "heading-order",
                    InspectionSeverity::Warning,
                    format!("Heading level jumps from h{previous_level} to h{level}."),
                    Some(element_selector(&heading)),
                );
            }
            previous = Some(level);
        }

        match h1_count {
            0 => self.issue(
                "page-h1",
                InspectionSeverity::Warning,
                "Document has no h1 page heading.",
                None,
            ),
            1 => {}
            count => self.issue(
                "page-h1",
                InspectionSeverity::Warning,
                format!("Document has {count} h1 headings; verify there is one page topic."),
                Some("h1".to_owned()),
            ),
        }
    }

    fn landmarks(&mut self) {
        if self
            .document
            .select(&self.sel.document.main)
            .next()
            .is_none()
        {
            self.issue(
                "main-landmark",
                InspectionSeverity::Warning,
                "Document has no main landmark.",
                None,
            );
        }
    }

    /// A skip link is an in-page link to an element that exists, which either
    /// says it skips ("Skip to content", "Jump to main") or points at the
    /// conventional id of the main content.
    fn skip_link(&mut self) {
        let mut scratch = ScratchArena::<1024>::new();
        let has_skip = self
            .document
            .select(&self.sel.interactive.in_page_links)
            .any(|link| {
                let Some(target) = link
                    .value()
                    .attr("href")
                    .and_then(|href| href.strip_prefix('#'))
                    .filter(|target| !target.is_empty())
                else {
                    return false;
                };
                if !self.ids.contains_key(target) {
                    return false;
                }
                if MAIN_CONTENT_IDS.contains(&target) {
                    return true;
                }
                let says_skip = {
                    let mut name = scratch.text();
                    write_accessible_name(&self.ids, self.sel, &link, &mut name);
                    let mut lower = scratch.text_with_capacity(name.len());
                    for ch in name.as_str().chars() {
                        for lc in ch.to_lowercase() {
                            lower.push(lc);
                        }
                    }
                    let lowered = lower.as_str();
                    lowered.contains("skip") || lowered.contains("jump to")
                };
                scratch.reset();
                says_skip
            });
        if !has_skip {
            self.issue(
                "skip-link",
                InspectionSeverity::Warning,
                "Document lacks a skip link to the main content.",
                None,
            );
        }
    }

    fn viewport(&mut self) {
        let valid_viewport = self
            .document
            .select(&self.sel.document.viewport)
            .any(|meta| {
                meta.value()
                    .attr("content")
                    .is_some_and(|content| content.contains("width=device-width"))
            });
        if !valid_viewport {
            self.issue(
                "meta-viewport",
                InspectionSeverity::Warning,
                "Document needs a viewport meta tag with width=device-width.",
                None,
            );
        }
    }

    fn nested_interactives(&mut self) {
        for element in self
            .document
            .select(&self.sel.interactive.nested_interactive)
        {
            push_issue(
                &mut self.issues,
                "nested-interactive",
                InspectionSeverity::Error,
                "Button is nested inside a link; nested interactive elements break accessibility and input handling.",
                Some(element_selector(&element)),
            );
        }
    }

    fn invalid_references(&mut self) {
        for element in self.document.select(&self.sel.aria.references) {
            for attribute in ["aria-labelledby", "aria-describedby"] {
                let Some(references) = element.value().attr(attribute) else {
                    continue;
                };
                for id in references.split_whitespace() {
                    if !self.ids.contains_key(id) {
                        push_issue(
                            &mut self.issues,
                            "invalid-aria-reference",
                            InspectionSeverity::Error,
                            format!("{attribute} references missing ID '{id}'."),
                            Some(element_selector(&element)),
                        );
                    }
                }
            }
        }
    }

    /// Radio buttons that share a `name` form a group, which should sit in a
    /// fieldset with a legend. Groups are reported in the order their first
    /// radio appears in the document.
    fn radio_groups(&mut self) {
        let scratch = ScratchArena::<2048>::new();
        let mut order = scratch.vec::<&'a str>();
        let mut groups: HashMap<&'a str, Vec<ElementRef<'a>>> = HashMap::new();
        for radio in self.document.select(&self.sel.forms.radios) {
            let name = radio.value().attr("name").unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            groups
                .entry(name)
                .or_insert_with(|| {
                    order.push(name);
                    Vec::new()
                })
                .push(radio);
        }

        for name in order {
            let Some(radios) = groups.get(name) else {
                continue;
            };
            if radios.len() < 2 {
                continue;
            }
            let in_fieldset = radios
                .iter()
                .any(|radio| in_fieldset_with_legend(self.sel, radio));
            if !in_fieldset {
                push_issue(
                    &mut self.issues,
                    "radio-group-legend",
                    InspectionSeverity::Warning,
                    format!("Radio group '{name}' should be inside a fieldset with a legend."),
                    Some(element_selector(&radios[0])),
                );
            }
        }
    }

    fn tables(&mut self) {
        for table in self
            .document
            .select(&self.sel.structure.tables)
            .filter(|table| !is_layout_table(table))
            .filter(|table| {
                table
                    .select(&self.sel.structure.table_header)
                    .next()
                    .is_none()
            })
        {
            push_issue(
                &mut self.issues,
                "table-headers",
                InspectionSeverity::Warning,
                "Table has no th elements; add headers so screen-reader users can navigate it.",
                Some(element_selector(&table)),
            );
        }
    }

    fn link_text(&mut self) {
        let mut scratch = ScratchArena::<1024>::new();
        for link in self.document.select(&self.sel.interactive.links) {
            let maybe_message = {
                let mut name = scratch.text();
                write_accessible_name(&self.ids, self.sel, &link, &mut name);
                if name.is_empty() {
                    Some(
                        "Link has no visible text; add descriptive text or an aria-label."
                            .to_owned(),
                    )
                } else {
                    let mut lower = scratch.text_with_capacity(name.len());
                    for ch in name.as_str().chars() {
                        for lc in ch.to_lowercase() {
                            lower.push(lc);
                        }
                    }
                    let lowered = lower.as_str();
                    GENERIC_LINK_TEXTS.contains(&lowered).then(|| {
                        format!("Link text '{lowered}' is not descriptive out of context.")
                    })
                }
            };
            scratch.reset();
            if let Some(message) = maybe_message {
                push_issue(
                    &mut self.issues,
                    "link-text",
                    InspectionSeverity::Warning,
                    message,
                    Some(element_selector(&link)),
                );
            }
        }
    }
}

fn in_fieldset_with_legend(sel: &Selectors, element: &ElementRef<'_>) -> bool {
    let mut parent = element.parent();
    while let Some(node) = parent {
        if ElementRef::wrap(node).is_some_and(|ancestor| {
            ancestor.value().name() == "fieldset"
                && ancestor.select(&sel.forms.legend).next().is_some()
        }) {
            return true;
        }
        parent = node.parent();
    }
    false
}

/// Writes the name a screen reader would announce for `element` into `out`.
fn write_accessible_name<A: Allocator>(
    ids: &BTreeMap<&str, Vec<IdElement>>,
    sel: &Selectors,
    element: &ElementRef<'_>,
    out: &mut ArenaText<A>,
) {
    if let Some(labelled_by) = element.value().attr("aria-labelledby") {
        let mut wrote = false;
        for id in labelled_by.split_whitespace() {
            let Some(elements) = ids.get(id) else {
                continue;
            };
            for item in elements {
                if !item.text.is_empty() {
                    if wrote {
                        out.push(' ');
                    }
                    out.push_str(&item.text);
                    wrote = true;
                }
            }
        }
        if wrote {
            return;
        }
    }
    if let Some(label) = non_blank_attribute_ref(element, "aria-label") {
        out.push_str(label);
        return;
    }
    if !is_form_control(element) {
        write_normalized_text(element, out);
        if !out.is_empty() {
            return;
        }
        let mut wrote = false;
        for image in element.select(&sel.aria.images_with_alt) {
            if let Some(alt) = non_blank_attribute_ref(&image, "alt") {
                if wrote {
                    out.push(' ');
                }
                out.push_str(alt);
                wrote = true;
            }
        }
        for inner in element.select(&sel.aria.labelled_descendants) {
            if let Some(label) = non_blank_attribute_ref(&inner, "aria-label") {
                if wrote {
                    out.push(' ');
                }
                out.push_str(label);
                wrote = true;
            }
        }
        if wrote {
            return;
        }
    }
    if let Some(fallback) = non_blank_attribute_ref(element, "alt")
        .or_else(|| non_blank_attribute_ref(element, "title"))
    {
        out.push_str(fallback);
    }
}

#[derive(Clone, Debug)]
struct IdElement {
    text: String,
}

fn collect_ids<'a>(document: &'a Html, sel: &Selectors) -> BTreeMap<&'a str, Vec<IdElement>> {
    let mut ids: BTreeMap<&'a str, Vec<IdElement>> = BTreeMap::new();
    for element in document.select(&sel.document.with_id) {
        let Some(id) = element.value().attr("id") else {
            continue;
        };
        ids.entry(id).or_default().push(IdElement {
            text: text(&element),
        });
    }
    ids
}

/// Whether the author marked a table as layout only (`role="presentation"`
/// or `role="none"`), which has no headers to announce.
fn is_layout_table(table: &ElementRef<'_>) -> bool {
    table.value().attr("role").is_some_and(|role| {
        let trimmed = role.trim();
        trimmed.eq_ignore_ascii_case("presentation") || trimmed.eq_ignore_ascii_case("none")
    })
}

fn is_form_control(element: &ElementRef<'_>) -> bool {
    matches!(element.value().name(), "input" | "select" | "textarea")
}

fn non_blank_attribute_ref<'a>(element: &'a ElementRef<'a>, attribute: &str) -> Option<&'a str> {
    element
        .value()
        .attr(attribute)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn has_wrapping_label(element: &ElementRef<'_>) -> bool {
    let mut parent = element.parent();
    while let Some(node) = parent {
        if ElementRef::wrap(node).is_some_and(|ancestor| ancestor.value().name() == "label") {
            return true;
        }
        parent = node.parent();
    }
    false
}

fn has_text(element: &ElementRef<'_>) -> bool {
    element
        .text()
        .any(|chunk| chunk.chars().any(|ch| !ch.is_whitespace()))
}

fn write_normalized_text<A: Allocator>(element: &ElementRef<'_>, out: &mut ArenaText<A>) {
    let mut pending_space = false;
    let mut wrote = false;
    for chunk in element.text() {
        for ch in chunk.chars() {
            if ch.is_whitespace() {
                if wrote {
                    pending_space = true;
                }
            } else {
                if pending_space {
                    out.push(' ');
                    pending_space = false;
                }
                out.push(ch);
                wrote = true;
            }
        }
    }
}

fn text(element: &ElementRef<'_>) -> String {
    let scratch = ScratchArena::<512>::new();
    let mut buf = scratch.text();
    write_normalized_text(element, &mut buf);
    buf.to_owned_string()
}

/// Writes `value` escaped for use inside a double-quoted CSS attribute value.
fn write_escaped_attribute(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
}

/// A CSS selector that matches `element` and no other element of its document.
///
/// An element with an `id` is named by it. Any other element is named by its
/// path from the nearest ancestor that has one, or from the root: each step is
/// the tag and its position among the siblings of the same tag, which is how
/// `:nth-of-type` counts. (The id is only unique if the document has no
/// duplicate ids, which the `duplicate-id` rule reports.)
fn element_selector(element: &ElementRef<'_>) -> String {
    let scratch = ScratchArena::<1024>::new();
    let mut steps = scratch.vec::<(&str, Option<&str>, usize)>();
    let mut current = Some(*element);
    while let Some(node) = current {
        let name = node.value().name();
        if let Some(id) = node.value().attr("id") {
            steps.push((name, Some(id), 0));
            break;
        }
        let position = 1 + node
            .prev_siblings()
            .filter_map(ElementRef::wrap)
            .filter(|sibling| sibling.value().name() == name)
            .count();
        steps.push((name, None, position));
        current = node.parent().and_then(ElementRef::wrap);
    }
    let mut out = String::with_capacity(steps.len() * 24);
    for (idx, &(name, id, position)) in steps.iter().rev().enumerate() {
        if idx > 0 {
            out.push_str(" > ");
        }
        if let Some(id) = id {
            out.push_str(name);
            out.push_str(r#"[id=""#);
            write_escaped_attribute(&mut out, id);
            out.push_str(r#""]"#);
        } else {
            let _ = write!(out, "{name}:nth-of-type({position})");
        }
    }
    out
}

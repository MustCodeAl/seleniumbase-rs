//! Rule evaluation and accessible-name computation for [`super::HtmlInspector`].

use std::collections::{BTreeMap, HashMap, HashSet};

use scraper::{ElementRef, Html};

use super::selectors::{self, Selectors};
use super::{InspectionIssue, InspectionSeverity};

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
    ids: BTreeMap<String, Vec<IdElement>>,
    issues: Vec<InspectionIssue>,
}

impl Inspection<'_> {
    fn issue(
        &mut self,
        rule: &str,
        severity: InspectionSeverity,
        message: &str,
        selector: Option<String>,
    ) {
        self.issues.push(InspectionIssue {
            rule: rule.to_owned(),
            severity,
            message: message.to_owned(),
            selector,
        });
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
            .is_none_or(|element| text(&element).is_empty())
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
        let missing: Vec<String> = self
            .document
            .select(&self.sel.interactive.img)
            .filter(|image| image.value().attr("alt").is_none())
            .map(|image| element_selector(&image))
            .collect();
        for selector in missing {
            self.issue(
                "image-alt",
                InspectionSeverity::Error,
                "Image is missing an alt attribute. Use alt=\"\" for decorative images.",
                Some(selector),
            );
        }
    }

    fn interactive_names(&mut self) {
        let unnamed: Vec<String> = self
            .document
            .select(&self.sel.interactive.interactive)
            .filter(|element| self.accessible_name(element).is_empty())
            .map(|element| element_selector(&element))
            .collect();
        for selector in unnamed {
            self.issue(
                "interactive-name",
                InspectionSeverity::Error,
                "Link or button has no static accessible name.",
                Some(selector),
            );
        }
    }

    fn form_labels(&mut self) {
        let labels_for: HashSet<&str> = self
            .document
            .select(&self.sel.forms.label_for)
            .filter_map(|label| label.value().attr("for"))
            .collect();
        let unlabelled: Vec<String> = self
            .document
            .select(&self.sel.forms.form_controls)
            .filter(|control| {
                let labelled_by_id = control
                    .value()
                    .attr("id")
                    .is_some_and(|id| labels_for.contains(id));
                !labelled_by_id
                    && !has_wrapping_label(control)
                    && self.accessible_name(control).is_empty()
            })
            .map(|control| element_selector(&control))
            .collect();
        for selector in unlabelled {
            self.issue(
                "form-control-label",
                InspectionSeverity::Error,
                "Form control needs a label, aria-label, or valid aria-labelledby reference.",
                Some(selector),
            );
        }
    }

    fn duplicate_ids(&mut self) {
        let duplicates: Vec<(String, usize)> = self
            .ids
            .iter()
            .filter(|(_, elements)| elements.len() > 1)
            .map(|(id, elements)| (id.clone(), elements.len()))
            .collect();
        for (id, count) in duplicates {
            self.issue(
                "duplicate-id",
                InspectionSeverity::Error,
                &format!("ID '{id}' is used {count} times."),
                Some(format!(r#"[id="{}"]"#, escape_attribute(&id))),
            );
        }
    }

    fn headings(&mut self) {
        let mut previous: Option<u8> = None;
        let mut h1_count = 0_usize;
        let mut found = Vec::new();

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
            if text(&heading).is_empty() {
                found.push((
                    "empty-heading",
                    format!("h{level} element has no accessible text."),
                    Some(element_selector(&heading)),
                ));
            }
            if let Some(previous_level) =
                previous.filter(|previous_level| level > previous_level + 1)
            {
                found.push((
                    "heading-order",
                    format!("Heading level jumps from h{previous_level} to h{level}."),
                    Some(element_selector(&heading)),
                ));
            }
            previous = Some(level);
        }

        for (rule, message, selector) in found {
            self.issue(rule, InspectionSeverity::Warning, &message, selector);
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
                &format!("Document has {count} h1 headings; verify there is one page topic."),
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
                let says_skip = {
                    let name = self.accessible_name(&link).to_lowercase();
                    name.contains("skip") || name.contains("jump to")
                };
                self.ids.contains_key(target) && (says_skip || MAIN_CONTENT_IDS.contains(&target))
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
        let nested: Vec<String> = self
            .document
            .select(&self.sel.interactive.nested_interactive)
            .map(|element| element_selector(&element))
            .collect();
        for selector in nested {
            self.issue(
                "nested-interactive",
                InspectionSeverity::Error,
                "Button is nested inside a link; nested interactive elements break accessibility and input handling.",
                Some(selector),
            );
        }
    }

    fn invalid_references(&mut self) {
        let mut missing = Vec::new();
        for element in self.document.select(&self.sel.aria.references) {
            for attribute in ["aria-labelledby", "aria-describedby"] {
                let Some(references) = element.value().attr(attribute) else {
                    continue;
                };
                for id in references.split_whitespace() {
                    if !self.ids.contains_key(id) {
                        missing.push((
                            format!("{attribute} references missing ID '{id}'."),
                            element_selector(&element),
                        ));
                    }
                }
            }
        }
        for (message, selector) in missing {
            self.issue(
                "invalid-aria-reference",
                InspectionSeverity::Error,
                &message,
                Some(selector),
            );
        }
    }

    /// Radio buttons that share a `name` form a group, which should sit in a
    /// fieldset with a legend. Groups are reported in the order their first
    /// radio appears in the document.
    fn radio_groups(&mut self) {
        let mut order: Vec<String> = Vec::new();
        let mut groups: HashMap<String, Vec<ElementRef<'_>>> = HashMap::new();
        for radio in self.document.select(&self.sel.forms.radios) {
            let name = radio.value().attr("name").unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            groups
                .entry(name.to_owned())
                .or_insert_with(|| {
                    order.push(name.to_owned());
                    Vec::new()
                })
                .push(radio);
        }

        let mut found = Vec::new();
        for name in order {
            let radios = &groups[&name];
            if radios.len() < 2 {
                continue;
            }
            let in_fieldset = radios
                .iter()
                .any(|radio| self.in_fieldset_with_legend(radio));
            if !in_fieldset {
                found.push((name, element_selector(&radios[0])));
            }
        }
        for (name, selector) in found {
            self.issue(
                "radio-group-legend",
                InspectionSeverity::Warning,
                &format!("Radio group '{name}' should be inside a fieldset with a legend."),
                Some(selector),
            );
        }
    }

    fn in_fieldset_with_legend(&self, element: &ElementRef<'_>) -> bool {
        let mut parent = element.parent();
        while let Some(node) = parent {
            if ElementRef::wrap(node).is_some_and(|ancestor| {
                ancestor.value().name() == "fieldset"
                    && ancestor.select(&self.sel.forms.legend).next().is_some()
            }) {
                return true;
            }
            parent = node.parent();
        }
        false
    }

    fn tables(&mut self) {
        let headerless: Vec<String> = self
            .document
            .select(&self.sel.structure.tables)
            .filter(|table| !is_layout_table(table))
            .filter(|table| {
                table
                    .select(&self.sel.structure.table_header)
                    .next()
                    .is_none()
            })
            .map(|table| element_selector(&table))
            .collect();
        for selector in headerless {
            self.issue(
                "table-headers",
                InspectionSeverity::Warning,
                "Table has no th elements; add headers so screen-reader users can navigate it.",
                Some(selector),
            );
        }
    }

    fn link_text(&mut self) {
        let mut found = Vec::new();
        for link in self.document.select(&self.sel.interactive.links) {
            let name = self.accessible_name(&link).to_lowercase();
            if name.is_empty() {
                found.push((
                    "Link has no visible text; add descriptive text or an aria-label.".to_owned(),
                    element_selector(&link),
                ));
            } else if GENERIC_LINK_TEXTS.contains(&name.as_str()) {
                found.push((
                    format!("Link text '{name}' is not descriptive out of context."),
                    element_selector(&link),
                ));
            }
        }
        for (message, selector) in found {
            self.issue(
                "link-text",
                InspectionSeverity::Warning,
                &message,
                Some(selector),
            );
        }
    }

    /// The name a screen reader would announce for `element`, or an empty
    /// string if it has none.
    ///
    /// In order: the text of the elements `aria-labelledby` points at, the
    /// `aria-label`, the element's own text (not for form controls, whose
    /// inner text is their options or default value, not a label), the `alt`
    /// of images and the `aria-label` of elements inside it, and the `alt`
    /// and `title` attributes.
    fn accessible_name(&self, element: &ElementRef<'_>) -> String {
        let referenced: Vec<&str> = element
            .value()
            .attr("aria-labelledby")
            .into_iter()
            .flat_map(str::split_whitespace)
            .filter_map(|id| self.ids.get(id))
            .flat_map(|elements| elements.iter().map(|e| e.text.as_str()))
            .filter(|text| !text.is_empty())
            .collect();
        if !referenced.is_empty() {
            return referenced.join(" ");
        }
        if let Some(label) = non_blank_attribute(element, "aria-label") {
            return label;
        }
        if !is_form_control(element) {
            let own = text(element);
            if !own.is_empty() {
                return own;
            }
            let from_inside: Vec<String> = element
                .select(&self.sel.aria.images_with_alt)
                .filter_map(|image| non_blank_attribute(&image, "alt"))
                .chain(
                    element
                        .select(&self.sel.aria.labelled_descendants)
                        .filter_map(|inner| non_blank_attribute(&inner, "aria-label")),
                )
                .collect();
            if !from_inside.is_empty() {
                return from_inside.join(" ");
            }
        }
        non_blank_attribute(element, "alt")
            .or_else(|| non_blank_attribute(element, "title"))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
struct IdElement {
    text: String,
}

fn collect_ids(document: &Html, sel: &Selectors) -> BTreeMap<String, Vec<IdElement>> {
    let mut ids: BTreeMap<String, Vec<IdElement>> = BTreeMap::new();
    for element in document.select(&sel.document.with_id) {
        let Some(id) = element.value().attr("id") else {
            continue;
        };
        ids.entry(id.to_owned()).or_default().push(IdElement {
            text: text(&element),
        });
    }
    ids
}

/// Whether the author marked a table as layout only (`role="presentation"`
/// or `role="none"`), which has no headers to announce.
fn is_layout_table(table: &ElementRef<'_>) -> bool {
    table.value().attr("role").is_some_and(|role| {
        matches!(
            role.trim().to_ascii_lowercase().as_str(),
            "presentation" | "none"
        )
    })
}

fn is_form_control(element: &ElementRef<'_>) -> bool {
    matches!(element.value().name(), "input" | "select" | "textarea")
}

fn non_blank_attribute(element: &ElementRef<'_>, attribute: &str) -> Option<String> {
    element
        .value()
        .attr(attribute)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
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

fn text(element: &ElementRef<'_>) -> String {
    element
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `value` escaped for use inside a double-quoted CSS attribute value.
fn escape_attribute(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A CSS selector that matches `element` and no other element of its document.
///
/// An element with an `id` is named by it. Any other element is named by its
/// path from the nearest ancestor that has one, or from the root: each step is
/// the tag and its position among the siblings of the same tag, which is how
/// `:nth-of-type` counts. (The id is only unique if the document has no
/// duplicate ids, which the `duplicate-id` rule reports.)
fn element_selector(element: &ElementRef<'_>) -> String {
    let mut steps = Vec::new();
    let mut current = Some(*element);
    while let Some(element) = current {
        let name = element.value().name();
        if let Some(id) = element.value().attr("id") {
            steps.push(format!(r#"{name}[id="{}"]"#, escape_attribute(id)));
            break;
        }
        let position = 1 + element
            .prev_siblings()
            .filter_map(ElementRef::wrap)
            .filter(|sibling| sibling.value().name() == name)
            .count();
        steps.push(format!("{name}:nth-of-type({position})"));
        current = element.parent().and_then(ElementRef::wrap);
    }
    steps.reverse();
    steps.join(" > ")
}

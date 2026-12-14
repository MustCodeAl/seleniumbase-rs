//! Pre-compiled CSS selectors grouped by inspection concern.

use std::sync::LazyLock;

use scraper::Selector;

/// Document-level metadata and landmark selectors.
pub(super) struct DocumentSelectors {
    pub(super) html: Selector,
    pub(super) title: Selector,
    pub(super) viewport: Selector,
    pub(super) main: Selector,
    pub(super) with_id: Selector,
}

/// Form control and grouping selectors.
pub(super) struct FormSelectors {
    pub(super) label_for: Selector,
    pub(super) form_controls: Selector,
    pub(super) radios: Selector,
    pub(super) legend: Selector,
}

/// Interactive element, link, and media selectors.
pub(super) struct InteractiveSelectors {
    pub(super) img: Selector,
    pub(super) interactive: Selector,
    pub(super) nested_interactive: Selector,
    pub(super) in_page_links: Selector,
    pub(super) links: Selector,
}

/// Heading and table structure selectors.
pub(super) struct StructureSelectors {
    pub(super) headings: Selector,
    pub(super) tables: Selector,
    pub(super) table_header: Selector,
}

/// ARIA reference and accessible-name selectors.
pub(super) struct AriaSelectors {
    pub(super) references: Selector,
    pub(super) labelled_descendants: Selector,
    pub(super) images_with_alt: Selector,
}

/// All constant CSS selectors used by the static HTML inspector.
pub(super) struct Selectors {
    pub(super) document: DocumentSelectors,
    pub(super) forms: FormSelectors,
    pub(super) interactive: InteractiveSelectors,
    pub(super) structure: StructureSelectors,
    pub(super) aria: AriaSelectors,
}

static SELECTORS: LazyLock<Selectors> = LazyLock::new(Selectors::build);

/// Returns the shared process-wide compiled inspector selectors.
pub(super) fn compiled() -> &'static Selectors {
    &SELECTORS
}

impl Selectors {
    fn build() -> Self {
        Self {
            document: DocumentSelectors {
                html: parse("html"),
                title: parse("title"),
                viewport: parse(r#"meta[name="viewport"]"#),
                main: parse("main, [role='main']"),
                with_id: parse("[id]"),
            },
            forms: FormSelectors {
                label_for: parse("label[for]"),
                form_controls: parse(
                    "input:not([type='hidden']):not([type='button']):not([type='submit']):not([type='reset']), select, textarea",
                ),
                radios: parse("input[type='radio']"),
                legend: parse("legend"),
            },
            interactive: InteractiveSelectors {
                img: parse("img"),
                interactive: parse("a[href], button"),
                nested_interactive: parse("a button"),
                in_page_links: parse("a[href^='#']"),
                links: parse("a[href]"),
            },
            structure: StructureSelectors {
                headings: parse("h1, h2, h3, h4, h5, h6"),
                tables: parse("table"),
                table_header: parse("th"),
            },
            aria: AriaSelectors {
                references: parse("[aria-labelledby], [aria-describedby]"),
                labelled_descendants: parse("[aria-label]"),
                images_with_alt: parse("img[alt]"),
            },
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "called with the inspector's constant selectors: a bad one is a bug, not an input error"
)]
fn parse(value: &str) -> Selector {
    Selector::parse(value).expect("built-in inspector selector must compile")
}

use scraper::Selector;

use crate::api::html_inspector::*;

fn page(body: &str) -> String {
    format!(
        r##"<html lang="en"><head><title>Example</title>
            <meta name="viewport" content="width=device-width, initial-scale=1"></head><body>
            <a href="#maincontent">Skip to main content</a>
            <main id="maincontent"><h1>Example</h1>{body}</main></body></html>"##
    )
}

fn rules(html: &str) -> Vec<String> {
    HtmlInspector::inspect(html)
        .expect("HtmlInspector::inspect should succeed")
        .issues
        .into_iter()
        .map(|issue| issue.rule)
        .collect()
}

#[test]
fn accepts_semantic_document() {
    let html = r##"
        <html lang="en"><head>
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>Example</title></head><body>
        <a href="#maincontent">Skip to main content</a>
        <main id="maincontent"><h1>Example</h1>
        <label>Name <input type="text"></label>
        <button aria-label="Save changes"></button>
        <img src="decorative.png" alt="">
        </main></body></html>
    "##;
    assert!(
        HtmlInspector::inspect(html)
            .expect("HtmlInspector::inspect should succeed")
            .is_clean()
    );
}

#[test]
fn reports_missing_labels_and_duplicate_ids() {
    let html = r#"
        <html lang="en"><head><title>Example</title></head><body><main>
        <h1>Example</h1><input id="name" placeholder="Name">
        <div id="same"></div><span id="same"></span>
        </main></body></html>
    "#;
    let result = HtmlInspector::inspect(html).expect("HtmlInspector::inspect should succeed");
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.rule == "form-control-label")
    );
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.rule == "duplicate-id")
    );
}

#[test]
fn validates_aria_labelledby_target_text() {
    let html = r##"
        <html lang="en"><head>
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>Example</title></head><body>
        <a href="#maincontent">Skip to main content</a>
        <main id="maincontent"><h1>Example</h1><span id="name-label">Name</span>
        <input aria-labelledby="name-label">
        </main></body></html>
    "##;
    assert!(
        HtmlInspector::inspect(html)
            .expect("HtmlInspector::inspect should succeed")
            .is_clean()
    );
}

#[test]
fn does_not_report_first_h2_as_heading_jump() {
    let html = r#"
        <html lang="en"><head><title>Example</title></head><body><main>
        <h2>Section</h2>
        </main></body></html>
    "#;
    let result = HtmlInspector::inspect(html).expect("HtmlInspector::inspect should succeed");
    assert!(
        !result
            .issues
            .iter()
            .any(|issue| issue.rule == "heading-order")
    );
    assert!(result.issues.iter().any(|issue| issue.rule == "page-h1"));
}

#[test]
fn reports_invalid_aria_reference_and_nested_button() {
    let html = r#"
        <html lang="en"><head><title>Example</title></head><body><main>
        <h1>Example</h1>
        <input aria-labelledby="missing-label">
        <a href="/"><button>Bad</button></a>
        </main></body></html>
    "#;
    let result = HtmlInspector::inspect(html).expect("HtmlInspector::inspect should succeed");
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.rule == "invalid-aria-reference")
    );
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.rule == "nested-interactive")
    );
}

#[test]
fn reports_generic_link_text_and_missing_table_headers() {
    let html = r#"
        <html lang="en"><head><title>Example</title></head><body><main>
        <h1>Example</h1>
        <a href="/">click here</a>
        <table><tr><td>No headers</td></tr></table>
        </main></body></html>
    "#;
    let result = HtmlInspector::inspect(html).expect("HtmlInspector::inspect should succeed");
    assert!(result.issues.iter().any(|issue| issue.rule == "link-text"));
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.rule == "table-headers")
    );
}

#[test]
fn accepts_document_with_enhanced_checks() {
    let html = r##"
        <html lang="en"><head>
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>Example</title></head><body>
        <a href="#maincontent">Skip to main content</a>
        <main id="maincontent"><h1>Example</h1>
        <a href="/about">About us</a>
        <table><tr><th>Name</th><td>Ada</td></tr></table>
        </main></body></html>
    "##;
    assert!(
        HtmlInspector::inspect(html)
            .expect("HtmlInspector::inspect should succeed")
            .is_clean()
    );
}

#[test]
fn every_reported_selector_matches_exactly_the_element_it_is_about() {
    // Many same-tag elements in different parents: the old `img:nth-of-type(index)`
    // matched all of them, or the wrong one.
    let html = page(
        r#"<div><img src="a"></div><div><img src="b"><p>x</p><img src="c"></div>
           <section><div><img src="d"></div></section>
           <ul><li><a href="/">here</a></li><li><a href="/two">here</a></li></ul>
           <table><tr><td>1</td></tr></table><table><tr><td>2</td></tr></table>"#,
    );
    let result = HtmlInspector::inspect(&html).expect("HtmlInspector::inspect should succeed");
    let document = Html::parse_document(&html);
    let mut checked = 0;
    for issue in &result.issues {
        let Some(selector) = &issue.selector else {
            continue;
        };
        if selector == "html" || selector == "title" || selector == "h1" {
            continue;
        }
        let parsed = Selector::parse(selector).unwrap_or_else(|e| panic!("{selector}: {e:?}"));
        let matches: Vec<_> = document.select(&parsed).collect();
        assert_eq!(
            matches.len(),
            1,
            "{selector} ({}) must name one element",
            issue.rule
        );
        checked += 1;
    }
    assert!(
        checked >= 8,
        "only {checked} selectors were checked: {:?}",
        result.issues
    );

    // And they name the right ones: the image in the second div is the third image in the document.
    let image_selectors: Vec<&str> = result
        .issues
        .iter()
        .filter(|i| i.rule == "image-alt")
        .filter_map(|i| i.selector.as_deref())
        .collect();
    let sources: Vec<String> = image_selectors
        .iter()
        .map(|s| {
            let parsed = Selector::parse(s).expect("parse value");
            document
                .select(&parsed)
                .next()
                .expect("iterator should yield item")
                .value()
                .attr("src")
                .expect("attr should succeed")
                .to_owned()
        })
        .collect();
    assert_eq!(sources, ["a", "b", "c", "d"]);
}

#[test]
fn an_element_with_an_id_is_named_by_it_and_a_path_stops_at_the_nearest_id() {
    let html = r#"<html lang="en"><head><title>t</title></head><body>
        <div id="box"><span><img src="x"></span></div><img id="logo" src="y"></body></html>"#;
    let result = HtmlInspector::inspect(html).expect("HtmlInspector::inspect should succeed");
    let selectors: Vec<&str> = result
        .issues
        .iter()
        .filter(|i| i.rule == "image-alt")
        .filter_map(|i| i.selector.as_deref())
        .collect();
    assert_eq!(
        selectors,
        [
            r#"div[id="box"] > span:nth-of-type(1) > img:nth-of-type(1)"#,
            r#"img[id="logo"]"#
        ]
    );
}

#[test]
fn a_selector_for_an_id_with_quotes_stays_valid_css() {
    let html = page(r#"<div id='say "hi"'></div><div id='say "hi"'></div>"#);
    let issue = HtmlInspector::inspect(&html)
        .expect("HtmlInspector::inspect should succeed")
        .issues
        .into_iter()
        .find(|i| i.rule == "duplicate-id")
        .expect("matching item should exist");
    let selector = issue.selector.expect("selector should succeed");
    assert_eq!(selector, r#"[id="say \"hi\""]"#);
    assert_eq!(
        Html::parse_document(&html)
            .select(&Selector::parse(&selector).expect("parse value"))
            .count(),
        2
    );
}

#[test]
fn radio_groups_are_reported_in_document_order_every_time() {
    use std::fmt::Write as _;
    let mut radios = String::new();
    for g in [5, 2, 9, 0, 7, 1, 8, 3, 6, 4] {
        let _ = write!(
            radios,
            r#"<input type="radio" name="g{g}" id="a{g}"><input type="radio" name="g{g}" id="b{g}">"#
        );
    }
    let html = page(&radios);
    let first = HtmlInspector::inspect(&html)
        .expect("HtmlInspector::inspect should succeed")
        .issues;
    let groups: Vec<&str> = first
        .iter()
        .filter(|i| i.rule == "radio-group-legend")
        .map(|i| i.message.as_str())
        .collect();
    let expected: Vec<String> = [5, 2, 9, 0, 7, 1, 8, 3, 6, 4]
        .iter()
        .map(|g| format!("Radio group 'g{g}' should be inside a fieldset with a legend."))
        .collect();
    assert_eq!(groups, expected);
    for _ in 0..20 {
        assert_eq!(
            HtmlInspector::inspect(&html)
                .expect("HtmlInspector::inspect should succeed")
                .issues,
            first
        );
    }
}

#[test]
fn a_radio_group_in_a_fieldset_with_a_legend_is_fine_and_a_lone_radio_is_ignored() {
    let grouped = page(
        r#"<fieldset><legend>Size</legend>
           <label><input type="radio" name="size"> S</label><label><input type="radio" name="size"> M</label>
           </fieldset><label><input type="radio" name="solo"> only</label>"#,
    );
    assert!(!rules(&grouped).contains(&"radio-group-legend".to_owned()));
    let bare = page(
        r#"<label><input type="radio" name="size"> S</label><label><input type="radio" name="size"> M</label>"#,
    );
    let issue = HtmlInspector::inspect(&bare)
        .expect("HtmlInspector::inspect should succeed")
        .issues
        .into_iter()
        .find(|i| i.rule == "radio-group-legend")
        .expect("matching item should exist");
    assert!(
        issue.selector.is_some(),
        "the group points at its first radio"
    );
}

#[test]
fn a_select_or_textarea_is_not_labelled_by_its_own_content() {
    for control in [
        "<select><option>Red</option><option>Green</option></select>",
        "<textarea>default text</textarea>",
    ] {
        assert!(
            rules(&page(control)).contains(&"form-control-label".to_owned()),
            "{control} has no label"
        );
    }
    for control in [
        r#"<select aria-label="Colour"><option>Red</option></select>"#,
        r#"<label for="c">Colour</label><select id="c"><option>Red</option></select>"#,
        r"<label>Notes <textarea></textarea></label>",
    ] {
        assert!(
            !rules(&page(control)).contains(&"form-control-label".to_owned()),
            "{control} is labelled"
        );
    }
}

#[test]
fn a_link_or_button_is_named_by_what_is_inside_it() {
    for named in [
        r#"<a href="/"><img src="h.png" alt="Home"></a>"#,
        r#"<button><img src="s.png" alt="Save"></button>"#,
        r#"<a href="/" aria-label="Home"></a>"#,
        r#"<a href="/"><svg aria-label="Home"></svg></a>"#,
        r#"<a href="/" title="Home"></a>"#,
        r#"<span id="n">Home</span><a href="/" aria-labelledby="n"></a>"#,
    ] {
        let found = rules(&page(named));
        assert!(
            !found.contains(&"interactive-name".to_owned()),
            "{named}: {found:?}"
        );
        assert!(
            !found.contains(&"link-text".to_owned()),
            "{named}: {found:?}"
        );
    }
    for unnamed in [
        r#"<a href="/"></a>"#,
        r#"<a href="/"><img src="h.png" alt=""></a>"#,
        r"<button></button>",
    ] {
        assert!(
            rules(&page(unnamed)).contains(&"interactive-name".to_owned()),
            "{unnamed}"
        );
    }
}

#[test]
fn a_link_with_only_an_aria_label_is_not_told_to_add_an_aria_label() {
    let found = HtmlInspector::inspect(&page(r#"<a href="/cart" aria-label="Shopping cart"></a>"#))
        .expect("HtmlInspector::inspect should succeed");
    assert!(found.is_clean(), "{:?}", found.issues);
    // A generic accessible name is still generic.
    assert!(
        rules(&page(r#"<a href="/x" aria-label="read more"></a>"#))
            .contains(&"link-text".to_owned())
    );
}

#[test]
fn a_skip_link_may_point_at_any_element_that_exists() {
    let html = |link: &str| {
        format!(
            r#"<html lang="en"><head><title>t</title>
            <meta name="viewport" content="width=device-width"></head><body>
            {link}<nav>menu</nav><main id="primary"><h1>x</h1><section id="s2">two</section></main></body></html>"#
        )
    };
    for accepted in [
        r##"<a href="#primary">Skip to content</a>"##,
        r##"<a href="#s2">Jump to the results</a>"##,
        r##"<a href="#primary" aria-label="Skip navigation"><img src="x" alt=""></a>"##,
    ] {
        assert!(
            !rules(&html(accepted)).contains(&"skip-link".to_owned()),
            "{accepted}"
        );
    }
    for rejected in [
        "",
        r##"<a href="#s2">Section two</a>"##,
        r##"<a href="#nowhere">Skip to content</a>"##,
        r##"<a href="#">Skip to content</a>"##,
        r#"<a href="/other#primary">Skip to content</a>"#,
    ] {
        assert!(
            rules(&html(rejected)).contains(&"skip-link".to_owned()),
            "{rejected}"
        );
    }
}

#[test]
fn the_conventional_main_content_ids_still_count_without_the_word_skip() {
    let html = r##"<html lang="en"><head><title>t</title>
        <meta name="viewport" content="width=device-width"></head><body>
        <a href="#content">Main</a><main id="content"><h1>x</h1></main></body></html>"##;
    assert!(!rules(html).contains(&"skip-link".to_owned()));
}

#[test]
fn issues_follow_the_documented_rule_order() {
    let html = r#"<html><head></head><body><img src="a"><h3></h3><table><tr><td>x</td></tr></table></body></html>"#;
    let found = rules(html);
    let position = |rule: &str| {
        found
            .iter()
            .position(|r| r == rule)
            .unwrap_or_else(|| panic!("{rule} in {found:?}"))
    };
    assert!(position("document-lang") < position("document-title"));
    assert!(position("document-title") < position("skip-link"));
    assert!(position("skip-link") < position("meta-viewport"));
    assert!(position("meta-viewport") < position("image-alt"));
    assert!(position("image-alt") < position("empty-heading"));
    assert!(position("empty-heading") < position("table-headers"));
    assert!(position("table-headers") < position("main-landmark"));
}

#[test]
fn severity_is_ordered_and_the_result_helpers_agree_with_it() {
    assert!(InspectionSeverity::Warning < InspectionSeverity::Error);
    let warnings_only = InspectionResult {
        issues: vec![InspectionIssue {
            rule: "x".to_owned(),
            severity: InspectionSeverity::Warning,
            message: String::new(),
            selector: None,
        }],
    };
    assert!(!warnings_only.is_clean() && !warnings_only.has_errors());
    assert!(InspectionResult::default().is_clean());
}

#[test]
fn an_svg_title_is_not_the_page_title() {
    let html = r#"<html lang="en"><head></head><body><main><h1>x</h1>
        <svg width="10" height="10"><title>A chart</title></svg></main></body></html>"#;
    assert!(rules(html).contains(&"document-title".to_owned()));

    // The page's own title still counts, wherever the SVG one sits.
    let both = r#"<html lang="en"><head><title>Real</title></head><body><main><h1>x</h1>
        <svg><title>Tooltip</title></svg></main></body></html>"#;
    assert!(!rules(both).contains(&"document-title".to_owned()));
}

#[test]
fn a_layout_table_is_not_asked_for_headers() {
    for role in ["presentation", "none", " PRESENTATION "] {
        let html = page(&format!(
            r#"<table role="{role}"><tr><td>layout</td></tr></table>"#
        ));
        assert!(
            !rules(&html).contains(&"table-headers".to_owned()),
            "role={role:?}"
        );
    }
    let data = page(r#"<table role="grid"><tr><td>x</td></tr></table>"#);
    assert!(rules(&data).contains(&"table-headers".to_owned()));
}

#[test]
fn markup_that_is_not_a_document_is_still_inspected() {
    // The parser supplies the missing html/head/body, and the checks run on that.
    let found = rules("just text");
    assert!(found.contains(&"document-lang".to_owned()));
    assert!(found.contains(&"document-title".to_owned()));
    assert_ne!(rules(""), [] as [String; 0]);
}

#[test]
fn full_inspection_is_deterministic_across_repeated_runs() {
    let html = page(
        r#"
        <img src="a.png">
        <input type="text" id="z-dup">
        <div id="z-dup"></div>
        <div id="a-dup"></div><span id="a-dup"></span>
        <div id="m-dup"></div><span id="m-dup"></span>
        <input type="radio" name="z-group" aria-label="Z1"><input type="radio" name="z-group" aria-label="Z2">
        <input type="radio" name="a-group" aria-label="A1"><input type="radio" name="a-group" aria-label="A2">
        <input type="radio" name="m-group" aria-label="M1"><input type="radio" name="m-group" aria-label="M2">
        <input aria-labelledby="missing-ref" aria-label="Ref">
        <h3>Jump</h3>
        <table><tr><td>Cell</td></tr></table>
        <a href="/more">read more</a>
        "#,
    );
    let first = HtmlInspector::inspect(&html)
        .expect("HtmlInspector::inspect should succeed")
        .issues;
    let dup_messages: Vec<&str> = first
        .iter()
        .filter(|i| i.rule == "duplicate-id")
        .map(|i| i.message.as_str())
        .collect();
    assert_eq!(
        dup_messages,
        [
            "ID 'a-dup' is used 2 times.",
            "ID 'm-dup' is used 2 times.",
            "ID 'z-dup' is used 2 times.",
        ]
    );
    let radio_messages: Vec<&str> = first
        .iter()
        .filter(|i| i.rule == "radio-group-legend")
        .map(|i| i.message.as_str())
        .collect();
    assert_eq!(
        radio_messages,
        [
            "Radio group 'z-group' should be inside a fieldset with a legend.",
            "Radio group 'a-group' should be inside a fieldset with a legend.",
            "Radio group 'm-group' should be inside a fieldset with a legend.",
        ]
    );
    for _ in 0..25 {
        assert_eq!(
            HtmlInspector::inspect(&html)
                .expect("HtmlInspector::inspect should succeed")
                .issues,
            first
        );
    }
}

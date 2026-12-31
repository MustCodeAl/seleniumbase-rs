use super::*;

#[cfg(test)]
mod tests_xpath_branches {
    use super::*;

    #[test]
    fn a_union_is_cut_at_the_pipes_outside_strings_predicates_and_groups() {
        assert_eq!(xpath_union_branches(".//a | //b"), [".//a ", " //b"]);
        assert_eq!(
            xpath_union_branches("./a|/html/body"),
            ["./a", "/html/body"]
        );
        assert_eq!(xpath_union_branches(".//a | .//b | .//c").len(), 3);
        assert_eq!(xpath_union_branches(".//a"), [".//a"]);
        assert_eq!(xpath_union_branches(""), [""]);
        assert_eq!(xpath_union_branches("a |"), ["a ", ""]);
        // A `|` in a string, a predicate or a group is no branch of the whole.
        for xpath in [
            ".//a[@title='x | //y']",
            ".//a[@title=\"x | //y\"]",
            ".//a[@x=\"it's | //y\"]",
            ".//a[b | c]",
            ".//a[b[c | d]]",
            "(.//a | .//b)[1]",
            "((.//a | .//b) | .//c)",
            "count(.//a | .//b)",
        ] {
            assert_eq!(xpath_union_branches(xpath), [xpath], "{xpath}");
        }
        // Quotes of the other kind inside a string do not end it, and text that is not
        // ASCII does not upset the cut.
        assert_eq!(
            xpath_union_branches(".//a[@x=\"it's\"] | .//b[@y='say \"hi\"']"),
            [".//a[@x=\"it's\"] ", " .//b[@y='say \"hi\"']"]
        );
        assert_eq!(
            xpath_union_branches(".//a[.='日本語'] | .//b"),
            [".//a[.='日本語'] ", " .//b"]
        );
    }

    #[test]
    fn the_root_branch_is_the_first_that_starts_with_a_slash_or_a_call_of_id() {
        for (xpath, branch) in [
            ("//td", "//td"),
            ("  /html/body ", "/html/body"),
            (".//a | //b", "//b"),
            ("./a|/html/body", "/html/body"),
            ("//a | //b", "//a"),
            ("(//td)[1]", "(//td)[1]"),
            ("( ( //td))", "( ( //td))"),
            ("(.//a | //b)", "(.//a | //b)"),
            ("((.//a) | ( //b))", "((.//a) | ( //b))"),
            ("id('x')//a", "id('x')//a"),
            ("id ( 'x' )", "id ( 'x' )"),
            (".//a | id(\"x\")", "id(\"x\")"),
            (".//a[@x='|'] | //b", "//b"),
        ] {
            assert_eq!(xpath_root_branch(xpath), Some(branch), "{xpath}");
        }
        for xpath in [
            "",
            ".//td",
            "./td",
            "(.//td)[1]",
            ".//a | .//b",
            "./a|./b",
            "(.//a | (.//b))",
            ".//a[@title='x | //y']",
            ".//a[@title=\"x | //y\"]",
            ".//a[.//b]",
            ".//a[//b]",
            ".//a[@href='/x']",
            "parent::div",
            "..",
            "self::a[id('x')]",
            // A name that begins with `id` is not a call of `id()`.
            "id/a",
            "idx/a",
            "identity",
        ] {
            assert_eq!(xpath_root_branch(xpath), None, "{xpath}");
        }
    }

    #[test]
    fn ten_thousand_nested_groups_are_read_on_a_small_stack() {
        let deep = |inner: &str| format!("{}{inner}{}", "(".repeat(10_000), ")".repeat(10_000));
        let (root, relative) = (deep("//a"), deep(".//a"));
        let answers = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                (
                    xpath_root_branch(&root).map(str::len),
                    xpath_root_branch(&relative).map(str::len),
                )
            })
            .expect("a thread")
            .join()
            .expect("the check returns");
        // Past the bound a branch counts as starting at the root, the answer that confines.
        assert_eq!(answers, (Some(20_003), Some(20_004)));
    }

    #[test]
    fn a_branch_in_more_groups_than_the_bound_counts_as_starting_at_the_root() {
        use super::super::xpath::MAX_GROUP_DEPTH;
        let nested = |depth: usize| format!("{}.//a{}", "(".repeat(depth), ")".repeat(depth));
        assert_eq!(xpath_root_branch(&nested(MAX_GROUP_DEPTH)), None);
        assert!(xpath_root_branch(&nested(MAX_GROUP_DEPTH + 1)).is_some());
    }
}

#[cfg(test)]
mod selector_tests {
    use super::*;
    use crate::error::ErrorKind;

    #[cfg(feature = "webdriver")]
    fn variant_name(by: WebDriverBy) -> String {
        format!("{by:?}")
    }

    /// The kind and text `SelectorRef::auto` finds in `selector`.
    fn classify(selector: &str) -> (&'static str, String) {
        match SelectorRef::auto(selector) {
            SelectorRef::Css(v) => ("css", v.to_owned()),
            SelectorRef::XPath(v) => ("xpath", v.to_owned()),
            SelectorRef::LinkText(v) => ("link", v.to_owned()),
            SelectorRef::PartialLinkText(v) => ("partial", v.to_owned()),
            SelectorRef::Id(v) => ("id", v.to_owned()),
            SelectorRef::Name(v) => ("name", v.to_owned()),
            SelectorRef::TagName(v) => ("tag", v.to_owned()),
            SelectorRef::ClassName(v) => ("class", v.to_owned()),
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn css_selector_to_by() {
        let by = SelectorRef::Css("#id")
            .to_by()
            .expect("to by should succeed");
        assert!(variant_name(by).contains("Css"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn xpath_selector_to_by() {
        let by = SelectorRef::XPath("//div")
            .to_by()
            .expect("to by should succeed");
        assert!(variant_name(by).contains("XPath"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn id_selector_to_by() {
        let by = SelectorRef::Id("user")
            .to_by()
            .expect("to by should succeed");
        assert!(variant_name(by).contains("Id"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn name_selector_to_by() {
        let by = SelectorRef::Name("username")
            .to_by()
            .expect("to by should succeed");
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::Name("username".to_owned()))
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn tag_name_selector_to_by() {
        let by = SelectorRef::TagName("input")
            .to_by()
            .expect("to by should succeed");
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::Tag("input".to_owned()))
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn class_name_selector_to_by() {
        let by = SelectorRef::ClassName("btn")
            .to_by()
            .expect("to by should succeed");
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::ClassName("btn".to_owned()))
        );
    }

    #[test]
    fn by_constants_and_enum() {
        assert_eq!(By::ID, "id");
        assert_eq!(By::NAME, "name");
        assert_eq!(By::XPATH, "xpath");
        assert_eq!(By::LINK_TEXT, "link text");
        assert_eq!(By::PARTIAL_LINK_TEXT, "partial link text");
        assert_eq!(By::TAG_NAME, "tag name");
        assert_eq!(By::CLASS_NAME, "class name");
        assert_eq!(By::CSS_SELECTOR, "css selector");

        assert_eq!(By::Id.as_str(), "id");
        assert_eq!(By::Name.as_str(), "name");
        assert_eq!(By::XPath.as_str(), "xpath");
        assert_eq!(By::LinkText.as_str(), "link text");
        assert_eq!(By::PartialLinkText.as_str(), "partial link text");
        assert_eq!(By::TagName.as_str(), "tag name");
        assert_eq!(By::ClassName.as_str(), "class name");
        assert_eq!(By::Css.as_str(), "css selector");

        assert_eq!("id".parse::<By>().expect("parse value"), By::Id);
        assert_eq!("name".parse::<By>().expect("parse value"), By::Name);
        assert_eq!("xpath".parse::<By>().expect("parse value"), By::XPath);
        assert_eq!(
            "link text".parse::<By>().expect("parse value"),
            By::LinkText
        );
        assert_eq!(
            "partial link text".parse::<By>().expect("parse value"),
            By::PartialLinkText
        );
        assert_eq!("tag name".parse::<By>().expect("parse value"), By::TagName);
        assert_eq!(
            "class name".parse::<By>().expect("parse value"),
            By::ClassName
        );
        assert_eq!("css selector".parse::<By>().expect("parse value"), By::Css);
    }

    #[test]
    fn tuple_conversions() {
        assert_eq!(
            Selector::from((By::Id, "submit")),
            Selector::Id("submit".to_owned())
        );
        assert_eq!(
            Selector::from((By::ID, "submit")),
            Selector::Id("submit".to_owned())
        );
        assert_eq!(
            Selector::from((By::Name, "q")),
            Selector::Name("q".to_owned())
        );
        assert_eq!(
            Selector::from((By::NAME, "q")),
            Selector::Name("q".to_owned())
        );
        assert_eq!(
            Selector::from((By::XPath, "//div")),
            Selector::XPath("//div".to_owned())
        );
        assert_eq!(
            Selector::from((By::XPATH, "//div")),
            Selector::XPath("//div".to_owned())
        );
        assert_eq!(
            Selector::from((By::LinkText, "Home")),
            Selector::LinkText("Home".to_owned())
        );
        assert_eq!(
            Selector::from((By::LINK_TEXT, "Home")),
            Selector::LinkText("Home".to_owned())
        );
        assert_eq!(
            Selector::from((By::PartialLinkText, "Hom")),
            Selector::PartialLinkText("Hom".to_owned())
        );
        assert_eq!(
            Selector::from((By::PARTIAL_LINK_TEXT, "Hom")),
            Selector::PartialLinkText("Hom".to_owned())
        );
        assert_eq!(
            Selector::from((By::TagName, "button")),
            Selector::TagName("button".to_owned())
        );
        assert_eq!(
            Selector::from((By::TAG_NAME, "button")),
            Selector::TagName("button".to_owned())
        );
        assert_eq!(
            Selector::from((By::ClassName, "active")),
            Selector::ClassName("active".to_owned())
        );
        assert_eq!(
            Selector::from((By::CLASS_NAME, "active")),
            Selector::ClassName("active".to_owned())
        );
        assert_eq!(
            Selector::from((By::Css, ".btn")),
            Selector::Css(".btn".to_owned())
        );
        assert_eq!(
            Selector::from((By::CSS_SELECTOR, ".btn")),
            Selector::Css(".btn".to_owned())
        );

        assert_eq!(
            SelectorRef::from((By::Id, "submit")),
            SelectorRef::Id("submit")
        );
        assert_eq!(
            SelectorRef::from((By::ID, "submit")),
            SelectorRef::Id("submit")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn link_text_selector_to_by() {
        let by = SelectorRef::LinkText("Home")
            .to_by()
            .expect("to by should succeed");
        assert!(variant_name(by).contains("LinkText"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn partial_link_text_selector_to_by() {
        let by = SelectorRef::PartialLinkText("Hom")
            .to_by()
            .expect("to by should succeed");
        assert!(variant_name(by).contains("PartialLinkText"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn empty_selector_fails() {
        assert!(SelectorRef::Css("  ").to_by().is_err());
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn css_with_contains_runs_as_xpath_for_the_driver() {
        let by = SelectorRef::auto("button:contains(\"Go on\")")
            .to_by()
            .expect("to by should succeed");
        assert_eq!(
            variant_name(by),
            variant_name(WebDriverBy::XPath(
                ".//button[contains(., 'Go on')]".to_owned()
            ))
        );
    }

    #[test]
    fn contains_css_the_converter_cannot_read_stays_css() {
        // An unterminated string is not something it can turn into XPath.
        #[cfg(feature = "webdriver")]
        {
            let by = SelectorRef::Css("a:contains(\"open")
                .to_by()
                .expect("to by should succeed");
            assert!(variant_name(by).contains("Css"));
        }
        assert_eq!(
            Selector::from("a:contains(\"open"),
            Selector::css("a:contains(\"open")
        );
    }

    #[test]
    fn a_selector_that_crosses_a_shadow_root_is_css_and_stays_whole() {
        for selector in [
            "my-app::shadow button",
            "my-app ::shadow .form ::shadow input",
            // The first piece may be XPath: the pieces are read when the
            // element is looked up.
            "//my-app::shadow button",
            "button:contains(\"Go\")::shadow a",
        ] {
            assert_eq!(SelectorRef::auto(selector), SelectorRef::Css(selector));
            assert_eq!(Selector::from(selector), Selector::css(selector));
            #[cfg(feature = "webdriver")]
            {
                let by = SelectorRef::auto(selector)
                    .to_by()
                    .expect("to by should succeed");
                assert_eq!(format!("{by}"), format!("CSS({selector})"));
            }
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_selector_that_ends_on_a_shadow_root_is_refused_by_every_method() {
        for selector in [
            "my-app ::shadow",
            "my-app::shadow",
            "a ::shadow b ::shadow  ",
        ] {
            let error = SelectorRef::auto(selector)
                .to_by()
                .expect_err("to by should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(m)
                if m.contains("cannot end on a shadow root")),
                "{selector:?}: {error}"
            );
        }
    }

    #[test]
    fn a_name_that_only_starts_with_shadow_is_no_shadow_selector() {
        assert_eq!(
            SelectorRef::auto("//a/parent::shadow-host"),
            SelectorRef::XPath("//a/parent::shadow-host")
        );
        assert_eq!(
            SelectorRef::auto("a::shadowed"),
            SelectorRef::Css("a::shadowed")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn every_kind_refuses_an_empty_or_blank_value() {
        for selector in [
            SelectorRef::Css(""),
            SelectorRef::XPath(" \t"),
            SelectorRef::Id(""),
            SelectorRef::Name(""),
            SelectorRef::TagName(" \t"),
            SelectorRef::ClassName(""),
            SelectorRef::LinkText(" "),
            SelectorRef::PartialLinkText(""),
        ] {
            let error = selector.to_by().expect_err("to by should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{selector:?}"
            );
        }
        assert!(SelectorRef::auto_by("link=").is_err());
        assert!(SelectorRef::auto_by("p_text=  ").is_err());
    }

    #[test]
    fn a_shadow_selector_with_contains_after_the_combinator_stays_css() {
        // `:contains(..)` is rewritten as XPath, which cannot be cut at a
        // shadow root: the shadow check comes first, as in `SelectorRef::to_by`.
        for selector in [
            "app::shadow a:contains(\"Go\")",
            "app ::shadow .row:contains('x') ::shadow b",
            "div > app::shadow li:contains(\"Two\")",
        ] {
            assert_eq!(
                Selector::from(selector),
                Selector::css(selector),
                "{selector}"
            );
            #[cfg(feature = "webdriver")]
            {
                let by = SelectorRef::auto(selector)
                    .to_by()
                    .expect("to by should succeed");
                assert_eq!(format!("{by}"), format!("CSS({selector})"), "{selector}");
            }
        }
    }

    #[test]
    fn contains_becomes_an_xpath_that_starts_at_the_context_node() {
        // An absolute `//p[..]` ignores where a search starts: from an element it
        // finds the matches of the whole document. `.//p[..]` stays inside.
        assert_eq!(
            Selector::from("p:contains('x')").lookup_form().into_owned(),
            Selector::xpath(".//p[contains(., 'x')]")
        );
        assert_eq!(
            Selector::from("div > a:contains(\"Go\"), td:contains('x')")
                .lookup_form()
                .into_owned(),
            Selector::xpath(".//div/a[contains(., 'Go')] | .//td[contains(., 'x')]"),
            "every path of the union starts at the context node"
        );
        #[cfg(feature = "webdriver")]
        {
            let by = SelectorRef::auto("p:contains('x')")
                .to_by()
                .expect("to by should succeed");
            assert_eq!(format!("{by}"), "XPath(.//p[contains(., 'x')])");
        }
        // The converter that `BaseCase::convert_css_to_xpath` offers is unchanged.
        assert_eq!(
            css_to_xpath("p:contains('x')").expect("css to xpath should succeed"),
            "//p[contains(., 'x')]"
        );
    }

    #[test]
    fn what_an_element_is_called_is_not_always_a_selector() {
        for selector in [
            "#a",
            "div > .row",
            "//a[@x='1']",
            "link=Edit",
            "a:contains('>>')",
            "li:nth-child(2)",
        ] {
            assert!(is_lookup_selector(selector), "{selector}");
        }
        // The chain of an element found from another, and an element found by position.
        for name in [
            "#cart >> .row",
            "a >> b >> c",
            "#a >> ..",
            point_name(10, -20).as_str(),
        ] {
            assert!(!is_lookup_selector(name), "{name}");
        }
        assert_eq!(point_name(10, -20), "element at (10, -20)");
    }

    /// Python SeleniumBase's rules, written as a table: input, kind, text.
    #[test]
    fn classification_follows_the_python_rules() {
        let table = [
            // XPath: a leading slash, ./ or an opening parenthesis.
            ("//div", "xpath", "//div"),
            ("/html/body", "xpath", "/html/body"),
            ("./span", "xpath", "./span"),
            (".//span", "xpath", ".//span"),
            ("(//a)[1]", "xpath", "(//a)[1]"),
            ("((//a)[1])[last()]", "xpath", "((//a)[1])[last()]"),
            ("(", "xpath", "("),
            ("  //div", "xpath", "  //div"),
            // XPath: the parent step and the axes.
            ("../div", "xpath", "../div"),
            ("..", "xpath", ".."),
            ("parent::div", "xpath", "parent::div"),
            ("ancestor-or-self::*", "xpath", "ancestor-or-self::*"),
            (
                "following-sibling::td[1]",
                "xpath",
                "following-sibling::td[1]",
            ),
            ("self::a", "xpath", "self::a"),
            // CSS that merely looks like something else.
            ("[name=q]", "css", "[name=q]"),
            ("[name=\"q\"]", "css", "[name=\"q\"]"),
            ("input[name='q']", "css", "input[name='q']"),
            ("[data-x='//y']", "css", "[data-x='//y']"),
            ("a[href^='/docs']", "css", "a[href^='/docs']"),
            (".parent", "css", ".parent"),
            ("parent", "css", "parent"),
            ("parent > child", "css", "parent > child"),
            ("div::before", "css", "div::before"),
            ("::selection", "css", "::selection"),
            ("*", "css", "*"),
            (":root", "css", ":root"),
            ("#a:not(.b) > c", "css", "#a:not(.b) > c"),
            ("a:nth-child(2n + 1)", "css", "a:nth-child(2n + 1)"),
            ("textarea", "css", "textarea"),
            ("text", "css", "text"),
            ("..parent", "css", "..parent"),
            ("", "css", ""),
            // Link text.
            ("link=Home", "link", "Home"),
            ("link_text=Home", "link", "Home"),
            ("text=Home", "link", "Home"),
            ("link=a=b", "link", "a=b"),
            ("link=", "link", ""),
            ("text=//div", "link", "//div"),
            ("link=link=x", "link", "link=x"),
            ("link= padded ", "link", " padded "),
            // Partial link text, every spelling.
            ("partial_link=Hom", "partial", "Hom"),
            ("partial_link_text=Hom", "partial", "Hom"),
            ("partial_text=Hom", "partial", "Hom"),
            ("p_link=Hom", "partial", "Hom"),
            ("p_link_text=Hom", "partial", "Hom"),
            ("p_text=Hom", "partial", "Hom"),
            // Prefixes are exact: case and leading space matter.
            ("LINK=Home", "css", "LINK=Home"),
            ("Text=Home", "css", "Text=Home"),
            (" link=Home", "css", " link=Home"),
            ("link =Home", "css", "link =Home"),
            // Unicode.
            ("link=Главная", "link", "Главная"),
            ("link=日本語", "link", "日本語"),
            ("p_text=Приват", "partial", "Приват"),
            ("ссылка=x", "css", "ссылка=x"),
            ("#日本語", "css", "#日本語"),
            ("//a[text()='日本語']", "xpath", "//a[text()='日本語']"),
        ];
        for (input, kind, text) in table {
            assert_eq!(classify(input), (kind, text.to_owned()), "input {input:?}");
        }
    }

    #[test]
    fn auto_prefers_partial_prefix_over_link_prefix() {
        // "partial_link_text=" must not be truncated by the shorter
        // "partial_link=" match, and neither may be read as link text.
        assert_eq!(
            SelectorRef::auto("partial_link_text=Check"),
            SelectorRef::PartialLinkText("Check")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn auto_by_produces_matching_locators() {
        assert!(
            variant_name(
                SelectorRef::auto_by("//div").expect("SelectorRef::auto_by should succeed")
            )
            .contains("XPath")
        );
        assert!(
            variant_name(
                SelectorRef::auto_by("parent::div").expect("SelectorRef::auto_by should succeed")
            )
            .contains("XPath")
        );
        assert!(
            variant_name(SelectorRef::auto_by("#id").expect("SelectorRef::auto_by should succeed"))
                .contains("Css")
        );
        assert!(
            variant_name(
                SelectorRef::auto_by("link=Home").expect("SelectorRef::auto_by should succeed")
            )
            .contains("LinkText")
        );
        assert!(
            variant_name(
                SelectorRef::auto_by("p_link=Hom").expect("SelectorRef::auto_by should succeed")
            )
            .contains("PartialLinkText")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn auto_by_rejects_empty_selector() {
        assert!(SelectorRef::auto_by("   ").is_err());
    }

    #[test]
    fn the_predicate_functions_agree_with_auto() {
        assert!(is_xpath_selector("//a[text()='Home']"));
        assert!(!is_link_text_selector("//a[text()='Home']"));
        assert!(is_link_text_selector("text=Home"));
        assert!(!is_link_text_selector("partial_text=Home"));
        assert!(is_partial_link_text_selector("p_text=Hom"));
        assert!(!is_partial_link_text_selector("text=Hom"));
        assert!(!is_xpath_selector("[name=q]"));
        assert!(!is_xpath_selector("a/b"));
    }

    #[test]
    fn a_selector_buf_agrees_with_selector_auto() {
        let expected = [
            ("#login", Selector::css("#login")),
            ("[name=q]", Selector::css("[name=q]")),
            ("//form/button", Selector::xpath("//form/button")),
            ("(//a)[1]", Selector::xpath("(//a)[1]")),
            ("parent::div", Selector::xpath("parent::div")),
            ("link=Sign in", Selector::link_text("Sign in")),
            ("text=Sign in", Selector::link_text("Sign in")),
            ("partial_link=Sign", Selector::partial_link_text("Sign")),
            ("p_text=Sign", Selector::partial_link_text("Sign")),
            ("link=日本語", Selector::link_text("日本語")),
        ];
        for (input, buf) in expected {
            assert_eq!(Selector::from(input), buf, "{input:?}");
            assert_eq!(Selector::from(input.to_owned()), buf);
            assert_eq!(Selector::from(&input.to_owned()), buf);
            assert_eq!(buf.as_selector(), SelectorRef::auto(input), "{input:?}");
        }
    }

    #[test]
    fn a_selector_buf_serializes_with_its_kind_for_the_page() {
        let cases = [
            (Selector::css("a"), r#"{"kind":"css","value":"a"}"#),
            (Selector::xpath("//a"), r#"{"kind":"xpath","value":"//a"}"#),
            (
                Selector::link_text("Hi"),
                r#"{"kind":"link_text","value":"Hi"}"#,
            ),
            (
                Selector::partial_link_text("Hi"),
                r#"{"kind":"partial_link_text","value":"Hi"}"#,
            ),
        ];
        for (buf, json) in cases {
            assert_eq!(
                serde_json::to_string(&buf).expect("serialize JSON to string"),
                json
            );
        }
    }

    #[test]
    fn serde_round_trip_keeps_the_kind() {
        for buf in [
            Selector::css("a"),
            // The explicit form survives, where the text form would be guessed as XPath.
            Selector::css("//not-really"),
            Selector::xpath("//a"),
            Selector::link_text("Hi"),
            Selector::partial_link_text("Hi"),
            Selector::id("usr"),
            Selector::name("field"),
            Selector::tag_name("button"),
            Selector::class_name("btn"),
            Selector::css("p:contains('x')"),
        ] {
            let json = serde_json::to_string(&buf).expect("serialize JSON to string");
            assert_eq!(
                serde_json::from_str::<Selector>(&json).expect("parse JSON string"),
                buf
            );
        }
        assert!(serde_json::from_str::<Selector>(r#"{"kind":"unknown","value":"a"}"#).is_err());
        assert!(serde_json::from_str::<Selector>("\"#a\"").is_err());
    }

    #[test]
    fn from_str_refuses_a_blank_selector() {
        for text in ["", "   ", "\t\n", "link=", "p_text=  "] {
            let error = text.parse::<Selector>().expect_err("parse should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn from_str_refuses_a_selector_that_ends_on_shadow() {
        for text in [
            "my-app ::shadow",
            "my-app::shadow",
            "a ::shadow b ::shadow  ",
        ] {
            let error = text.parse::<Selector>().expect_err("parse should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(m)
                if m.contains("cannot end on a shadow root")),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn from_str_agrees_with_from_str_slice() {
        for text in [
            "#login",
            "//form/button",
            "link=Sign in",
            "p_text=Sign",
            "app::shadow a",
            "p:contains('x')",
        ] {
            assert_eq!(
                text.parse::<Selector>().expect("parse value"),
                Selector::from(text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn check_holds_the_one_rule_for_every_kind() {
        for selector in [
            Selector::css(""),
            Selector::css(" \t"),
            Selector::xpath(" "),
            Selector::link_text(""),
            Selector::partial_link_text("\n"),
            Selector::css("app ::shadow"),
        ] {
            assert!(
                matches!(
                    selector.check().map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidSelector(_))
                ),
                "{selector:?}"
            );
        }
        for selector in [
            Selector::css("#a"),
            Selector::xpath("//a"),
            Selector::link_text("Go"),
            Selector::partial_link_text("G"),
            Selector::css("app::shadow a"),
            // Only CSS is cut at `::shadow`: this is the text of a link.
            Selector::link_text("app ::shadow"),
        ] {
            assert!(selector.check().is_ok(), "{selector:?}");
        }
    }

    #[test]
    fn as_str_is_the_text_without_a_prefix() {
        assert_eq!(Selector::css("a > b").as_str(), "a > b");
        assert_eq!(Selector::xpath("//a").as_str(), "//a");
        assert_eq!(Selector::link_text("Hi").as_str(), "Hi");
        assert_eq!(Selector::partial_link_text("Hi").as_str(), "Hi");
    }

    #[test]
    fn a_contains_selector_keeps_its_text_until_lookup() {
        let written = "p:contains('x')";
        let selector = Selector::from(written);
        // Construction keeps the text, so `Display` and what is recorded stay
        // on what the user wrote.
        assert_eq!(selector, Selector::css(written));
        assert_eq!(selector.to_string(), written);
        // The one rewrite is the lookup step, and it is today's XPath.
        assert_eq!(
            selector.lookup_form().into_owned(),
            Selector::xpath(".//p[contains(., 'x')]")
        );
        assert_eq!(
            Selector::from("div > a:contains(\"Go\"), td:contains('x')")
                .lookup_form()
                .into_owned(),
            Selector::xpath(".//div/a[contains(., 'Go')] | .//td[contains(., 'x')]")
        );
        // An explicit CSS selector is read the same way: `:contains()` is not CSS.
        assert_eq!(Selector::css(written).lookup_form(), selector.lookup_form());
    }

    #[test]
    fn every_other_selector_is_looked_up_as_it_is() {
        for selector in [
            Selector::css("div.card > a"),
            Selector::xpath("//p[contains(., 'x')]"),
            // The converter cannot read an unterminated string: it stays CSS.
            Selector::css("a:contains(\"open"),
            // A selector that crosses a shadow root stays whole.
            Selector::css("app::shadow a:contains(\"Go\")"),
            // The text of a link is not CSS.
            Selector::link_text("a:contains('x')"),
            Selector::partial_link_text("a:contains('x')"),
        ] {
            assert!(
                matches!(selector.lookup_form(), Cow::Borrowed(form) if *form == selector),
                "{selector:?}"
            );
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_selector_becomes_the_locator_of_its_lookup_form() {
        let by =
            |selector: Selector| format!("{:?}", selector.to_by().expect("to by should succeed"));
        assert_eq!(
            by(Selector::css("#a")),
            format!("{:?}", WebDriverBy::Css("#a".to_owned()))
        );
        assert_eq!(
            by(Selector::from("button:contains(\"Go on\")")),
            format!(
                "{:?}",
                WebDriverBy::XPath(".//button[contains(., 'Go on')]".to_owned())
            )
        );
        assert_eq!(
            by(Selector::css("button:contains(\"Go on\")")),
            format!(
                "{:?}",
                WebDriverBy::XPath(".//button[contains(., 'Go on')]".to_owned())
            )
        );
        assert!(Selector::css("").to_by().is_err());
        assert!(Selector::css("app ::shadow").to_by().is_err());
    }

    #[test]
    fn a_selector_buf_keeps_the_kind_of_a_selector() {
        // The borrowed and the owned view agree, kind for kind.
        for selector in [
            SelectorRef::Css("#a"),
            SelectorRef::XPath("//a"),
            SelectorRef::LinkText("Go"),
            SelectorRef::PartialLinkText("G"),
            SelectorRef::Id("user"),
            SelectorRef::Name("username"),
            SelectorRef::TagName("input"),
            SelectorRef::ClassName("btn"),
        ] {
            assert_eq!(Selector::from(selector).as_selector(), selector);
        }
    }

    #[test]
    fn a_selector_buf_displays_the_way_it_was_written() {
        assert_eq!(Selector::css("a > b").to_string(), "a > b");
        assert_eq!(Selector::xpath("//a").to_string(), "//a");
        assert_eq!(Selector::link_text("Hi").to_string(), "link=Hi");
        assert_eq!(
            Selector::partial_link_text("Hi").to_string(),
            "partial_link=Hi"
        );
        assert_eq!(Selector::id("usr").to_string(), "id=usr");
        assert_eq!(Selector::name("field").to_string(), "name=field");
        assert_eq!(Selector::tag_name("button").to_string(), "tag=button");
        assert_eq!(Selector::class_name("active").to_string(), "class=active");
    }

    #[test]
    fn an_id_becomes_an_attribute_selector_that_no_id_can_break() {
        let id = |value| format!("[id={}]", css_quoted(value, '"'));

        assert_eq!(id("user"), "[id=\"user\"]");
        assert_eq!(id("a\"b"), "[id=\"a\\\"b\"]");
        // A trailing backslash must not escape the closing quote.
        assert_eq!(id("a\\"), "[id=\"a\\\\\"]");
        assert_eq!(id("x\ny"), "[id=\"x\\a y\"]");
        assert_eq!(id("日本語"), "[id=\"日本語\"]");
    }

    #[test]
    fn css_quoting_escapes_the_quote_it_uses_and_nothing_else() {
        assert_eq!(css_quoted("it's", '\''), "'it\\'s'");
        assert_eq!(css_quoted("it's", '"'), "\"it's\"");
        assert_eq!(css_quoted("say \"hi\"", '"'), "\"say \\\"hi\\\"\"");
        assert_eq!(css_quoted("", '\''), "''");
        assert_eq!(css_quoted("a\0b", '\''), "'a\u{fffd}b'");
    }

    #[test]
    fn xpath_to_css_converts_what_has_an_exact_equivalent() {
        let table = [
            ("//div", "div"),
            ("//*", "*"),
            (".//span", "span"),
            ("  //p  ", "p"),
            ("//div[@id='x']", "div[id='x']"),
            ("//a[@class='link']", "a[class='link']"),
            ("//a[@class=\"btn primary\"]", "a[class='btn primary']"),
            ("//*[@id='x']", "*[id='x']"),
            (
                "//input[@type='text' and @name='q']",
                "input[type='text'][name='q']",
            ),
            (
                "//input[@type = 'text'  and  @name = \"q\"]",
                "input[type='text'][name='q']",
            ),
            ("//a[@href]", "a[href]"),
            ("//a[@href][@target='_blank']", "a[href][target='_blank']"),
            ("//a[@data-id='7']", "a[data-id='7']"),
            ("//a[@title=\"it's\"]", "a[title='it\\'s']"),
            ("//a[@title='back\\slash']", "a[title='back\\\\slash']"),
            ("//a[@title='日本語']", "a[title='日本語']"),
            ("//my-element[@x='1']", "my-element[x='1']"),
            ("//h1", "h1"),
            // Paths of several steps: `/` is a child, `//` a descendant.
            ("//div/span", "div > span"),
            ("//div//span", "div span"),
            (
                "//form[@id='f']//input[@name='q']",
                "form[id='f'] input[name='q']",
            ),
            (".//ul/li", "ul > li"),
            ("/html/body/div", "html > body > div"),
            // A position that comes before the other tests of its step.
            ("//div[2]", "div:nth-of-type(2)"),
            ("//ul/li[1]", "ul > li:nth-of-type(1)"),
            ("//*[3]", "*:nth-child(3)"),
            ("//li[2][@class='x']", "li[class='x']:nth-of-type(2)"),
            // contains() and starts-with() on an attribute.
            ("//a[contains(@href,'x')]", "a[href*='x']"),
            ("//a[contains( @class , \"it's\" )]", "a[class*='it\\'s']"),
            ("//a[starts-with(@href, '/x')]", "a[href^='/x']"),
            (
                "//a[@rel='x' and contains(@class,'b')]",
                "a[rel='x'][class*='b']",
            ),
            // id() and `or`.
            ("id('main')", "[id='main']"),
            ("id(\"main\")//a", "[id='main'] a"),
            ("//div[@id='a' or @id='b']", "div[id='a'], div[id='b']"),
            (
                "//div[@a='1' and @b='2' or @c]",
                "div[a='1'][b='2'], div[c]",
            ),
            ("//div[@a or @b]/span", "div[a] > span, div[b] > span"),
            (
                "//div[@a or @b][@c or @d]",
                "div[a][c], div[a][d], div[b][c], div[b][d]",
            ),
        ];
        for (xpath, css) in table {
            assert_eq!(
                xpath_to_css(xpath).expect("xpath to css should succeed"),
                css,
                "{xpath:?}"
            );
        }
    }

    #[test]
    fn xpath_to_css_refuses_what_css_would_change_the_meaning_of() {
        for xpath in [
            "",
            "   ",
            "//",
            "//[@id='x']",
            "//a[text()='Home']",
            "//a[contains(@class,'')]",
            "//a[starts-with(@class,'')]",
            "//a[contains(@class,x)]",
            "//a[contains(text(),'x')]",
            "//div[last()]",
            // A position after another test counts among the elements that
            // passed it; `:nth-of-type` counts every sibling of the tag.
            "//div[@id='a'][2]",
            "//div[2][3]",
            "//div[0]",
            "//div[@id='a' or 2]",
            "//div[@id='a' and 1=1]",
            "//div[@id='a'and@x='b']",
            "//div[@id=a]",
            "//div[@id='a]",
            "//div[@id='a'",
            "//div[@id='a']junk",
            "//div[@1abc='a']",
            "//div[@a:b='c']",
            "//div | //span",
            "/div",
            "/div/span",
            "//div/",
            "//div/@id",
            "//div/..",
            "id('a b')",
            "id('a')x",
            "div",
            "(//div)[1]",
            "//1div",
            "//div[@id='a'] [",
            "parent::div",
            "//a[not(@href)]",
            "//a[@href!='x']",
        ] {
            let error = xpath_to_css(xpath).expect_err("xpath to css should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{xpath:?} -> {error:?}"
            );
        }
    }

    #[test]
    fn xpath_to_css_refuses_an_or_that_fans_out_too_far() {
        let sixteen = format!("//a[{}]", vec!["@x"; 16].join(" or "));
        assert_eq!(
            xpath_to_css(&sixteen)
                .expect("xpath to css should succeed")
                .matches(", ")
                .count(),
            15
        );
        let seventeen = format!("//a[{}]", vec!["@x"; 17].join(" or "));
        assert!(xpath_to_css(&seventeen).is_err());
    }

    #[test]
    fn xpath_to_css_names_the_xpath_it_could_not_convert() {
        let message = xpath_to_css("//a[text()='Home']")
            .expect_err("xpath to css should fail")
            .to_string();
        assert!(message.contains("unsupported xpath"), "{message}");
        assert!(message.contains("//a[text()='Home']"), "{message}");
        let empty = xpath_to_css("")
            .expect_err("xpath to css should fail")
            .to_string();
        assert!(empty.contains("empty xpath"), "{empty}");
    }

    fn xpath_of(selector: Selector) -> String {
        match selector {
            Selector::XPath(xpath) => xpath,
            other => panic!("not XPath: {other:?}"),
        }
    }

    #[test]
    fn text_matches_ignore_ascii_case_unless_exact() {
        assert_eq!(
            text_match(".", "  Sign   In ", TextMatching::Contains),
            "contains(translate(normalize-space(.), 'ABCDEFGHIJKLMNOPQRSTUVWXYZ', \
             'abcdefghijklmnopqrstuvwxyz'), 'sign in')"
        );
        assert_eq!(
            text_match("@title", "Sign In", TextMatching::Exact),
            "normalize-space(@title)='Sign In'"
        );
    }

    #[test]
    fn a_quote_in_the_text_cannot_end_the_xpath_string() {
        let xpath = xpath_of(Selector::text(r#"it's "quoted"']"#, TextMatching::Exact));
        assert!(
            xpath.contains(r#"concat('it', "'", 's "quoted"', "'", ']')"#),
            "{xpath}"
        );
        let xpath = xpath_of(Selector::role(
            "x'] | //script[('",
            Some("n"),
            TextMatching::Contains,
        ));
        assert!(
            xpath.starts_with(r#".//*[@role="x'] | //script[('"]["#),
            "{xpath}"
        );
    }

    #[test]
    fn a_quote_in_the_text_cannot_add_a_branch_to_the_xpath() {
        for selector in [
            Selector::role(
                "x'] | //script[('",
                Some("n'] | //b['"),
                TextMatching::Contains,
            ),
            Selector::containing_text("x'] | //b['", Some("p")),
            Selector::containing_text("x'] | //b['", None),
            Selector::text("x\"] | //b[\"", TextMatching::Contains),
            Selector::label("x'] | //b['", TextMatching::Exact),
        ] {
            let xpath = xpath_of(selector);
            assert_eq!(xpath_union_branches(&xpath), [xpath.as_str()]);
            assert_eq!(xpath_root_branch(&xpath), None, "{xpath}");
        }
    }

    #[test]
    fn every_xpath_builder_starts_at_the_context_node() {
        // A search from an element evaluates a path from the root of the page whatever
        // element it starts from, so `Element::find` refuses one: the builders write
        // `.//`, which finds the same elements from the page and stays inside an element.
        for selector in [
            Selector::containing_text("Save", Some("button")),
            Selector::containing_text("Save", None),
            Selector::text("Save", TextMatching::Contains),
            Selector::text("Save", TextMatching::Exact),
            Selector::has_text("Save"),
            Selector::label("Email", TextMatching::Contains),
            Selector::role("button", Some("Save"), TextMatching::Contains),
            Selector::role("button", None, TextMatching::Exact),
            Selector::role("tab", None, TextMatching::Contains),
            Selector::role("", Some("Save"), TextMatching::Exact),
            Selector::role("", None, TextMatching::Contains),
        ] {
            let xpath = xpath_of(selector);
            assert_eq!(xpath_root_branch(&xpath), None, "{xpath}");
            assert!(
                xpath.starts_with(".//") || xpath.starts_with("self::"),
                "{xpath}"
            );
        }
    }

    #[test]
    fn the_label_that_names_a_control_is_looked_for_in_the_whole_page() {
        // A `<label for>` may sit anywhere in the document, outside the element
        // that is searched too: that part of the path stays absolute.
        for xpath in [
            xpath_of(Selector::label("Email", TextMatching::Contains)),
            xpath_of(Selector::role(
                "textbox",
                Some("Email"),
                TextMatching::Contains,
            )),
            xpath_of(Selector::role("", Some("Email"), TextMatching::Exact)),
        ] {
            assert!(xpath.starts_with(".//*["), "{xpath}");
            assert!(xpath.contains("@id=//label["), "{xpath}");
        }
    }

    #[test]
    fn text_takes_the_innermost_element_and_input_buttons() {
        let xpath = xpath_of(Selector::text("Go", TextMatching::Contains));
        assert!(
            xpath.starts_with(".//*[not(ancestor-or-self::head)]"),
            "{xpath}"
        );
        assert!(xpath.contains("and not(.//*[contains("), "{xpath}");
        assert!(xpath.contains("@type='submit'"), "{xpath}");
        assert!(xpath.contains("normalize-space(@value)"), "{xpath}");
    }

    #[test]
    fn has_text_tests_the_element_itself() {
        assert_eq!(
            xpath_of(Selector::has_text("Shoes")),
            "self::*[contains(translate(normalize-space(.), 'ABCDEFGHIJKLMNOPQRSTUVWXYZ', \
             'abcdefghijklmnopqrstuvwxyz'), 'shoes')]"
        );
        assert!(matches!(
            SelectorRef::auto(&xpath_of(Selector::has_text("x"))),
            SelectorRef::XPath(_)
        ));
    }

    #[test]
    fn label_follows_for_wrapping_labels_and_aria_label() {
        let xpath = xpath_of(Selector::label("Email", TextMatching::Exact));
        assert!(
            xpath.contains("@id=//label[normalize-space(.)='Email']/@for"),
            "{xpath}"
        );
        assert!(
            xpath.contains("ancestor::label[normalize-space(.)='Email']"),
            "{xpath}"
        );
        assert!(
            xpath.contains("normalize-space(@aria-label)='Email'"),
            "{xpath}"
        );
        assert!(xpath.contains("not(@type='hidden')"), "{xpath}");
    }

    #[test]
    fn role_uses_the_role_attribute_or_the_native_element() {
        let button = xpath_of(Selector::role("button", None, TextMatching::Contains));
        assert_eq!(
            button,
            ".//*[@role='button' or (not(@role) and (self::button or self::summary or \
             (self::input and (@type='button' or @type='submit' or @type='reset' or \
             @type='image'))))]"
        );
        let custom = xpath_of(Selector::role("tab", None, TextMatching::Contains));
        assert_eq!(custom, ".//*[@role='tab']");
        let any = xpath_of(Selector::role("", Some("Sign in"), TextMatching::Exact));
        assert!(any.starts_with(".//*[normalize-space(@aria-label)='Sign in' or (normalize-space(.)='Sign in' and not(.//*["), "{any}");
    }

    #[test]
    fn role_names_match_text_label_value_title_and_alt() {
        let xpath = xpath_of(Selector::role(
            "link",
            Some("About"),
            TextMatching::Contains,
        ));
        for source in ["@aria-label", ".", "@value", "@title", "@alt"] {
            assert!(
                xpath.contains(&format!("normalize-space({source})")),
                "{source}: {xpath}"
            );
        }
        assert!(xpath.contains("ancestor::label["), "{xpath}");
        assert!(
            xpath.contains("(self::a or self::area) and @href"),
            "{xpath}"
        );
    }

    #[test]
    fn every_role_helper_xpath_is_read_as_xpath() {
        for selector in [
            Selector::text("a", TextMatching::Contains),
            Selector::label("a", TextMatching::Contains),
            Selector::role("button", Some("a"), TextMatching::Contains),
            Selector::role("", None, TextMatching::Contains),
        ] {
            let xpath = xpath_of(selector);
            assert!(
                matches!(SelectorRef::auto(&xpath), SelectorRef::XPath(_)),
                "{xpath}"
            );
        }
    }
}

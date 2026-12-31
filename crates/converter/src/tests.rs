//! Unit tests for format detection, parsers, escaping, codegen, and Replay round-trips.

use crate::parsers::common::{
    StatementStyle, normalize_key_name, parse_string_literal, split_statements,
};
use crate::{
    ConvertOptions, ConverterError, DetectedFormat, Entry, ExportFormat, GenerateOptions,
    ProgramOptions, ReplayOptions, Step, StepType, TargetFormat, basecase_program,
    basecase_statements, cdp_program, cdp_statements, comment_text, convert_script, css_escape,
    css_string, detect_format, fn_ident, from_replay, generate, generate_by_name, parse_playwright,
    parse_puppeteer, parse_python_sb, parse_selenium_ide, pick_selector, rust_str, target_of,
    test_ident, to_replay, xpath_literal,
};

#[test]
fn detects_all_supported_source_formats_and_rejects_blank() {
    assert_eq!(
        detect_format(r#"{"tests":[{"name":"t","commands":[]}]}"#),
        DetectedFormat::SeleniumIde,
        "Selenium IDE project JSON"
    );
    assert_eq!(
        detect_format(r#"{"commands":[{"command":"open","target":"/"}]}"#),
        DetectedFormat::SeleniumIde,
        "Selenium IDE single-test JSON"
    );
    assert_eq!(
        detect_format(r#"[{"command":"open","target":"/"}]"#),
        DetectedFormat::SeleniumIde,
        "Selenium IDE command array JSON"
    );
    assert_eq!(
        detect_format(r#"{"title":"Flow","steps":[]}"#),
        DetectedFormat::Puppeteer,
        "Chrome DevTools Recorder JSON"
    );
    assert_eq!(
        detect_format(
            "import { test, expect } from '@playwright/test';\nawait page.goto('https://a.test');"
        ),
        DetectedFormat::Playwright,
        "Playwright script"
    );
    assert_eq!(
        detect_format("const puppeteer = require('puppeteer');\nawait page.type('#q', 'hi');"),
        DetectedFormat::Puppeteer,
        "Puppeteer script"
    );
    assert_eq!(
        detect_format(
            "from seleniumbase import BaseCase\nclass T(BaseCase):\n    def test_a(self):\n        self.open('https://a.test')\n"
        ),
        DetectedFormat::PythonSb,
        "Python SeleniumBase script"
    );
    let err = convert_script("  \n\t ", &ConvertOptions::default())
        .expect_err("blank input must return EmptySource");
    assert!(
        matches!(err, ConverterError::EmptySource),
        "expected EmptySource, got {err:?}"
    );
}

#[test]
fn selector_builders_handle_mixed_case_roles_and_side_targets() {
    let pw = parse_playwright(
        "\
await page.getByRole('Button', { name: 'Save' }).click();
await page.getByRole('LINK', { name: 'Docs', exact: true }).click();
await page.getByRole('TextBox').fill('hi');
await page.getByRole('CheckBox').check();
await page.getByRole('Radio').check();
await page.getByRole('ComboBox').selectOption('us');
await page.getByRole('Dialog').click();
await page.getByText('Hello', { exact: true }).click();
await page.getByLabel('Email').fill('a@b.test');
await page.getByPlaceholder('Search').fill('rust');
await page.getByTestId('go-btn').click();
",
    );
    assert!(
        pw.warnings.is_empty(),
        "unexpected warnings: {:?}",
        pw.warnings
    );
    assert_eq!(pw.steps.len(), 11, "expected 11 locator steps");

    let sel = |idx: usize| pick_selector(&pw.steps[idx]).expect("step should have a selector");
    assert!(
        sel(0).contains("self::button"),
        "Button role fallback: {}",
        sel(0)
    );
    assert!(
        sel(0).contains(r#"@role="button""#),
        "lowercase role attr: {}",
        sel(0)
    );
    assert!(
        sel(0).contains(r#"contains(normalize-space(.), "Save")"#),
        "contains name: {}",
        sel(0)
    );
    assert!(
        sel(1).contains("self::a[@href]"),
        "LINK role fallback: {}",
        sel(1)
    );
    assert!(
        sel(1).contains(r#"normalize-space(.)="Docs""#),
        "exact name: {}",
        sel(1)
    );
    assert!(
        sel(2).contains("self::textarea"),
        "TextBox fallback: {}",
        sel(2)
    );
    assert!(
        sel(3).contains(r#"@type="checkbox""#),
        "CheckBox fallback: {}",
        sel(3)
    );
    assert!(
        sel(4).contains(r#"@type="radio""#),
        "Radio fallback: {}",
        sel(4)
    );
    assert!(
        sel(5).contains("self::select"),
        "ComboBox fallback: {}",
        sel(5)
    );
    assert_eq!(sel(6), r#"//*[@role="dialog"]"#, "generic role XPath");
    assert_eq!(
        sel(7),
        r#"//*[normalize-space(.)="Hello"]"#,
        "exact getByText"
    );
    assert_eq!(
        sel(8),
        r#"//*[contains(@aria-label, "Email") or @id=(//label[contains(normalize-space(.), "Email")]/@for)]"#,
        "contains getByLabel"
    );
    assert_eq!(sel(9), r#"[placeholder="Search"]"#, "getByPlaceholder");
    assert_eq!(sel(10), r#"[data-testid="go-btn"]"#, "getByTestId");
}

#[test]
fn selenium_ide_target_prefixes_convert_to_selectors() {
    let side = parse_selenium_ide(
        r#"{"commands":[
            {"command":"click","target":"id=login-btn"},
            {"command":"click","target":"id=123bad"},
            {"command":"click","target":"name=email"},
            {"command":"click","target":"css=.primary"},
            {"command":"click","target":"xpath=//button"},
            {"command":"click","target":"linkText=Home"},
            {"command":"click","target":"partialLinkText=Sign"}
        ]}"#,
    )
    .expect("valid .side JSON");
    let got: Vec<&str> = side
        .steps
        .iter()
        .map(|s| pick_selector(s).expect("converted target"))
        .collect();
    assert_eq!(
        got,
        [
            "#login-btn",
            r#"[id="123bad"]"#,
            r#"[name="email"]"#,
            ".primary",
            "//button",
            "link=Home",
            "partial_link=Sign",
        ],
        "Selenium IDE target conversions"
    );
}

#[test]
fn string_literal_parses_valid_and_rejects_compound_expressions() {
    assert_eq!(parse_string_literal(r#""hello""#).as_deref(), Some("hello"));
    assert_eq!(
        parse_string_literal(r"'user\'s'").as_deref(),
        Some("user's")
    );
    assert_eq!(
        parse_string_literal(r#""a\nb\tc""#).as_deref(),
        Some("a\nb\tc")
    );
    assert_eq!(
        parse_string_literal(r#""escaped\\""#).as_deref(),
        Some(r"escaped\")
    );
    assert_eq!(
        parse_string_literal(r#"r"C:\Users\name""#).as_deref(),
        Some(r"C:\Users\name")
    );
    assert_eq!(
        parse_string_literal(r#""""multi"quote""""#).as_deref(),
        Some(r#"multi"quote"#)
    );
    assert_eq!(
        parse_string_literal(r#""""escaped \"\"\" inside""""#).as_deref(),
        Some(r#"escaped \"\"\" inside"#)
    );
    assert_eq!(
        parse_string_literal(r#""""trailing\\""""#).as_deref(),
        Some(r"trailing\\")
    );

    let rejected = [
        r#""https://a.test" + "/login""#,
        "'a' + 'b'",
        r#""a" if cond else "b""#,
        "'a' if cond else 'b'",
        "`a` + `b`",
        "`hello ${name}`",
        r#"f"hello {name}""#,
        r#"r"a" + r"b""#,
        r#""""a""" + """b""""#,
        "'''a''' if cond else '''b'''",
        r#""""unterminated\""" "#,
        r#""unterminated\""#,
        r#"""" "#,
    ];
    for expr in rejected {
        assert_eq!(
            parse_string_literal(expr),
            None,
            "must reject non-literal expression: {expr}"
        );
    }

    let py = parse_python_sb(r#"self.open("https://a.test" + "/login")"#);
    assert_eq!(py.steps.len(), 1);
    assert_eq!(py.steps[0].step_type, StepType::Unsupported);
    assert_eq!(py.warnings.len(), 1);

    let pw = parse_playwright(r#"await page.goto("https://a.test" + "/login");"#);
    assert_eq!(pw.steps.len(), 1);
    assert_eq!(pw.steps[0].step_type, StepType::Unsupported);
    assert_eq!(pw.warnings.len(), 1);
}

#[test]
fn wait_for_states_preserve_visible_attached_and_reject_hidden_or_detached() {
    let pw = parse_playwright(
        "\
await page.locator('#a').waitFor();
await page.locator('#b').waitFor({ state: 'visible' });
await page.locator('#c').waitFor({ state: 'attached' });
await page.locator('#d').waitFor({ state: 'hidden' });
await page.locator('#e').waitFor({ state: 'detached' });
await page.locator('#f').waitFor({ state: dynState });
await page.waitForSelector('#g');
await page.waitForSelector('#h', { state: 'visible' });
await page.waitForSelector('#i', { state: 'attached' });
await page.waitForSelector('#j', { state: 'hidden' });
await page.waitForSelector('#k', { state: 'detached' });
",
    );
    assert_eq!(pw.steps.len(), 11, "expected 11 wait steps");
    assert_eq!(
        pw.warnings.len(),
        5,
        "hidden/detached/dynamic states must warn"
    );

    let expected = [
        (StepType::WaitFor, Some(true)),
        (StepType::WaitFor, Some(true)),
        (StepType::WaitFor, Some(false)),
        (StepType::Unsupported, None),
        (StepType::Unsupported, None),
        (StepType::Unsupported, None),
        (StepType::WaitFor, Some(true)),
        (StepType::WaitFor, Some(true)),
        (StepType::WaitFor, Some(false)),
        (StepType::Unsupported, None),
        (StepType::Unsupported, None),
    ];
    for (idx, (kind, vis)) in expected.iter().enumerate() {
        assert_eq!(&pw.steps[idx].step_type, kind, "playwright wait step {idx}");
        assert_eq!(pw.steps[idx].visible, *vis, "playwright wait visible {idx}");
    }

    let pup = parse_puppeteer(
        "\
await page.waitForSelector('#a');
await page.waitForSelector('#b', { visible: true });
await page.waitForSelector('#c', { hidden: true });
",
    )
    .expect("valid Puppeteer JS");
    assert_eq!(pup.steps.len(), 3, "expected 3 puppeteer wait steps");
    assert_eq!(pup.warnings.len(), 1, "puppeteer hidden: true must warn");
    assert_eq!(pup.steps[0].step_type, StepType::WaitFor);
    assert_eq!(pup.steps[0].visible, Some(false));
    assert_eq!(pup.steps[1].step_type, StepType::WaitFor);
    assert_eq!(pup.steps[1].visible, Some(true));
    assert_eq!(pup.steps[2].step_type, StepType::Unsupported);
}

#[test]
fn send_keys_distinguishes_plain_words_from_key_tokens() {
    assert_eq!(normalize_key_name("\n").as_deref(), Some("Enter"));
    assert_eq!(normalize_key_name("\t").as_deref(), Some("Tab"));
    assert_eq!(normalize_key_name("Keys.ENTER").as_deref(), Some("Enter"));
    assert_eq!(normalize_key_name("${KEY_TAB}").as_deref(), Some("Tab"));

    let plain_words = [
        "home", "end", "up", "down", "left", "right", "tab", "del", "enter", "return",
    ];
    for word in plain_words {
        let py = parse_python_sb(&format!(r##"self.send_keys("#q", "{word}")"##));
        assert_eq!(py.steps.len(), 1, "python send_keys {word}");
        assert_eq!(
            py.steps[0].step_type,
            StepType::Change,
            "python plain word {word}"
        );
        assert_eq!(py.steps[0].value.as_deref(), Some(word));
        assert_eq!(py.steps[0].key, None);

        let side_json = serde_json::json!({
            "commands": [{"command": "sendKeys", "target": "id=q", "value": word}]
        })
        .to_string();
        let side = parse_selenium_ide(&side_json).expect("valid .side JSON");
        assert_eq!(side.steps.len(), 1, "side sendKeys {word}");
        assert_eq!(
            side.steps[0].step_type,
            StepType::Change,
            "side plain word {word}"
        );
        assert_eq!(side.steps[0].value.as_deref(), Some(word));
        assert_eq!(side.steps[0].key, None);
    }

    let quoted_keys_literal = parse_python_sb(r##"self.send_keys("#q", "Keys.ENTER")"##);
    assert_eq!(quoted_keys_literal.steps[0].step_type, StepType::Change);
    assert_eq!(
        quoted_keys_literal.steps[0].value.as_deref(),
        Some("Keys.ENTER")
    );
}

#[test]
fn send_keys_emits_key_press_for_special_key_tokens() {
    let py_special = parse_python_sb(
        r##"
self.send_keys("#q", Keys.ENTER)
self.send_keys("#q", Keys.TAB)
self.send_keys("#q", Keys.HOME)
self.send_keys("#q", "\n")
self.send_keys("#q", "\t")
"##,
    );
    assert!(
        py_special.warnings.is_empty(),
        "warnings: {:?}",
        py_special.warnings
    );
    let py_keys: Vec<Option<&str>> = py_special.steps.iter().map(|s| s.key.as_deref()).collect();
    assert!(
        py_special
            .steps
            .iter()
            .all(|s| s.step_type == StepType::KeyPress),
        "all Python special keys must emit KeyPress"
    );
    assert_eq!(
        py_keys,
        [
            Some("Enter"),
            Some("Tab"),
            Some("Home"),
            Some("Enter"),
            Some("Tab")
        ]
    );

    let side_special = parse_selenium_ide(
        r#"{"commands":[
            {"command":"sendKeys","target":"id=q","value":"${KEY_ENTER}"},
            {"command":"sendKeys","target":"","value":"${KEY_TAB}"},
            {"command":"sendKeys","target":"id=q","value":"\n"},
            {"command":"sendKeys","target":"id=q","value":"\t"}
        ]}"#,
    )
    .expect("valid .side special keys");
    assert!(
        side_special.warnings.is_empty(),
        "warnings: {:?}",
        side_special.warnings
    );
    assert!(
        side_special
            .steps
            .iter()
            .all(|s| s.step_type == StepType::KeyPress),
        "all Selenium IDE special keys must emit KeyPress"
    );
    let side_keys: Vec<Option<&str>> = side_special
        .steps
        .iter()
        .map(|s| s.key.as_deref())
        .collect();
    assert_eq!(
        side_keys,
        [Some("Enter"), Some("Tab"), Some("Enter"), Some("Tab")]
    );
    assert_eq!(pick_selector(&side_special.steps[1]), None);
}

#[test]
fn escaping_and_rust_injection_safety() {
    let lit = rust_str("a\"\\;\n\0\u{202e}\u{e007}");
    assert_eq!(lit, r#""a\"\\;\n\0\u{202e}\u{e007}""#);
    assert!(!lit.contains('\n') && !lit.contains('\u{202e}'));

    let note = comment_text("bad\nlet pwn = 1;\u{202e}");
    assert_eq!(note, r"bad let pwn = 1;\u{202e}");
    assert!(!note.contains('\n') && !note.contains('\u{202e}'));

    assert_eq!(fn_ident("match"), "match_");
    assert_eq!(fn_ident("gen"), "gen_");
    assert_eq!(fn_ident("123go"), "_123go");
    assert_eq!(test_ident("async", "fallback"), "async_test");
    assert_eq!(test_ident("42 items", "fallback"), "test_42_items");
    assert!(
        fn_ident("x() { evil(); } fn y")
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "fn_ident must emit only identifier chars"
    );

    assert_eq!(css_escape("1foo:bar"), r"\31 foo\:bar");
    assert_eq!(css_string("a\"b\\c\nd"), r#""a\"b\\c\a d""#);
    assert_eq!(xpath_literal(r#"a"b'c"#), r#"concat("a", '"', "b'c")"#);

    let mut malicious = Step::new(StepType::Unsupported);
    malicious.description = Some(String::from("bad\nstd::process::exit(1);"));
    let bc = basecase_statements(&malicious);
    let cdp = cdp_statements(&malicious);
    assert_eq!(bc.lines.len(), 1);
    assert_eq!(cdp.lines.len(), 1);
    assert!(!bc.lines[0].contains('\n'));
    assert!(!cdp.lines[0].contains('\n'));
}

#[test]
fn empty_select_codegen_skips_without_importing_select_by() {
    let mut empty_select = Step::new(StepType::Select);
    empty_select.target = Some(target_of("#country"));

    let cdp = cdp_statements(&empty_select);
    assert_eq!(cdp.lines, ["// skipped: select has no option"]);
    assert!(
        cdp.imports.is_empty(),
        "SelectBy must not be imported for empty select"
    );

    let bc = basecase_statements(&empty_select);
    assert_eq!(bc.lines, ["// skipped: select has no option"]);

    let prog = cdp_program(&[empty_select], &ProgramOptions::default());
    assert!(
        !prog.contains("SelectBy"),
        "generated program must not import SelectBy"
    );
    assert!(prog.contains("// skipped: select has no option"));

    let mut blank_select = Step::new(StepType::Select);
    blank_select.target = Some(target_of("#country"));
    blank_select.text = Some(String::new());
    blank_select.value = Some(String::new());
    blank_select.index = Some(-1.0);
    let blank_cdp = cdp_statements(&blank_select);
    assert_eq!(blank_cdp.lines, ["// skipped: select has no option"]);
    assert!(blank_cdp.imports.is_empty());

    let mut valid_select = Step::new(StepType::Select);
    valid_select.target = Some(target_of("#country"));
    valid_select.value = Some(String::from("us"));
    let valid_cdp = cdp_statements(&valid_select);
    assert_eq!(valid_cdp.imports, ["SelectBy"]);
    assert_eq!(
        valid_cdp.lines,
        [r##"page.locator("#country").select_option(SelectBy::Value("us")).await?;"##]
    );
}

#[test]
fn parser_edge_cases_cover_titles_comments_chains_and_locator_suffixes() {
    let pw_title = parse_playwright(
        "test('user\\'s login', async ({ page }) => {\n  await page.click('#go');\n});",
    );
    assert_eq!(pw_title.title, "user's login");
    assert_eq!(pw_title.steps.len(), 1);
    assert!(pw_title.warnings.is_empty());

    let js_stmts = split_statements(
        "\
/* a */ await page.click('#x') /* b */ /* c */
await page.fill('#glob', \"src/*/*.rs\") /* trailing */
await page.fill('#lit', \"/*\") // /* not a block comment
/* multi
   comment */ await /* mid */ page.click('#y') /* end */
",
        StatementStyle::Js,
    );
    let texts: Vec<&str> = js_stmts.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "await page.click('#x')",
            r#"await page.fill('#glob', "src/*/*.rs")"#,
            r#"await page.fill('#lit', "/*")"#,
            "await  page.click('#y')",
        ],
        "JS block comments and string literals"
    );

    let py_chained = parse_python_sb(
        "self.click(\"#a\").then(\"#b\")\nself.click(\"button:has-text('ok)')\")\n",
    );
    assert_eq!(py_chained.steps.len(), 2);
    assert_eq!(py_chained.steps[0].step_type, StepType::Unsupported);
    assert_eq!(py_chained.warnings.len(), 1);
    assert_eq!(py_chained.steps[1].step_type, StepType::Click);
    assert_eq!(
        pick_selector(&py_chained.steps[1]),
        Some("button:has-text('ok)')")
    );

    let pw_chains = parse_playwright(
        "\
await page.locator('.row').first().last().click();
await page.locator('.row').nth(2).first().click();
await page.locator('.row').first().nth(0).last().click();
await page.getByRole('Button', { name: 'Buy' }).nth(1).first().click();
",
    );
    assert!(
        pw_chains.warnings.is_empty(),
        "warnings: {:?}",
        pw_chains.warnings
    );
    assert_eq!(pw_chains.steps.len(), 4);
    for step in &pw_chains.steps[..3] {
        assert_eq!(step.step_type, StepType::Click);
        assert_eq!(pick_selector(step), Some(".row"));
    }
    assert!(
        pick_selector(&pw_chains.steps[3])
            .expect("role selector")
            .contains("self::button")
    );
}

#[test]
fn basecase_cdp_and_replay_round_trips() {
    let pw_script = "\
import { test } from '@playwright/test';
test('user\\'s checkout', async ({ page }) => {
  await page.goto('https://shop.test/login');
  await page.fill('#email', 'a@b.test');
  await page.click('#submit');
  await page.waitForSelector('#done', { state: 'visible' });
  await page.waitForSelector('#dom', { state: 'attached' });
});
";
    let bc_res = convert_script(
        pw_script,
        &ConvertOptions {
            target: Some(TargetFormat::Basecase),
            entry: Some(Entry::Test),
            ..ConvertOptions::default()
        },
    )
    .expect("Playwright -> BaseCase conversion");
    assert_eq!(bc_res.detected_format, DetectedFormat::Playwright);
    assert_eq!(bc_res.title, "user's checkout");
    assert_eq!(bc_res.output.filename, "user_s_checkout.rs");
    assert_eq!(bc_res.output.mime, "text/x-rust");
    assert!(bc_res.output.text.contains("async fn user_s_checkout()"));
    assert!(
        bc_res
            .output
            .text
            .contains(r#"sb.open("https://shop.test/login").await?;"#)
    );
    assert!(
        bc_res
            .output
            .text
            .contains(r##"sb.type_text("#email", "a@b.test").await?;"##)
    );
    assert!(bc_res.output.text.contains(
        r##"sb.wait_for_element_visible("#done", std::time::Duration::from_secs(10)).await?;"##
    ));
    assert!(bc_res.output.text.contains(
        r##"sb.wait_for_element_present("#dom", std::time::Duration::from_secs(10)).await?;"##
    ));

    let py_script = "\
from seleniumbase import BaseCase
class CheckoutTest(BaseCase):
    def test_checkout(self):
        self.open(\"https://shop.test\")
        self.send_keys(\"#q\", Keys.ENTER)
        self.select_option_by_text(\"#country\", \"US\")
        self.wait_for_element_visible(\"#ok\")
";
    let cdp_res = convert_script(
        py_script,
        &ConvertOptions {
            target: Some(TargetFormat::Cdp),
            entry: Some(Entry::Main),
            ..ConvertOptions::default()
        },
    )
    .expect("Python SB -> sb_cdp conversion");
    assert_eq!(cdp_res.detected_format, DetectedFormat::PythonSb);
    assert!(
        cdp_res.output.text.contains(
            "use seleniumbase_rs::sb_cdp::{Browser, Key, LaunchOptions, SelectBy, State};"
        )
    );
    assert!(
        cdp_res
            .output
            .text
            .contains("#[tokio::main]\nasync fn main()")
    );
    assert!(
        cdp_res
            .output
            .text
            .contains(r##"page.locator("#q").press(Key::Enter).await?;"##)
    );
    assert!(
        cdp_res
            .output
            .text
            .contains(r##"page.locator("#country").select_option(SelectBy::Text("US")).await?;"##)
    );
}

#[test]
fn replay_json_and_program_exports_round_trip() {
    let mut viewport = Step::new(StepType::Viewport);
    viewport.width = Some(1440.0);
    viewport.height = Some(900.0);
    let mut nav = Step::new(StepType::Navigate);
    nav.url = Some(String::from("https://shop.test"));
    let mut click = Step::new(StepType::Click);
    click.target = Some(target_of("#login"));
    let mut change = Step::new(StepType::Change);
    change.target = Some(target_of("#user"));
    change.value = Some(String::from("alice"));
    let mut key = Step::new(StepType::KeyPress);
    key.key = Some(String::from("Enter"));
    let mut wait_vis = Step::new(StepType::WaitFor);
    wait_vis.target = Some(target_of("#dash"));
    wait_vis.visible = Some(true);
    let mut wait_dom = Step::new(StepType::WaitFor);
    wait_dom.target = Some(target_of("#node"));
    wait_dom.visible = Some(false);
    let mut scroll = Step::new(StepType::Scroll);
    scroll.x = Some(0.0);
    scroll.y = Some(420.0);
    let steps = [
        viewport, nav, click, change, key, wait_vis, wait_dom, scroll,
    ];

    let recording = to_replay(
        &steps,
        &ReplayOptions {
            title: Some(String::from("Login Flow")),
            viewport: None,
        },
    );
    let rec_val = serde_json::to_value(&recording).expect("serialize ReplayRecording");
    let round_tripped = from_replay(&rec_val);
    assert_eq!(round_tripped.len(), 8, "all 8 steps should round-trip");
    assert_eq!(round_tripped[0].step_type, StepType::Viewport);
    assert_eq!(round_tripped[0].width, Some(1440.0));
    assert_eq!(round_tripped[1].url.as_deref(), Some("https://shop.test"));
    assert_eq!(pick_selector(&round_tripped[2]), Some("#login"));
    assert_eq!(round_tripped[3].step_type, StepType::SetValue);
    assert_eq!(round_tripped[3].value.as_deref(), Some("alice"));
    assert_eq!(round_tripped[4].key.as_deref(), Some("Enter"));
    assert_eq!(round_tripped[5].visible, Some(true));
    assert_eq!(round_tripped[6].visible, Some(false));
    assert_eq!(round_tripped[7].y, Some(420.0));

    let exported = generate(
        ExportFormat::Devtools,
        &steps,
        &GenerateOptions {
            name: Some(String::from("Login Flow")),
            ..GenerateOptions::default()
        },
    );
    assert_eq!(exported.filename, "login_flow.json");
    assert_eq!(exported.mime, "application/json");
    let reparsed = parse_puppeteer(&exported.text).expect("parse exported Replay JSON");
    assert_eq!(reparsed.title, "Login Flow");
    assert_eq!(reparsed.steps.len(), 8);
    assert!(reparsed.warnings.is_empty());

    let bc_prog = basecase_program(&steps, &ProgramOptions::default());
    assert!(bc_prog.contains("sb.set_window_size(1440, 900).await?;"));
    let by_name =
        generate_by_name("cdp", &steps, &GenerateOptions::default()).expect("generate_by_name cdp");
    assert_eq!(by_name.mime, "text/x-rust");
    let bad_fmt = generate_by_name("unknown", &steps, &GenerateOptions::default())
        .expect_err("unknown export format must error");
    assert!(matches!(bad_fmt, ConverterError::UnknownExportFormat(_)));
}

#[test]
fn parse_string_and_number_literals_cover_quotes_escapes_and_rejections() {
    use crate::parsers::common::{parse_number_literal, parse_string_literal};

    assert_eq!(
        parse_string_literal(r#""hello\nworld""#).as_deref(),
        Some("hello\nworld")
    );
    assert_eq!(
        parse_string_literal(r"'it\'s\tgood'").as_deref(),
        Some("it's\tgood")
    );
    assert_eq!(
        parse_string_literal(r#"r"C:\new\tab""#).as_deref(),
        Some(r"C:\new\tab")
    );
    assert_eq!(
        parse_string_literal("'''multi\nline'''").as_deref(),
        Some("multi\nline")
    );
    assert_eq!(
        parse_string_literal("`plain template`").as_deref(),
        Some("plain template")
    );
    assert_eq!(
        parse_string_literal("f\"static\"").as_deref(),
        Some("static")
    );
    assert_eq!(parse_string_literal("f\"hello {name}\""), None);
    assert_eq!(parse_string_literal("`hello ${name}`"), None);
    assert_eq!(parse_string_literal("not_a_literal"), None);

    assert_eq!(parse_number_literal("42"), Some(42.0));
    assert_eq!(parse_number_literal(" -3.25 "), Some(-3.25));
    assert_eq!(parse_number_literal(""), None);
    assert_eq!(parse_number_literal("12."), None);
    assert_eq!(parse_number_literal(".5"), None);
    assert_eq!(parse_number_literal("12px"), None);
}

use super::*;

/// The Rust for the statements `body` inside one test method of a
/// `BaseCase` class.
fn in_class(body: &str) -> ImportResult {
    let mut source = String::from(
        "from seleniumbase import BaseCase\n\n\nclass T(BaseCase):\n    def test_x(self):\n",
    );
    for line in body.lines() {
        source.push_str("        ");
        source.push_str(line);
        source.push('\n');
    }
    import_python(&source, &ImportOptions::default())
}

#[test]
fn print_of_an_f_string_is_one_println_and_a_text_index_is_parsed() {
    let result = in_class(
        "name = \"x\"\n\
         print(f\"Hello {name}\")\n\
         indexes = [\"0\", \"1\"]\n\
         for i in indexes:\n\
         \x20   self.select_option_by_index(\"#s\", i)",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "println!(\"Hello {}\", name);",
            "sb.select_option_by_index(\"#s\", i.parse().expect(\"a whole number\")).await?;",
        ],
    );
}

#[test]
fn assert_in_follows_the_membership_trait() {
    let result = in_class(
        "title = self.get_title()\n\
         self.assert_in(\"jq\", title.lower())\n\
         self.assert_in(\"a\", [\"a\", \"b\"])",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "sb.assert_in(\"jq\", &title.to_lowercase())?;",
            "sb.assert_in(\"a\".to_owned(), &[\"a\", \"b\"].map(String::from).to_vec())?;",
        ],
    );
}

#[test]
fn a_timeout_of_wait_for_element_and_an_attribute_of_the_options_are_builder_methods() {
    let result = in_class(
        "self.wait_for_element(\"#a\", timeout=3)\n\
         self.get_select_options(\"#s\", attribute=\"value\")",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "sb.wait_for_element(\"#a\").timeout(std::time::Duration::from_secs(3)).await?;",
            "sb.select_options(\"#s\").attribute(\"value\").await?;",
        ],
    );
}

#[test]
fn pure_cdp_assertions_are_rust_assertions() {
    let result = import_python(
        "from seleniumbase import sb_cdp\n\
         sb = sb_cdp.Chrome()\n\
         sb.assert_true(sb.is_selected(\"#a\"))\n\
         sb.assert_false(sb.is_selected(\"#a\"))\n\
         sb.assert_equal(sb.get_text(\"h1\"), \"Hi\")",
        &ImportOptions::default(),
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "let selected = page.locator(\"#a\").is_selected().await?;",
            "assert!(selected);",
            "assert!(!selected_2);",
            "assert_eq!(text.as_str(), \"Hi\");",
        ],
    );
}

#[test]
fn a_name_whose_assignment_was_not_converted_is_a_warning_when_it_is_used() {
    let result = in_class("name = self.no_such_method()\nself.click(name)");
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    assert_eq!(result.diagnostics.len(), 2, "{:?}", result.diagnostics);
}

#[test]
fn while_loops_are_translated_and_an_unknown_with_block_keeps_its_body() {
    let result = in_class(
        "n = 0\n\
         while n < 3:\n\
         \x20   self.click(\"#a\")\n\
         \x20   n += 1\n\
         with self.assert_raises(Exception):\n\
         \x20   self.click(\"#b\")",
    );
    assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "let mut n = 0;",
            "while n < 3 {",
            "n += 1;",
            "sb.click(\"#b\").await?;",
        ],
    );
}

#[test]
fn several_tests_keep_their_python_names() {
    let result = import_python(
        "from seleniumbase import BaseCase\n\n\n\
         class T(BaseCase):\n\
         \x20   def test_a(self):\n\
         \x20       self.open(\"https://a.test\")\n\n\
         \x20   def test_b(self):\n\
         \x20       self.open(\"https://b.test\")\n",
        &ImportOptions::default(),
    );
    assert_has(
        &result,
        &["async fn test_a(sb: Sb)", "async fn test_b(sb: Sb)"],
    );
}

#[test]
fn a_file_the_lexer_cannot_read_is_one_error_and_a_valid_shell() {
    let result = import_python(
        "self.open(\"https://a.test)\n",
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    );
    assert!(!result.is_complete());
    assert_has(&result, &["TODO(source line 1): could not read the file"]);
    syn::parse_file(&result.rust).expect("syn::parse_file should succeed");
}

/// The example of `docs/python-migration.md`.
#[test]
fn the_docs_example_converts_as_shown() {
    let python = r##"from seleniumbase import BaseCase

class LoginTest(BaseCase):
    def test_login(self):
        user = "alice"
        self.open("https://example.com/login")
        self.type("#username", user)
        self.type("#password", "secret")
        self.click("#submit")
        self.assert_text(f"Welcome, {user}")
"##;
    let result = import_python(
        python,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "login_test".to_owned(),
        },
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        result.rust,
        r##"//! Converted from Python by `sbrs import-python`. Run it with `cargo test --test login_test`
//! when this file is in your crate's `tests/` folder; `SB_HEADLESS=true` runs it
//! without a window. A comment marks each statement it could not convert.

use seleniumbase_rs::testing::{rstest, sb, Sb};
use seleniumbase_rs::{tokio, Result};

#[rstest]
#[tokio::test]
async fn login_test(sb: Sb) -> Result<()> {
    sb.run(async |sb| {
        let user = "alice";
        sb.open("https://example.com/login").await?;
        sb.type_text("#username", user).await?;
        sb.type_text("#password", "secret").await?;
        sb.click("#submit").await?;
        sb.assert_text(&format!("Welcome, {}", user), "html").await?;
        Ok(())
    })
    .await
}
"##
    );
}

/// Fails with the whole output when a line is missing.
fn assert_has(result: &ImportResult, lines: &[&str]) {
    for line in lines {
        assert!(
            result.rust.contains(line),
            "missing `{line}` in:\n{}\n{:?}",
            result.rust,
            result.diagnostics
        );
    }
}

#[test]
fn gap6_the_test_is_the_rstest_sb_fixture_form_mkfile_writes() {
    let result = in_class("self.open(\"https://example.test\")");
    assert_has(
        &result,
        &[
            "use seleniumbase_rs::testing::{rstest, sb, Sb};",
            "use seleniumbase_rs::{tokio, Result};",
            "#[rstest]\n#[tokio::test]\nasync fn imported_python_test(sb: Sb) -> Result<()> {",
            "    sb.run(async |sb| {",
            "        sb.open(\"https://example.test\").await?;",
            "        Ok(())\n    })\n    .await\n}",
        ],
    );
    assert!(!result.rust.contains("BrowserConfig"), "{}", result.rust);
    assert!(!result.rust.contains("run_browser_test"), "{}", result.rust);
}

#[test]
fn gap6_a_docstring_becomes_a_module_comment_and_main_is_dropped_silently() {
    let source = "\"\"\"A complete end-to-end test.\"\"\"\n\
                  from seleniumbase import BaseCase\n\
                  BaseCase.main(__name__, __file__)\n\n\n\
                  class T(BaseCase):\n\
                  \x20   def test_x(self):\n\
                  \x20       self.open(\"https://example.test\")\n\n\n\
                  if __name__ == \"__main__\":\n\
                  \x20   print(\"run me with pytest\")\n";
    let result = import_python(source, &ImportOptions::default());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert!(
        result.rust.starts_with("//! A complete end-to-end test."),
        "{}",
        result.rust
    );
    assert!(!result.rust.contains("TODO"), "{}", result.rust);
}

#[test]
fn gap1_methods_with_a_rust_equal_are_mapped_and_not_left_as_todos() {
    let result = in_class(
        "self.goto(\"https://example.test\")\n\
         self.switch_to_frame(\"#f\")\n\
         self.switch_to_default_content()\n\
         self.switch_to_parent_frame()\n\
         self.switch_to_window(0)\n\
         self.open_new_window()\n\
         self.highlight(\"h2\")\n\
         self.js_click(\"a#go\")\n\
         self.set_value(\"input#s\", \"100\")\n\
         self.drag_and_drop(\"#a\", \"#b\")\n\
         self.hover_and_click(\"#a\", \"#b\")\n\
         self.assert_link_text(\"Home\")\n\
         self.assert_element_not_visible(\"img\")\n\
         self.click_visible_elements(\"input.c\")\n\
         self.select_option_by_value(\"#s\", \"x\")\n\
         self.select_option_by_index(\"#s\", 2)\n\
         self.post_message(\"hi\")\n\
         self.wait_for_ready_state_complete()\n\
         self.clear_local_storage()\n\
         self.activate_demo_mode()",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "sb.goto(\"https://example.test\").await?;",
            "sb.switch_to_frame(\"#f\").await?;",
            "sb.switch_to_default_content().await?;",
            "sb.switch_to_parent_frame().await?;",
            "sb.switch_to_window(0).await?;",
            "sb.open_new_window().await?;",
            "sb.highlight(\"h2\").await?;",
            "sb.js_click(\"a#go\").await?;",
            "sb.set_value(\"input#s\", \"100\").await?;",
            "sb.drag_and_drop(\"#a\", \"#b\").await?;",
            "sb.hover_and_click(\"#a\", \"#b\").await?;",
            "sb.assert_link_text(\"Home\").await?;",
            "sb.assert_element_not_visible(\"img\").await?;",
            "sb.click_visible_elements(\"input.c\").await?;",
            "sb.select_option_by_value(\"#s\", \"x\").await?;",
            "sb.select_option_by_index(\"#s\", 2).await?;",
            "sb.post_message(\"hi\").await?;",
            "sb.wait_for_ready_state_complete().await?;",
            "sb.clear_local_storage().await?;",
            "sb.activate_demo_mode().await?;",
        ],
    );
}

#[test]
fn gap1_waits_and_asserts_with_defaults_are_filled_in() {
    let result = in_class(
        "self.wait_for_element(\"#c\")\n\
         self.assert_true(self.is_element_visible(\"img\"))\n\
         self.assert_false(self.is_text_visible(\"gone\"))\n\
         self.assert_elements(\"h1\", \"h2\")\n\
         self.sleep(1)",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "sb.wait_for_element(\"#c\").await?;",
            "let element_visible = sb.is_element_visible(\"img\").await?;",
            "sb.assert_true(element_visible)?;",
            "let text_visible = sb.is_text_visible(\"gone\", \"html\").await?;",
            "sb.assert_false(text_visible)?;",
            "sb.assert_elements(&[\"h1\", \"h2\"]).await?;",
            "sb.sleep(std::time::Duration::from_secs_f64(1.0)).await;",
        ],
    );
}

#[test]
fn gap2_variables_f_strings_and_concatenations_pass_through() {
    let result = in_class(
        "checkbox = \"input#vehicle2\"\n\
         self.click(checkbox)\n\
         base = \"https://example.test\"\n\
         self.open(base + \"/login\")\n\
         self.open(f\"{base}/home\")\n\
         self.click('a[href*=\"%s\"]' % checkbox)\n\
         title = self.get_title()\n\
         self.assert_true(\"login\" in title.lower())",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "let checkbox = \"input#vehicle2\";",
            "sb.click(checkbox).await?;",
            "let base = \"https://example.test\";",
            "sb.open(&format!(\"{}/login\", base)).await?;",
            "sb.open(&format!(\"{}/home\", base)).await?;",
            "sb.click(&format!(\"a[href*=\\\"{}\\\"]\", checkbox)).await?;",
            "let title = sb.title().await?;",
            "title.to_lowercase().contains(\"login\")",
        ],
    );
}

#[test]
fn gap2_an_expression_that_cannot_be_translated_is_a_todo_not_an_error() {
    let result = in_class("self.click(some_module.selector_for(3))");
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
    assert_has(&result, &["TODO(source line 6)"]);
}

#[test]
fn gap3_for_if_try_with_and_assignments_are_translated() {
    let result = in_class(
        "texts = [\"a\", \"b\"]\n\
         for index, text in enumerate(texts):\n\
         \x20   self.select_option_by_text(\"#s\", text)\n\
         \x20   self.assert_text(text, \"#out\")\n\
         if self.is_element_visible(\"#x\"):\n\
         \x20   self.click(\"#x\")\n\
         elif self.is_element_visible(\"#y\"):\n\
         \x20   self.click(\"#y\")\n\
         else:\n\
         \x20   self.click(\"#z\")\n\
         try:\n\
         \x20   self.hover_and_click(\"#a\", \"#b\")\n\
         except Exception:\n\
         \x20   self.hover_and_js_click(\"#a\", \"#b\")\n\
         with self.frame_switch(\"iframe\"):\n\
         \x20   self.click(\"h2\")\n\
         \x20   self.assert_text(\"Hi\", \"h2\")",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "for (index, text) in texts.iter().enumerate() {",
            "sb.select_option_by_text(\"#s\", text).await?;",
            "let element_visible = sb.is_element_visible(\"#x\").await?;",
            "if element_visible {",
            "} else {",
            "let attempt: Result<()> = async {",
            "sb.hover_and_click(\"#a\", \"#b\").await?;",
            "if attempt.is_err() {",
            "sb.hover_and_js_click(\"#a\", \"#b\").await?;",
            "sb.frame_switch(\"iframe\")",
            ".run(async |sb| {",
            "sb.assert_text(\"Hi\", \"h2\").await?;",
        ],
    );
}

#[test]
fn gap3_parameterized_tests_become_rstest_cases_and_set_up_runs_first() {
    let source = "from parameterized import parameterized\n\
                  from seleniumbase import BaseCase\n\n\n\
                  class TodoMVC(BaseCase):\n\
                  \x20   def setUp(self):\n\
                  \x20       super().setUp()\n\
                  \x20       self.open_new_window()\n\n\
                  \x20   def tearDown(self):\n\
                  \x20       self.save_teardown_screenshot()\n\
                  \x20       super().tearDown()\n\n\
                  \x20   @parameterized.expand([[\"jquery\"], [\"react\"]])\n\
                  \x20   def test_todomvc(self, framework):\n\
                  \x20       self.goto(\"https://todomvc.com/\")\n\
                  \x20       self.click('a[href*=\"examples/%s/dist\"]' % framework)\n";
    let result = import_python(source, &ImportOptions::default());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "#[rstest]\n#[case(\"jquery\")]\n#[case(\"react\")]\n#[tokio::test]",
            "async fn imported_python_test(sb: Sb, #[case] framework: &str) -> Result<()> {",
            "sb.open_new_window().await?;\n        sb.goto(\"https://todomvc.com/\").await?;",
            "sb.save_teardown_screenshot().await?;",
        ],
    );
}

#[test]
fn gap3_an_if_whose_condition_cannot_be_translated_does_not_run_its_body() {
    let translated = in_class("if self.headed:\n    self.activate_demo_mode()");
    assert!(
        translated.diagnostics.is_empty(),
        "{:?}",
        translated.diagnostics
    );
    assert_has(&translated, &["if sb.is_headed() {"]);

    let result = in_class("if self.custom_unmapped_flag:\n    self.activate_demo_mode()");
    assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
    assert_has(&result, &["TODO(source line 6)", "if false {"]);
}

#[test]
fn gap4_a_text_assertion_without_a_selector_looks_at_html() {
    let result = in_class("self.assert_text(\"Checkout: Overview\")");
    assert_has(
        &result,
        &["sb.assert_text(\"Checkout: Overview\", \"html\").await?;"],
    );
}

#[test]
fn gap5_with_sb_and_sb_cdp_scripts_become_fixture_tests() {
    let with_sb = import_python(
        "from seleniumbase import SB\n\nwith SB(uc=True, test=True) as sb:\n    sb.open(\"https://example.test\")\n    sb.click(\"#go\")\n",
        &ImportOptions::default(),
    );
    assert!(with_sb.diagnostics.is_empty(), "{:?}", with_sb.diagnostics);
    assert_has(
        &with_sb,
        &[
            "async fn imported_python_test(sb: Sb) -> Result<()> {",
            "sb.click(\"#go\").await?;",
            "// SB(uc=True, test=True)",
        ],
    );

    let cdp = import_python(
        "from seleniumbase import sb_cdp\n\nsb = sb_cdp.Chrome()\nsb.goto(\"https://example.test\")\nsb.type(\"#q\", \"rust\")\nsb.assert_text(\"Results\", \"h1\")\nsb.assert_element(\"img\")\nsb.highlight(\"#q\")\nsb.quit()\n",
        &ImportOptions::default(),
    );
    assert!(cdp.diagnostics.is_empty(), "{:?}", cdp.diagnostics);
    assert_has(
        &cdp,
        &[
            "use seleniumbase_rs::testing::{rstest, sb_cdp, SbCdp};",
            "async fn imported_python_test(sb_cdp: SbCdp) -> Result<()> {",
            "sb_cdp\n        .run(async |page| {",
            "page.goto(\"https://example.test\").await?;",
            "page.locator(\"#q\").type_text(\"rust\").await?;",
            "page.locator(\"h1\").expect().to_contain_text(\"Results\").await?;",
            "page.locator(\"img\").expect().to_be_visible().await?;",
            "page.locator(\"#q\").flash().await?;",
        ],
    );
    assert!(!cdp.rust.contains("quit"), "{}", cdp.rust);
}

#[test]
fn gap5_activate_cdp_mode_in_a_with_sb_block_is_a_pure_cdp_test() {
    let result = import_python(
        "from seleniumbase import SB\n\nwith SB(uc=True) as sb:\n    sb.activate_cdp_mode()\n    sb.goto(\"https://example.test\")\n    sb.click(\"#go\")\n",
        &ImportOptions::default(),
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_has(
        &result,
        &[
            "sb_cdp: SbCdp",
            "page.goto(\"https://example.test\").await?;",
            "page.locator(\"#go\").click().await?;",
        ],
    );
}

#[test]
fn imports_seleniumbase_test() {
    let source = r##"
from seleniumbase import BaseCase

class LoginTests(BaseCase):
def test_login(self):
    self.open("https://example.test/login")
    self.type("#username", "alice")
    self.click("button[type='submit']")
    self.assert_text("Welcome", "main")
"##;
    let result = import_python(source, &ImportOptions::default());
    assert_eq!(result.detected_source, PythonSource::SeleniumBase);
    assert!(result.is_complete());
    assert!(
        result
            .rust
            .contains("sb.open(\"https://example.test/login\")")
    );
    assert!(
        result
            .rust
            .contains("sb.type_text(\"#username\", \"alice\")")
    );
    assert!(
        result
            .rust
            .contains("sb.assert_text(\"Welcome\", \"main\")")
    );
    assert!(result.rust.contains("sb.run(async |sb| {"));
}

#[test]
fn imports_selenium_with_element_variables() {
    let source = r#"
from selenium.webdriver.common.by import By

driver.get("https://example.test/login")
username = driver.find_element(By.ID, "username")
username.send_keys("alice")
driver.find_element(By.CSS_SELECTOR, "button").click()
assert "Dashboard" in driver.title
driver.quit()
"#;
    let result = import_python(source, &ImportOptions::default());
    assert_eq!(result.detected_source, PythonSource::Selenium);
    assert!(result.is_complete());
    assert!(
        result
            .rust
            .contains(r#"sb.add_text("[id=\"username\"]", "alice")"#)
    );
    assert!(result.rust.contains("sb.click(\"button\")"));
    assert!(
        result
            .rust
            .contains("sb.assert_title_contains(\"Dashboard\")")
    );
}

#[test]
fn an_xpath_locator_is_passed_through_unchanged() {
    let source = r#"
from selenium.webdriver.common.by import By
driver.find_element(By.XPATH, "//div[@class='a']/span[2]").click()
driver.find_element(By.XPATH, "//a[text()='Home']").click()
"#;
    let result = import_python(source, &ImportOptions::default());
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    assert!(
        result
            .rust
            .contains(r#"sb.click("//div[@class='a']/span[2]")"#)
    );
    assert!(result.rust.contains(r#"sb.click("//a[text()='Home']")"#));
}

#[test]
fn a_relative_xpath_that_would_be_read_as_css_is_reported() {
    let result = import_python(
        "driver.find_element(By.XPATH, \"div/a\").click()",
        &ImportOptions::default(),
    );
    assert!(!result.is_complete());
}

#[test]
fn preserves_unsupported_python_as_diagnostic() {
    let result = import_python(
        "driver.execute_script(dynamic_script)",
        &ImportOptions::default(),
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert!(result.rust.contains("TODO(source line 1)"));
}

#[test]
fn combines_multiline_calls() {
    let source = "self.type(\n    \"#name\",\n    \"Ada\",\n)";
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    );
    assert!(result.is_complete());
    assert!(result.rust.contains("sb.type_text(\"#name\", \"Ada\")"));
}

#[test]
fn imports_seleniumbase_extra_methods() {
    let source = r##"
self.open("https://example.test")
self.assert_url_contains("example")
self.check_if_unchecked("#agree")
self.double_click("#submit")
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            test_name: "extra".to_owned(),
        },
    );
    assert!(result.is_complete());
    assert!(result.rust.contains("sb.assert_url_contains(\"example\")"));
    assert!(result.rust.contains("sb.check_if_unchecked(\"#agree\")"));
    assert!(result.rust.contains("sb.double_click(\"#submit\")"));
}

#[test]
fn a_sleep_becomes_a_float_literal_that_compiles() {
    let result = import_python(
        "self.sleep(1)\nself.sleep(0.5)\nself.sleep(2.0)",
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    for seconds in ["1.0", "0.5", "2.0"] {
        assert!(
            result.rust.contains(&format!(
                "sb.sleep(std::time::Duration::from_secs_f64({seconds})).await;"
            )),
            "{seconds}: {}",
            result.rust
        );
    }
}

#[test]
fn a_sleep_that_would_panic_at_run_time_is_reported() {
    for bad in ["-1", "nan", "inf"] {
        let result = import_python(
            &format!("self.sleep({bad})"),
            &ImportOptions {
                source: PythonSource::SeleniumBase,
                ..Default::default()
            },
        );
        assert!(!result.is_complete(), "{bad} was accepted");
    }
}

#[test]
fn an_apostrophe_in_a_comment_does_not_swallow_the_next_lines() {
    let source = "# it's the login page\nself.open(\"https://example.test\")  # don't wait\nself.click(\"#go\")";
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    assert!(result.rust.contains("sb.open(\"https://example.test\")"));
    assert!(result.rust.contains("sb.click(\"#go\")"));
}

#[test]
fn a_hash_inside_a_string_is_not_a_comment() {
    let result = import_python(
        "self.click(\"#submit\")",
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    );
    assert!(result.is_complete());
    assert!(result.rust.contains("sb.click(\"#submit\")"));
}

#[test]
fn a_url_that_mentions_seleniumbase_does_not_make_it_a_seleniumbase_script() {
    let source = "driver.get(\"https://seleniumbase.io/demo_page\")";
    assert_eq!(
        detect_source(source, PythonSource::Auto),
        PythonSource::Selenium
    );
    assert_eq!(
        detect_source("from seleniumbase import BaseCase", PythonSource::Auto),
        PythonSource::SeleniumBase
    );
}

#[test]
fn imports_selenium_element_reads() {
    let source = r##"
from selenium.webdriver.common.by import By
header = driver.find_element(By.CSS_SELECTOR, "h1")
_ = header.text
_ = header.get_attribute("data-id")
"##;
    let result = import_python(source, &ImportOptions::default());
    assert!(result.is_complete());
    assert!(result.rust.contains("sb.text(\"h1\")"));
    assert!(result.rust.contains("sb.attribute(\"h1\", \"data-id\")"));
}

/// The Rust the importer writes for the SeleniumBase statements `source`.
fn seleniumbase(source: &str) -> ImportResult {
    import_python(
        source,
        &ImportOptions {
            source: PythonSource::SeleniumBase,
            ..Default::default()
        },
    )
}

#[test]
fn a_text_call_without_a_selector_looks_at_the_body() {
    // Python's `assert_text(text, selector="body")`; the importer used to
    // refuse the one-argument form.
    let result = seleniumbase(
        "self.assert_text(\"Welcome\")\n\
         self.assert_exact_text(\"Hi\")\n\
         self.assert_text_visible(\"Shown\")\n\
         self.assert_text_not_visible(\"Gone\")\n\
         self.deferred_assert_text(\"Terms\")",
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    for line in [
        "sb.assert_text(\"Welcome\", \"html\").await?;",
        "sb.assert_exact_text(\"Hi\", \"html\").await?;",
        "sb.assert_text(\"Shown\", \"html\").await?;",
        "sb.assert_text_not_visible(\"Gone\", \"html\").await?;",
        "sb.deferred_assert_text(\"Terms\", \"html\").await?;",
    ] {
        assert!(result.rust.contains(line), "{line}\n{}", result.rust);
    }
}

#[test]
fn keyword_arguments_are_matched_with_python_parameters() {
    let result = seleniumbase(
        "self.assert_text(\"Welcome\", selector=\"h1\")\n\
         self.assert_exact_text(selector=\"h2\", text=\"Hi\")\n\
         self.wait_for_text(\"Done\", \"#status\", timeout=3)\n\
         self.type(selector=\"#user\", text=\"alice\")",
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    for line in [
        "sb.assert_text(\"Welcome\", \"h1\").await?;",
        "sb.assert_exact_text(\"Hi\", \"h2\").await?;",
        "sb.wait_for_text(\"Done\", \"#status\", std::time::Duration::from_secs(3)).await?;",
        "sb.type_text(\"#user\", \"alice\").await?;",
    ] {
        assert!(result.rust.contains(line), "{line}\n{}", result.rust);
    }
}

#[test]
fn the_waits_and_deferred_checks_are_imported() {
    let result = seleniumbase(
        "self.wait_for_text(\"Ready\", \"#s\")\n\
         self.wait_for_text_visible(\"Ready\")\n\
         self.wait_for_exact_text(\"Ready\", \"#s\", timeout=4)\n\
         self.wait_for_element_visible(\"#w\", timeout=7)\n\
         self.wait_for_element_present(\"#p\")\n\
         self.deferred_assert_element(\"#h\")\n\
         self.deferred_assert_exact_text(\"Ok\", \"#r\")\n\
         self.process_deferred_asserts()\n\
         self.enter_mfa_code(\"#otp\", \"JBSWY3DPEHPK3PXP\")",
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    for line in [
        "sb.wait_for_text(\"Ready\", \"#s\", std::time::Duration::from_secs(10)).await?;",
        "sb.wait_for_text(\"Ready\", \"html\", std::time::Duration::from_secs(10)).await?;",
        "sb.wait_for_exact_text(\"Ready\", \"#s\", std::time::Duration::from_secs(4)).await?;",
        "sb.wait_for_element_visible(\"#w\", std::time::Duration::from_secs(7)).await?;",
        "sb.wait_for_element_present(\"#p\", std::time::Duration::from_secs(10)).await?;",
        "sb.deferred_assert_element(\"#h\").await?;",
        "sb.deferred_assert_exact_text(\"Ok\", \"#r\").await?;",
        "sb.process_deferred_asserts().await?;",
        "sb.enter_mfa_code(\"#otp\", \"JBSWY3DPEHPK3PXP\").await?;",
    ] {
        assert!(result.rust.contains(line), "{line}\n{}", result.rust);
    }
}

#[test]
fn send_keys_adds_to_the_field_and_type_replaces_it() {
    // Python's `send_keys` is `add_text`; the importer used to clear the
    // field first.
    let result = seleniumbase(
        "self.send_keys(\"#a\", \"x\")\n\
         self.add_text(\"#a\", \"y\")\n\
         self.type(\"#a\", \"z\")\n\
         self.update_text(\"#a\", \"w\")",
    );
    assert!(result.is_complete(), "{:?}", result.diagnostics);
    assert!(result.rust.contains("sb.add_text(\"#a\", \"x\").await?;"));
    assert!(result.rust.contains("sb.add_text(\"#a\", \"y\").await?;"));
    assert!(result.rust.contains("sb.type_text(\"#a\", \"z\").await?;"));
    assert!(result.rust.contains("sb.type_text(\"#a\", \"w\").await?;"));

    let selenium = import_python(
        "el = driver.find_element(By.ID, \"a\")\nel.send_keys(\"x\")",
        &ImportOptions {
            source: PythonSource::Selenium,
            ..Default::default()
        },
    );
    assert!(selenium.is_complete(), "{:?}", selenium.diagnostics);
    assert!(selenium.rust.contains("sb.add_text("), "{}", selenium.rust);
}

#[test]
fn arguments_rust_cannot_carry_over_are_errors_not_silently_dropped() {
    for source in [
        "self.assert_text(\"x\", timeout=5)",
        "self.assert_text(\"x\", \"#a\", by=\"xpath\")",
        "self.assert_text(text)",
        "self.assert_text(\"x\", \"#a\", \"css selector\", 5, 6)",
        "self.assert_text(\"x\", flavour=\"y\")",
        "self.assert_text(\"x\", text=\"y\")",
        "self.enter_mfa_code(\"#otp\", totp_key=None)",
        "self.wait_for_text(\"x\", timeout=soon)",
        "self.deferred_assert_text(\"x\", fs=True)",
    ] {
        let result = seleniumbase(source);
        assert!(!result.is_complete(), "{source}\n{}", result.rust);
        assert!(result.rust.contains("TODO"), "{source}\n{}", result.rust);
    }
}

fn golden_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/import_python")
}

/// Python's `self.locator(selector, by, timeout)` waits for the element and hands it
/// back (`BaseCase.locator` of SeleniumBase calls `wait_for_element_present`); here
/// that is `find_element`, since `BaseCase` has no `locator` (the name is the lazy
/// `Page::locator` of the pure CDP engine). Its parity row is `composed`, which the
/// generated table leaves out, so the hand-written table maps it.
#[test]
fn locator_is_converted_to_find_element() {
    use super::{ImportOptions, PythonSource, import_python};
    let source = "from seleniumbase import BaseCase\n\n\nclass T(BaseCase):\n    \
                  def test_locator(self):\n        self.open(\"https://example.com\")\n        \
                  self.locator(\"#a\")\n        self.locator(\"p:contains('x')\", timeout=5)\n";

    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "locator".to_owned(),
        },
    );

    let errors: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == ImportSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{}", result.rust);
    assert!(
        result.rust.contains("sb.find_element(\"#a\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.find_element(\"p:contains('x')\").await?;"),
        "{}",
        result.rust
    );
    assert!(!result.rust.contains("sb.locator("), "{}", result.rust);
    syn::parse_file(&result.rust).expect("syn::parse_file should succeed");
}

/// `tests/golden/import_python`: the Python examples and what the importer
/// writes for each.
///
/// The converter's output for every Python file of the golden folder is the
/// `.rs.golden` file beside it, and none has an error. The goldens are
/// compiled against the API by the `cfg(doctest)` item of `python_importer`.
/// `SB_UPDATE_GOLDENS=1` writes them again.
#[test]
fn the_goldens_are_what_the_converter_writes() {
    use super::{ImportOptions, PythonSource, import_python};
    let mut sources: Vec<std::path::PathBuf> = std::fs::read_dir(golden_dir())
        .expect("read directory")
        .map(|entry| entry.expect("entry should succeed").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "py"))
        .collect();
    sources.sort();
    assert!(
        sources.len() >= 28,
        "the golden folder holds {} Python files",
        sources.len()
    );
    let update = std::env::var_os("SB_UPDATE_GOLDENS").is_some();
    let mut problems = Vec::new();
    for path in sources {
        let stem = path
            .file_stem()
            .expect("path should have file stem")
            .to_string_lossy()
            .into_owned();
        let source = std::fs::read_to_string(&path).expect("read file to string");
        let result = import_python(
            &source,
            &ImportOptions {
                source: PythonSource::Auto,
                test_name: stem.clone(),
            },
        );
        if result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == ImportSeverity::Error)
        {
            problems.push(format!("{stem}: {:?}", result.diagnostics));
        }
        syn::parse_file(&result.rust).unwrap_or_else(|error| panic!("{stem}: {error}"));
        let golden = path.with_extension("rs.golden");
        if update {
            std::fs::write(&golden, &result.rust).expect("write test file");
        } else if std::fs::read_to_string(&golden).ok().as_deref() != Some(result.rust.as_str()) {
            problems.push(format!(
                "{stem}: {} is not what the converter writes",
                golden.display()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The upstream examples `parity/examples.toml` is about, relative to its
/// `examples/` folder.
const UPSTREAM_EXAMPLES: &[&str] = &[
    "my_first_test.py",
    "test_demo_site.py",
    "iframe_tests.py",
    "test_window_switching.py",
    "test_coffee_cart.py",
    "test_assert_elements.py",
    "test_checkboxes.py",
    "test_select_options.py",
    "test_shadow_dom.py",
    "shadow_root_test.py",
    "test_double_click.py",
    "test_drag_and_drop.py",
    "test_url_asserts.py",
    "test_deferred_asserts.py",
    "handle_alert_test.py",
    "test_tinymce.py",
    "test_todomvc.py",
    "xpath_test.py",
    "test_simple_login.py",
    "test_contains_selector.py",
    "test_cycle_elements.py",
    "test_highlight_elements.py",
    "cdp_mode/raw_demo_site.py",
    "cdp_mode/raw_cdp_tabs.py",
    "cdp_mode/raw_cdp_xpath.py",
    "cdp_mode/raw_basic_cdp.py",
    "cdp_mode/raw_drag_and_drop.py",
    "cdp_mode/raw_cdp_swag.py",
];

/// Converts the upstream examples and prints the warnings and errors of each;
/// with `SBRS_CONVERT_OUT` set it also writes the Rust files there. It does
/// nothing unless `SBRS_UPSTREAM_EXAMPLES` names the upstream `examples/`
/// folder (`cargo test ... upstream_examples -- --nocapture`).
#[test]
fn the_upstream_examples_convert_when_they_are_at_hand() {
    use super::{ImportOptions, PythonSource, import_python};
    let Some(root) = std::env::var_os("SBRS_UPSTREAM_EXAMPLES") else {
        return;
    };
    let out = std::env::var_os("SBRS_CONVERT_OUT").map(std::path::PathBuf::from);
    for name in UPSTREAM_EXAMPLES {
        // The upstream folder has `cdp_mode/` below it; the golden folder is flat.
        let flat = std::path::Path::new(&root).join(
            std::path::Path::new(name)
                .file_name()
                .expect("path should have file name"),
        );
        let nested = std::path::Path::new(&root).join(name);
        let path = if nested.exists() { nested } else { flat };
        let source = std::fs::read_to_string(&path).expect("read file to string");
        let stem = std::path::Path::new(name)
            .file_stem()
            .expect("path should have file stem")
            .to_string_lossy();
        let result = import_python(
            &source,
            &ImportOptions {
                source: PythonSource::Auto,
                test_name: stem.to_string(),
            },
        );
        let count = |severity| {
            result
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity == severity)
                .count()
        };
        println!(
            "{name}: {} warning(s), {} error(s)",
            count(ImportSeverity::Warning),
            count(ImportSeverity::Error)
        );
        for diagnostic in &result.diagnostics {
            println!("    line {}: {}", diagnostic.line, diagnostic.message);
        }
        if let Some(out) = &out {
            std::fs::create_dir_all(out).expect("create directory");
            std::fs::write(out.join(format!("{stem}.rs")), &result.rust).expect("write test file");
        }
    }
}

#[test]
fn python_pattern_matching_translates_to_idiomatic_rust_match() {
    use super::{ImportOptions, ImportSeverity, PythonSource, import_python};
    let source = r#"
from seleniumbase import BaseCase

class TestMatch(BaseCase):
    def test_matching(self):
        status = "ok"
        match status:
            case "ok":
                self.open("https://example.com/ok")
            case "error" | "failed":
                self.open("https://example.com/err")
            case other if len(other) > 5:
                self.open("https://example.com/long")
            case _:
                self.open("https://example.com/fallback")
"#;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_matching".to_owned(),
        },
    );
    let errors: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.severity == ImportSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{}", result.rust);
    assert!(
        result.rust.contains("match status.as_str() {"),
        "{}",
        result.rust
    );
    assert!(result.rust.contains("\"ok\" => {"), "{}", result.rust);
    assert!(
        result.rust.contains("\"error\" | \"failed\" => {"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("other if other.len() > 5 => {"),
        "{}",
        result.rust
    );
    assert!(result.rust.contains("_ => {"), "{}", result.rust);
}

#[test]
fn negative_indexing_translates_to_rev_or_last() {
    use super::{ImportOptions, PythonSource, import_python};
    let source = r#"
from seleniumbase import BaseCase

class TestIndexing(BaseCase):
    def test_negative_indexing(self):
        items = [1, 2, 3]
        a = items[-1]
        b = items[-2]
"#;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_negative_indexing".to_owned(),
        },
    );
    assert!(
        result.rust.contains(".last().cloned().unwrap_or_default()"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains(".iter().rev().nth(1).cloned().unwrap_or_default()"),
        "{}",
        result.rust
    );
}

#[test]
fn colorama_styling_is_stripped_cleanly() {
    use super::{ImportOptions, PythonSource, import_python};
    let source = r#"
from colorama import Fore, Style
from seleniumbase import BaseCase

class TestColorama(BaseCase):
    def test_colorama(self):
        print(Fore.GREEN + "Test passed!" + Style.RESET_ALL)
        print(f"{Fore.RED}Test failed!{Style.RESET_ALL}")
"#;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_colorama".to_owned(),
        },
    );
    assert!(
        result.rust.contains("println!(\"{}\", \"Test passed!\");"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("println!(\"Test failed!\");"),
        "{}",
        result.rust
    );
}

#[test]
fn playwright_with_context_manager_unwraps_cleanly() {
    use super::{ImportOptions, PythonSource, import_python};
    let source = r##"
from playwright.sync_api import sync_playwright

def test_playwright():
    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True)
        page = browser.new_page()
        page.goto("https://example.com")
        page.click("#submit")
        browser.close()
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_playwright".to_owned(),
        },
    );
    assert!(
        result.rust.contains("sb_cdp\n        .run(async |page| {")
            || result.rust.contains("sb_cdp.run(async |page| {"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("page.goto(\"https://example.com\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("page.locator(\"#submit\").click().await?;"),
        "{}",
        result.rust
    );
    assert!(!result.rust.contains("browser.close()"), "{}", result.rust);
    assert!(
        !result.rust.contains("p.chromium.launch"),
        "{}",
        result.rust
    );
}

#[test]
fn expanded_method_mappings_convert_correctly() {
    use super::{ImportOptions, ImportSeverity, PythonSource, import_python};
    let source = r##"
from seleniumbase import BaseCase

class TestMethods(BaseCase):
    def test_all_expanded_methods(self):
        self.is_element_present("#elem")
        self.is_element_visible("#elem")
        self.uc_gui_click_captcha()
        self.uc_gui_handle_captcha("#captcha")
        self.uc_gui_press_keys("abc")
        self.gui_click_element("#elem")
        self.remove_elements(".ad")
        self.scroll_down(300)
        self.scroll_up(200)
        self.scroll_by_y(150)
        self.save_screenshot_to_logs()
        self.get_endpoint_url()
        self.get_current_url()
        self.post_message("hello")
        self.switch_to_default_driver()
        self.reconnect(2)
        self.set_messenger_theme("dark")
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_all_expanded_methods".to_owned(),
        },
    );
    let errors: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.severity == ImportSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{}", result.rust);
    assert!(
        result
            .rust
            .contains("sb.is_element_present(\"#elem\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.is_element_visible(\"#elem\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.uc_gui_click_captcha().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.uc_gui_handle_captcha(\"#captcha\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.uc_gui_press_keys(&[\"abc\"])?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.gui_click_element(\"#elem\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.remove_elements(\".ad\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.scroll_down().amount(300.0).await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.scroll_up().amount(200.0).await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.scroll_by_y(150).await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.save_screenshot_to_logs().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.devtools_endpoint().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.current_url().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.post_message(\"hello\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("sb.switch_to_default_driver().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("sb.reconnect().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains(
            "sb.set_messenger_theme(seleniumbase_rs::sb_cdp::MessengerTheme::Ice).await?;"
        ),
        "{}",
        result.rust
    );
}

#[test]
fn expanded_method_mappings_cdp_mode() {
    use super::{ImportOptions, ImportSeverity, PythonSource, import_python};
    let source = r##"
from seleniumbase import SB

with SB(uc=True) as sb:
    sb.activate_cdp_mode("https://example.com")
    present = sb.is_element_present("#elem")
    visible = sb.is_element_visible("#elem")
    sb.uc_gui_click_captcha()
    sb.uc_gui_handle_captcha()
    sb.uc_gui_press_keys("abc")
    sb.gui_click_element("#elem")
    sb.remove_elements(".ad")
    sb.scroll_down(300)
    sb.scroll_up(200)
    sb.scroll_by_y(150)
    sb.save_screenshot_to_logs()
    ep = sb.get_endpoint_url()
    curr = sb.get_current_url()
    sb.post_message("hello")
    sb.reconnect()
    sb.set_messenger_theme("dark")
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_cdp_methods".to_owned(),
        },
    );
    let errors: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.severity == ImportSeverity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{}", result.rust);
    assert!(
        result
            .rust
            .contains("page.locator(\"#elem\").count().await"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("page.locator(\"#elem\").is_visible().await"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("page.solve_captcha().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("page.keyboard().type_text(\"abc\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("page.human_click(\"#elem\").await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("document.querySelectorAll"),
        "{}",
        result.rust
    );
    assert!(result.rust.contains("\".ad\""), "{}", result.rust);
    assert!(
        result.rust.contains("page.scroll(Scroll::By("),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("page.screenshot().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("page.url().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result.rust.contains("page.reload().await?;"),
        "{}",
        result.rust
    );
    assert!(
        result
            .rust
            .contains("page.set_messenger_theme(MessengerTheme::Ice).await?;"),
        "{}",
        result.rust
    );
}

#[test]
fn cdp_press_keys_maps_named_keys_and_falls_back_to_type_text() {
    let source = r##"
from seleniumbase import SB

with SB(uc=True) as sb:
    sb.activate_cdp_mode("https://example.com")
    sb.uc_gui_press_keys("Enter")
    sb.uc_gui_press_key("Return")
    sb.uc_gui_press_key("\n")
    sb.uc_gui_press_key("\t")
    sb.uc_gui_press_key("esc")
    sb.uc_gui_press_key("arrow_down")
    sb.uc_gui_press_key(" ")
    sb.uc_gui_press_key(" space ")
    sb.uc_gui_press_key("F5")
    sb.uc_gui_press_key("ctrl")
    sb.uc_gui_press_key("cmd")
    sb.uc_gui_press_keys("hello world")
    sb.uc_gui_press_keys("")
    sb.uc_gui_press_keys("   ")
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_cdp_keys".to_owned(),
        },
    );
    assert!(
        result.diagnostics.is_empty(),
        "{:?}\n{}",
        result.diagnostics,
        result.rust
    );
    assert!(
        result.rust.contains("use seleniumbase_rs::sb_cdp::Key;"),
        "{}",
        result.rust
    );
    for expected in [
        "page.keyboard().press(Key::Enter).await?;",
        "page.keyboard().press(Key::Tab).await?;",
        "page.keyboard().press(Key::Escape).await?;",
        "page.keyboard().press(Key::ArrowDown).await?;",
        "page.keyboard().press(Key::Space).await?;",
        "page.keyboard().press(Key::F5).await?;",
        "page.keyboard().press(Key::Control).await?;",
        "page.keyboard().press(Key::Meta).await?;",
        "page.keyboard().type_text(\"hello world\").await?;",
        "page.keyboard().type_text(\"\").await?;",
        "page.keyboard().type_text(\"   \").await?;",
    ] {
        assert!(
            result.rust.lines().any(|line| line.trim() == expected),
            "missing `{expected}` in:\n{}",
            result.rust
        );
    }
    syn::parse_file(&result.rust).unwrap_or_else(|err| panic!("{err}\n{}", result.rust));

    // Free text alone must not emit an unused `Key` import.
    let plain_source = r##"
from seleniumbase import SB

with SB(uc=True) as sb:
    sb.activate_cdp_mode("https://example.com")
    sb.uc_gui_press_keys("plain text")
"##;
    let plain = import_python(
        plain_source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_cdp_plain_text".to_owned(),
        },
    );
    assert!(
        plain.diagnostics.is_empty(),
        "{:?}\n{}",
        plain.diagnostics,
        plain.rust
    );
    assert!(
        plain
            .rust
            .contains("page.keyboard().type_text(\"plain text\").await?;"),
        "{}",
        plain.rust
    );
    assert!(
        !plain.rust.contains("use seleniumbase_rs::sb_cdp::"),
        "unexpected sb_cdp import in:\n{}",
        plain.rust
    );
    syn::parse_file(&plain.rust).unwrap_or_else(|err| panic!("{err}\n{}", plain.rust));
}

#[test]
fn cdp_messenger_theme_maps_known_literals_and_falls_back_to_parse() {
    let source = r##"
from seleniumbase import SB

with SB(uc=True) as sb:
    sb.activate_cdp_mode("https://example.com")
    sb.set_messenger_theme("flat")
    sb.set_messenger_theme("future")
    sb.set_messenger_theme("default")
    sb.set_messenger_theme()
    sb.set_messenger_theme("block")
    sb.set_messenger_theme("air")
    sb.set_messenger_theme("ice")
    sb.set_messenger_theme("dark")
    sb.set_messenger_theme("custom")
    theme_name = "air"
    sb.set_messenger_theme(theme_name)
    sb.internalize_links()
"##;
    let result = import_python(
        source,
        &ImportOptions {
            source: PythonSource::Auto,
            test_name: "test_cdp_themes".to_owned(),
        },
    );
    assert!(
        result.diagnostics.is_empty(),
        "{:?}\n{}",
        result.diagnostics,
        result.rust
    );
    assert!(
        result
            .rust
            .contains("use seleniumbase_rs::sb_cdp::MessengerTheme;"),
        "{}",
        result.rust
    );
    for expected in [
        "page.set_messenger_theme(MessengerTheme::Flat).await?;",
        "page.set_messenger_theme(MessengerTheme::Future).await?;",
        "page.set_messenger_theme(MessengerTheme::Block).await?;",
        "page.set_messenger_theme(MessengerTheme::Air).await?;",
        "page.set_messenger_theme(MessengerTheme::Ice).await?;",
        "page.set_messenger_theme(\"custom\".parse::<MessengerTheme>()?).await?;",
        "page.set_messenger_theme(theme_name.parse::<MessengerTheme>()?).await?;",
        "page.evaluate(\"document.querySelectorAll('a[target=\\\"_blank\\\"]').forEach(a => a.removeAttribute('target'))\").await?;",
    ] {
        assert!(
            result.rust.lines().any(|line| line.trim() == expected),
            "missing `{expected}` in:\n{}",
            result.rust
        );
    }
    syn::parse_file(&result.rust).unwrap_or_else(|err| panic!("{err}\n{}", result.rust));
}

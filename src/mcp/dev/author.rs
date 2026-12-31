//! `python_to_rust` and `scaffold`: Rust test code for a model to write.
//!
//! Both only compute text. `python_to_rust` is the importer of
//! `sbrs import-python`; `scaffold` renders the files `sbrs mkfile` and
//! `sbrs mkdir` create, from the same templates and through the same name
//! checks, and leaves writing them to the caller.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::NoBrowser;
use crate::cli::plugin_scaffold::{PluginScaffoldOptions, render_plugin_files};
use crate::cli::scaffold::{GeneratedFile, ScaffoldError};
use crate::cli::scripts::sb_mkdir::Suite;
use crate::cli::scripts::sb_mkfile::TestFile;
use crate::error::SeleniumBaseError;
use crate::mcp::devtools::is_test_name;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, ToolDef};
use crate::utilities::python_importer::{
    ImportOptions, ImportSeverity, PythonSource, import_python,
};

/// The most Python source one call converts.
const MAX_CODE_BYTES: usize = 256 * 1024;

/// The tools of this file.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![
        python_to_rust_tool(),
        scaffold_tool(),
        scaffold_plugin_tool(),
    ]
}

fn python_to_rust_tool() -> ToolDef<NoBrowser> {
    ToolDef::new(
        "python_to_rust",
        "Python To Rust",
        "Convert a Python SeleniumBase or Selenium test to a Rust test for this library, as \
         `sbrs import-python` does. The Python is read, never run. Statements it cannot \
         translate stay as `// TODO` comments in the Rust, and each one is also a \
         diagnostic with its line number; review them before using the test. The result \
         says which API family it detected.",
        Effect::Inspect,
        Schema::new()
            .required(
                "code",
                Prop::string("The Python source of the test, at most 256 KiB"),
            )
            .optional(
                "source",
                Prop::choice(
                    &["auto", "seleniumbase", "selenium"],
                    "Which Python API the code uses; auto looks at its imports and calls",
                )
                .default("auto"),
            )
            .optional(
                "test_name",
                Prop::string("Name of the Rust test function").default("imported_python_test"),
            ),
        python_to_rust,
    )
}

fn scaffold_tool() -> ToolDef<NoBrowser> {
    ToolDef::new(
        "scaffold",
        "Scaffold",
        "Show the files `sbrs mkfile` (kind test: one browser-test file) or `sbrs mkdir` \
         (kind suite: a folder with main.rs, helpers.rs, a README and example tests) would \
         create, as text with each file's path and content. Writes nothing: create the \
         files yourself. The names follow the same rules as the commands.",
        Effect::Inspect,
        Schema::new()
            .required(
                "kind",
                Prop::choice(
                    &["test", "suite"],
                    "A single test file, or a folder holding a test suite",
                ),
            )
            .required(
                "name",
                Prop::string(
                    "Relative name: `login` or `tests/login.rs` for a test, `tests/ui` for \
                     a suite; letters, digits, _, - and . only",
                ),
            )
            .optional(
                "url",
                Prop::string("kind test: the page the test opens (an http, https or file URL)"),
            )
            .optional(
                "basic",
                Prop::boolean(
                    "Leave out the example assertions (test) or the example tests (suite)",
                )
                .default(false),
            ),
        scaffold,
    )
}

fn scaffold_plugin_tool() -> ToolDef<NoBrowser> {
    ToolDef::new(
        "scaffold_plugin",
        "Scaffold Plugin",
        "Show the files `sbrs-dev plugin new` would create to scaffold a new seleniumbase-rs \
         plugin crate, as text with each file's path and content, plus quick-start \
         instructions. Writes nothing: create the files yourself.",
        Effect::Inspect,
        Schema::new()
            .required(
                "name",
                Prop::string("Name of the plugin crate to scaffold (e.g. `my-plugin`)"),
            )
            .optional(
                "template",
                Prop::choice(&["library", "cli"], "Template style: `library` or `cli`")
                    .default("library"),
            )
            .optional(
                "backend",
                Prop::string("Backend foundation (e.g. `cdp`, `webdriver`)"),
            )
            .optional(
                "focus",
                Prop::string("Architectural focus (e.g. `general`, `cli`, `scraping`)")
                    .default("general"),
            )
            .optional(
                "integrations",
                Prop::string("Target integrations (e.g. `mcp`, `ci`)"),
            )
            .optional(
                "headless",
                Prop::boolean("Enable headless mode by default in the plugin scaffold")
                    .default(false),
            )
            .optional(
                "dev_env",
                Prop::choice(
                    &["cargo", "mise", "docker", "gitlab-ci", "github-actions"],
                    "Development environment configuration",
                )
                .default("cargo"),
            )
            .optional(
                "ai_agent",
                Prop::choice(
                    &[
                        "none",
                        "cursor",
                        "claude-code",
                        "gemini",
                        "antigravity",
                        "codex",
                    ],
                    "AI agent rule file to generate",
                )
                .default("none"),
            )
            .optional(
                "ide",
                Prop::choice(
                    &["cursor", "vscode", "zed", "clion", "neovim", "helix"],
                    "Primary IDE for quick start instructions",
                )
                .default("cursor"),
            )
            .optional(
                "target_env",
                Prop::string("Target execution environment (e.g. `local`, `docker`, `cloud`)")
                    .default("local"),
            )
            .optional(
                "out_dir",
                Prop::string("Destination directory path (defaults to plugin name)"),
            ),
        scaffold_plugin,
    )
}

async fn python_to_rust(_ctx: Ctx<NoBrowser>, args: Args) -> Result<Output, ToolError> {
    let code = args.str("code")?;
    if code.len() > MAX_CODE_BYTES {
        return Err(ToolError::invalid(
            "code",
            format!("larger than {MAX_CODE_BYTES} bytes; convert it in parts"),
        ));
    }
    let source = match args.choice("source", &["auto", "seleniumbase", "selenium"], "auto")? {
        "seleniumbase" => PythonSource::SeleniumBase,
        "selenium" => PythonSource::Selenium,
        _ => PythonSource::Auto,
    };
    let test_name = args.str_or("test_name", "imported_python_test")?;
    if !is_test_name(test_name) {
        return Err(ToolError::invalid(
            "test_name",
            "use letters, digits and _ only, starting with a letter, at most 64 characters",
        ));
    }
    let options = ImportOptions {
        source,
        test_name: test_name.to_owned(),
    };
    let code = code.to_owned();
    // The importer is plain synchronous code; a panic in it must not take the
    // server down, so it runs where a panic comes back as a `JoinError`.
    let result = tokio::task::spawn_blocking(move || import_python(&code, &options))
        .await
        .map_err(|error| {
            ToolError::Failed(
                SeleniumBaseError::python_migration(format!(
                    "the importer stopped on this input: {error:#}"
                ))
                .with_source(error),
            )
        })?;
    let family = match result.detected_source {
        PythonSource::SeleniumBase => "seleniumbase",
        PythonSource::Selenium => "selenium",
        PythonSource::Auto => "auto",
    };
    let mut text = format!(
        "Detected API: {family}. {}\n",
        if result.is_complete() {
            "The conversion is complete: no statement was refused."
        } else {
            "The conversion has errors: some statements could not be read."
        }
    );
    if result.diagnostics.is_empty() {
        text.push_str("Diagnostics: none.\n");
    } else {
        let _ = writeln!(text, "Diagnostics ({}):", result.diagnostics.len());
        for diagnostic in &result.diagnostics {
            let severity = match diagnostic.severity {
                ImportSeverity::Error => "error",
                ImportSeverity::Warning => "warning",
            };
            let _ = writeln!(
                text,
                "- line {}, {severity}: {}",
                diagnostic.line, diagnostic.message
            );
        }
    }
    let _ = write!(text, "\n=== Rust test {test_name} ===\n{}", result.rust);
    if !result.rust.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(
        "\nA static conversion: the Python was read, not run. Every `// TODO` comment is a \
         statement to port by hand; parity_lookup and find_api find the Rust methods.\n",
    );
    Ok(text.into())
}

async fn scaffold(_ctx: Ctx<NoBrowser>, args: Args) -> Result<Output, ToolError> {
    let kind = args.choice("kind", &["test", "suite"], "test")?;
    let name = args.str("name")?;
    let url = nonempty(&args, "url")?;
    let basic = args.bool_or("basic", /* default = */ false)?;
    let bad = |error: ScaffoldError| {
        let argument = match error {
            ScaffoldError::InvalidValue { .. } => "url",
            _ => "name",
        };
        ToolError::invalid(argument, error.to_string())
    };

    let (files, next) = if kind == "suite" {
        if url.is_some() {
            return Err(ToolError::invalid(
                "url",
                "only a test (kind test) takes a URL",
            ));
        }
        let suite = Suite::try_new(name).map_err(bad)?.basic(basic);
        let next = format!(
            "Run it with `cargo test --test {}` (a folder directly inside tests/ is one test \
             target; the README says how to register it elsewhere). It needs Chrome and a \
             matching chromedriver: `sbrs doctor` checks both.",
            suite.target()
        );
        (suite.files(), next)
    } else {
        let mut file = TestFile::try_new(name).map_err(bad)?.basic(basic);
        if let Some(url) = url {
            file = file.url(url).map_err(bad)?;
        }
        let stem = file
            .name()
            .to_string()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".rs")
            .to_owned();
        let next = format!(
            "Run it with `cargo test --test {stem}` when the file is in your crate's tests/ \
             folder. It needs Chrome and a matching chromedriver: `sbrs doctor` checks both."
        );
        (
            vec![GeneratedFile::new(file.name().clone(), file.render())],
            next,
        )
    };

    let mut text = format!(
        "Scaffold for kind {kind}, name {name}. Nothing was written; create these {} file(s) \
         yourself.\n",
        files.len()
    );
    for file in &files {
        let (path, content) = (file.name(), file.contents());
        let _ = write!(text, "\n=== {path} ===\n{content}");
        if !content.ends_with('\n') {
            text.push('\n');
        }
    }
    let _ = write!(text, "\n{next}\n");
    Ok(text.into())
}

async fn scaffold_plugin(_ctx: Ctx<NoBrowser>, args: Args) -> Result<Output, ToolError> {
    let name = args.str("name")?;
    let template = args.choice("template", &["library", "cli"], "library")?;
    let backend = nonempty(&args, "backend")?.map(ToOwned::to_owned);
    let focus = args.str_or("focus", "general")?;
    let integrations = nonempty(&args, "integrations")?.map(ToOwned::to_owned);
    let headless = args.bool_or("headless", /* default = */ false)?;
    let dev_env = args.choice(
        "dev_env",
        &["cargo", "mise", "docker", "gitlab-ci", "github-actions"],
        "cargo",
    )?;
    let ai_agent = args.choice(
        "ai_agent",
        &[
            "none",
            "cursor",
            "claude-code",
            "gemini",
            "antigravity",
            "codex",
        ],
        "none",
    )?;
    let ide = args.choice(
        "ide",
        &["cursor", "vscode", "zed", "clion", "neovim", "helix"],
        "cursor",
    )?;
    let target_env = args.str_or("target_env", "local")?;
    let out_dir = nonempty(&args, "out_dir")?.map(PathBuf::from);

    let opts = PluginScaffoldOptions {
        name: name.to_owned(),
        template: template.to_owned(),
        backend,
        focus: focus.to_owned(),
        integrations,
        headless,
        dev_env: dev_env.to_owned(),
        ai_agent: ai_agent.to_owned(),
        ide: ide.to_owned(),
        target_env: target_env.to_owned(),
        out_dir,
    };

    let (files, instructions) = render_plugin_files(&opts)
        .map_err(|error| ToolError::invalid("name", format!("{error:#}")))?;

    let mut text = format!(
        "Scaffold for plugin {name}. Nothing was written; create these {} file(s) yourself.\n",
        files.len()
    );
    for (path, content) in &files {
        let _ = write!(text, "\n=== {} ===\n{content}", path.display());
        if !content.ends_with('\n') {
            text.push('\n');
        }
    }
    let _ = write!(text, "\n{instructions}\n");
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::mcp::Settings;

    fn host() -> crate::mcp::Host<NoBrowser> {
        super::super::host(Settings::new("out"))
    }

    async fn call(tool: &str, arguments: Value) -> Result<Output, ToolError> {
        host()
            .call(
                tool,
                arguments
                    .as_object()
                    .cloned()
                    .expect("expected cloned option value"),
            )
            .await
    }

    #[tokio::test]
    async fn a_seleniumbase_test_becomes_a_rust_test_and_says_what_it_detected() {
        let python = "from seleniumbase import BaseCase\n\
                      class T(BaseCase):\n    def test_x(self):\n        \
                      self.open('https://example.com')\n        \
                      self.assert_text('Example Domain', 'h1')\n";

        let answer = call(
            "python_to_rust",
            json!({ "code": python, "test_name": "example" }),
        )
        .await
        .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(
            text.starts_with("Detected API: seleniumbase. The conversion is complete"),
            "{text}"
        );
        assert!(text.contains("Diagnostics: none."), "{text}");
        assert!(text.contains("=== Rust test example ==="), "{text}");
        assert!(text.contains("async fn example"), "{text}");
        assert!(text.contains("sb.open(\"https://example.com\")"), "{text}");
        assert!(text.contains("the Python was read, not run"), "{text}");
    }

    #[tokio::test]
    async fn what_the_importer_cannot_read_comes_back_as_diagnostics_with_lines() {
        let python = "from seleniumbase import BaseCase\n\
                      class T(BaseCase):\n    def test_x(self):\n        \
                      self.open('https://example.com')\n        \
                      self.some_helper_nobody_has()\n";

        let answer = call("python_to_rust", json!({ "code": python }))
            .await
            .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(text.contains("Diagnostics (1):"), "{text}");
        assert!(
            text.contains("- line 5, warning: SeleniumBase method 'some_helper_nobody_has'"),
            "{text}"
        );
        assert!(text.contains("// TODO(source line 5)"), "{text}");
    }

    #[tokio::test]
    async fn the_selenium_family_can_be_chosen() {
        let python = "from selenium import webdriver\ndriver = webdriver.Chrome()\n\
                      driver.get('https://example.com')\n";

        let answer = call(
            "python_to_rust",
            json!({ "code": python, "source": "selenium" }),
        )
        .await
        .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(text.starts_with("Detected API: selenium. "), "{text}");
        assert!(text.contains("https://example.com"), "{text}");
    }

    #[tokio::test]
    async fn bad_arguments_of_python_to_rust_name_the_argument() {
        for (arguments, name) in [
            (
                json!({ "code": "x", "test_name": "not a name" }),
                "test_name",
            ),
            (json!({ "code": "x", "test_name": "1abc" }), "test_name"),
            (json!({ "code": "x", "source": "ruby" }), "source"),
            (json!({ "code": "x".repeat(MAX_CODE_BYTES + 1) }), "code"),
            (json!({}), "code"),
        ] {
            let error = call("python_to_rust", arguments)
                .await
                .expect_err("call task should fail");
            assert!(
                matches!(&error, ToolError::InvalidArgument { name: given, .. } if given == name),
                "{name}: {error}"
            );
        }
    }

    #[tokio::test]
    async fn a_test_scaffold_is_what_sbrs_mkfile_writes() {
        let answer = call("scaffold", json!({ "kind": "test", "name": "tests/login" }))
            .await
            .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        let expected = TestFile::try_new("tests/login")
            .expect("construct instance")
            .render();
        assert!(text.contains("=== tests/login.rs ==="), "{text}");
        assert!(text.contains(&expected), "{text}");
        assert!(text.contains("Nothing was written"), "{text}");
        assert!(text.contains("cargo test --test login"), "{text}");
    }

    #[tokio::test]
    async fn a_suite_scaffold_is_what_sbrs_mkdir_writes_and_basic_leaves_out_the_examples() {
        let full = call("scaffold", json!({ "kind": "suite", "name": "tests/ui" }))
            .await
            .expect("invoke call");
        let basic = call(
            "scaffold",
            json!({ "kind": "suite", "name": "tests/ui", "basic": true }),
        )
        .await
        .expect("invoke call");

        let full = full.as_text().expect("as text should succeed");
        for file in Suite::try_new("tests/ui")
            .expect("construct instance")
            .files()
        {
            let (path, content) = (file.name(), file.contents());
            assert!(full.contains(&format!("=== {path} ===")), "{path}");
            assert!(full.contains(content), "{path}");
        }
        assert!(full.contains("my_first_test.rs"), "{full}");
        assert!(
            !basic
                .as_text()
                .expect("as text should succeed")
                .contains("=== tests/ui/my_first_test.rs")
        );
        assert!(
            basic
                .as_text()
                .expect("as text should succeed")
                .contains("=== tests/ui/main.rs ===")
        );
    }

    #[tokio::test]
    async fn a_test_scaffold_can_open_a_given_page() {
        let answer = call(
            "scaffold",
            json!({ "kind": "test", "name": "shop", "url": "https://shop.test/cart" }),
        )
        .await
        .expect("invoke call");

        assert!(
            answer
                .as_text()
                .expect("as text should succeed")
                .contains("https://shop.test/cart")
        );
    }

    #[tokio::test]
    async fn names_that_could_leave_the_folder_are_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let host = super::super::host(Settings::new(dir.path()));
        for name in [
            "../escape",
            "/etc/passwd",
            "a b",
            "-flag",
            ".hidden",
            "a\\b",
            "",
        ] {
            let error = host
                .call(
                    "scaffold",
                    json!({ "kind": "test", "name": name })
                        .as_object()
                        .cloned()
                        .expect("expected cloned option value"),
                )
                .await
                .expect_err("call task should fail");
            assert!(
                matches!(&error, ToolError::InvalidArgument { name: given, .. } if given == "name"),
                "{name:?}: {error}"
            );
        }
        assert_eq!(
            std::fs::read_dir(dir.path())
                .expect("read directory")
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn a_url_must_be_a_web_or_file_address_and_belongs_to_a_test() {
        let bad_url = call(
            "scaffold",
            json!({ "kind": "test", "name": "a", "url": "javascript:alert(1)" }),
        )
        .await
        .expect_err("call task should fail");
        assert!(
            matches!(&bad_url, ToolError::InvalidArgument { name, .. } if name == "url"),
            "{bad_url}"
        );
        let suite_url = call(
            "scaffold",
            json!({ "kind": "suite", "name": "a", "url": "https://example.com" }),
        )
        .await
        .expect_err("call task should fail");
        assert!(
            matches!(&suite_url, ToolError::InvalidArgument { name, .. } if name == "url"),
            "{suite_url}"
        );
    }

    #[tokio::test]
    async fn a_plugin_scaffold_returns_all_scaffold_files_and_instructions() {
        let answer = call(
            "scaffold_plugin",
            json!({
                "name": "sample-plugin",
                "template": "library",
                "backend": "cdp"
            }),
        )
        .await
        .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(text.contains("Scaffold for plugin sample-plugin"), "{text}");
        assert!(text.contains("Nothing was written"), "{text}");
        assert!(text.contains("=== sample-plugin/Cargo.toml ==="), "{text}");
        assert!(text.contains("=== sample-plugin/src/lib.rs ==="), "{text}");
        assert!(
            text.contains("=== sample-plugin/tests/plugin_test.rs ==="),
            "{text}"
        );
        assert!(text.contains("=== sample-plugin/README.md ==="), "{text}");
        assert!(
            text.contains("SELENIUMBASE-RS PLUGIN SCAFFOLDED: sample-plugin"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn plugin_scaffold_cli_focus_includes_main_rs() {
        let answer = call(
            "scaffold_plugin",
            json!({
                "name": "my-cli-plugin",
                "focus": "cli"
            }),
        )
        .await
        .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(text.contains("=== my-cli-plugin/src/main.rs ==="), "{text}");
    }

    #[tokio::test]
    async fn plugin_scaffold_custom_dev_env_and_agent_rules() {
        let answer = call(
            "scaffold_plugin",
            json!({
                "name": "docker-plugin",
                "dev_env": "docker",
                "ai_agent": "cursor",
                "ide": "cursor"
            }),
        )
        .await
        .expect("invoke call");

        let text = answer.as_text().expect("as text should succeed");
        assert!(text.contains("=== docker-plugin/Dockerfile ==="), "{text}");
        assert!(
            text.contains("=== docker-plugin/docker-compose.yml ==="),
            "{text}"
        );
        assert!(
            text.contains("=== docker-plugin/.cursorrules ==="),
            "{text}"
        );
    }

    #[tokio::test]
    async fn plugin_scaffold_rejects_invalid_names() {
        for bad_name in ["", "../escaped", "/etc/bad", "-flag", ".dotfile"] {
            let error = call("scaffold_plugin", json!({ "name": bad_name }))
                .await
                .expect_err("call task should fail");
            assert!(
                matches!(&error, ToolError::InvalidArgument { name, .. } if name == "name"),
                "{bad_name}: {error}"
            );
        }
    }
}

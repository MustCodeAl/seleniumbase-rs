//! Optional `bat` / `batcat` syntax highlighting with seamless built-in fallback.
//!
//! When standard output is a TTY, colour is enabled, `SB_NO_BAT` is unset, and
//! `bat` (or `batcat` on Debian/Ubuntu) is installed, [`BatHighlighter`] shells
//! out to `bat --color=always --paging=never --style=plain` so file and code
//! previews inherit the user's own `BAT_THEME` and terminal palette.
//!
//! Whenever colour is disabled (`NO_COLOR`, pipe, `UseColor::Never`),
//! `SB_NO_BAT` is set, or `bat` is absent or returns an error, highlighting
//! falls back cleanly to the built-in Rust semantic/JSON/XML highlighters with
//! zero failure propagation.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::code_highlight::{highlight_gherkin, highlight_rust};
use super::highlight::{highlight_json, highlight_xml, sanitize_structured};
use super::{RESET, palette};

/// Environment variable that disables optional `bat` / `batcat` invocation.
pub const SB_NO_BAT_ENV: &str = "SB_NO_BAT";

/// Syntax language for optional `bat` and built-in snippet highlighting.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum SyntaxLanguage {
    /// JavaScript snippets and files (`.js`, `.mjs`, `.cjs`, `.jsx`).
    JavaScript,
    /// TypeScript snippets and files (`.ts`, `.tsx`, `.mts`, `.cts`).
    TypeScript,
    /// Python scripts and converted tests (`.py`, `.pyi`).
    Python,
    /// CSS and SCSS selectors or stylesheets (`.css`, `.scss`).
    Css,
    /// HTML and DOM fragments (`.html`, `.htm`, `.xhtml`).
    Html,
    /// XML and SVG documents (`.xml`, `.svg`).
    Xml,
    /// JSON payloads, diagnostics, and fingerprint summaries (`.json`, `.jsonc`).
    Json,
    /// TOML configuration files (`sbase_config.toml`, `Cargo.toml`).
    Toml,
    /// YAML configuration and workflow files (`.yaml`, `.yml`).
    Yaml,
    /// Rust source code and generated test snippets (`.rs`).
    Rust,
    /// POSIX, Bash, and Zsh shell scripts (`.sh`, `.bash`, `.zsh`).
    Shell,
    /// Gherkin BDD feature files (`.feature`).
    Gherkin,
    /// Markdown and MDX documentation (`.md`, `.mdx`).
    Markdown,
    /// Unified diffs and patch files (`.diff`, `.patch`).
    Diff,
    /// Any additional `bat --language <name>` identifier (for example `"sql"`).
    Custom(&'static str),
    /// Plain text without language-specific highlighting.
    Plain,
}

impl SyntaxLanguage {
    /// Language identifier passed to `bat --language <name>`, if any.
    #[must_use]
    pub const fn bat_language_name(self) -> Option<&'static str> {
        match self {
            Self::JavaScript => Some("js"),
            Self::TypeScript => Some("ts"),
            Self::Python => Some("python"),
            Self::Css => Some("css"),
            Self::Html => Some("html"),
            Self::Xml => Some("xml"),
            Self::Json => Some("json"),
            Self::Toml => Some("toml"),
            Self::Yaml => Some("yaml"),
            Self::Rust => Some("rust"),
            Self::Shell => Some("sh"),
            Self::Gherkin => Some("gherkin"),
            Self::Markdown => Some("markdown"),
            Self::Diff => Some("diff"),
            Self::Custom(name) if !name.is_empty() => Some(name),
            Self::Custom(_) | Self::Plain => None,
        }
    }

    /// Alias for [`Self::bat_language_name`].
    #[must_use]
    pub const fn bat_language(self) -> Option<&'static str> {
        self.bat_language_name()
    }

    /// Infers a syntax language from a file extension (case-insensitive, with
    /// or without a leading `.`). Unknown extensions map to
    /// [`SyntaxLanguage::Plain`], while [`BatHighlighter::highlight_file`]
    /// still forwards `--file-name <name>` so `bat` can detect any other
    /// language it supports.
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        let normalized = ext.trim_start_matches('.').to_ascii_lowercase();
        match normalized.as_str() {
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Self::TypeScript,
            "py" | "pyi" => Self::Python,
            "css" | "scss" => Self::Css,
            "html" | "htm" | "xhtml" => Self::Html,
            "xml" | "svg" => Self::Xml,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "rs" => Self::Rust,
            "sh" | "bash" | "zsh" => Self::Shell,
            "feature" => Self::Gherkin,
            "md" | "mdx" => Self::Markdown,
            "diff" | "patch" => Self::Diff,
            _ => Self::Plain,
        }
    }

    /// Infers a syntax language from `path`'s extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        path.extension()
            .and_then(OsStr::to_str)
            .map_or(Self::Plain, Self::from_extension)
    }
}

/// Returns `true` when `SB_NO_BAT` disables `bat` integration (any non-empty
/// value other than `"0"`).
#[must_use]
pub fn is_bat_disabled_env(val: Option<&OsStr>) -> bool {
    val.is_some_and(|v| !v.is_empty() && v != OsStr::new("0"))
}

/// Locates `bat` (falling back to `batcat` on Debian/Ubuntu) using an
/// injectable binary lookup function.
#[must_use]
pub fn find_bat_with<F>(mut finder: F) -> Option<PathBuf>
where
    F: FnMut(&str) -> Option<PathBuf>,
{
    finder("bat").or_else(|| finder("batcat"))
}

/// Locates `bat` or `batcat` on the current `PATH`.
#[must_use]
pub fn find_bat() -> Option<PathBuf> {
    find_bat_with(|name| which::which(name).ok())
}

/// Optional `bat` / `batcat` syntax highlighter with automatic fallback to the
/// built-in Rust JSON and XML/HTML highlighters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatHighlighter {
    binary: Option<PathBuf>,
}

impl BatHighlighter {
    /// Creates a highlighter with `bat` disabled (always uses built-in fallback).
    #[must_use]
    pub const fn disabled() -> Self {
        Self { binary: None }
    }

    /// Creates a highlighter pointing at an explicit executable path (useful
    /// for tests and user-configured overrides).
    #[must_use]
    pub const fn with_binary(binary: Option<PathBuf>) -> Self {
        Self { binary }
    }

    /// Detects `bat` / `batcat` when `color` is `true` and `SB_NO_BAT` is unset.
    #[must_use]
    pub fn detect(color: bool) -> Self {
        Self::detect_with(
            color,
            |key| std::env::var_os(key),
            |name| which::which(name).ok(),
        )
    }

    /// Pure, injectable variant of [`Self::detect`] for deterministic tests.
    #[must_use]
    pub fn detect_with<E, F>(color: bool, mut env: E, finder: F) -> Self
    where
        E: FnMut(&str) -> Option<OsString>,
        F: FnMut(&str) -> Option<PathBuf>,
    {
        if !color || is_bat_disabled_env(env(SB_NO_BAT_ENV).as_deref()) {
            return Self::disabled();
        }
        Self {
            binary: find_bat_with(finder),
        }
    }

    /// The resolved `bat` or `batcat` executable path, if active.
    #[must_use]
    pub fn binary(&self) -> Option<&Path> {
        self.binary.as_deref()
    }

    /// Highlights `content` for `language` (and optional `file_name`), running
    /// `bat --color=always --paging=never --style=plain` when `color` is `true`
    /// and a `bat` binary is available, or falling back seamlessly to the
    /// built-in Rust highlighter otherwise.
    #[must_use]
    pub fn highlight_snippet(
        &self,
        content: &str,
        language: SyntaxLanguage,
        file_name: Option<&str>,
        color: bool,
    ) -> String {
        if !color {
            return fallback_highlight(content, language, RenderColor::Plain);
        }
        if let Some(bin) = &self.binary
            && let Some(rendered) = invoke_bat(bin, content, language, file_name)
        {
            return rendered;
        }
        fallback_highlight(content, language, RenderColor::Ansi)
    }

    /// Reads `path` from disk and highlights it with [`Self::highlight_snippet`],
    /// inferring the [`SyntaxLanguage`] and passing the file name to `bat`.
    ///
    /// # Errors
    ///
    /// Returns any I/O error encountered while reading `path`.
    pub fn highlight_file(&self, path: &Path, color: bool) -> std::io::Result<String> {
        let content = std::fs::read_to_string(path)?;
        let language = SyntaxLanguage::from_path(path);
        let file_name = path.file_name().and_then(OsStr::to_str);
        Ok(self.highlight_snippet(&content, language, file_name, color))
    }
}

/// Convenience helper that detects `bat` / `batcat` for the current
/// environment and highlights `content`, falling back seamlessly to built-in
/// highlighting whenever `bat` is absent, disabled, or `color` is `false`.
#[must_use]
pub fn highlight_snippet_auto(content: &str, language: SyntaxLanguage, color: bool) -> String {
    BatHighlighter::detect(color).highlight_snippet(content, language, None, color)
}

/// Formats `content` with 1-based line numbers and syntax highlighting when
/// `color` is `true` (preferring `bat`/`batcat` and falling back to built-in
/// highlighters), or plain `{:>4}  {line}` lines when `color` is `false`.
#[must_use]
pub fn format_numbered_code(
    content: &str,
    language: SyntaxLanguage,
    file_name: Option<&str>,
    color: bool,
) -> String {
    if !color {
        let mut out = String::with_capacity(content.len() + 64);
        for (number, line) in content.lines().enumerate() {
            let _ = writeln!(out, "{:>4}  {line}", number + 1);
        }
        return out;
    }
    let highlighted =
        BatHighlighter::detect(color).highlight_snippet(content, language, file_name, color);
    let mut out = String::with_capacity(highlighted.len() + 128);
    for (number, line) in highlighted.lines().enumerate() {
        let gutter = palette::DIM.paint_ansi(format!("{:>4} │", number + 1));
        let _ = writeln!(out, "{gutter} {line}{RESET}");
    }
    out
}

#[derive(Clone, Copy)]
enum RenderColor {
    Plain,
    Ansi,
}

fn fallback_highlight(content: &str, language: SyntaxLanguage, mode: RenderColor) -> String {
    let color = matches!(mode, RenderColor::Ansi);
    match language {
        SyntaxLanguage::Json => highlight_json(content, color),
        SyntaxLanguage::Xml | SyntaxLanguage::Html => highlight_xml(content, color),
        SyntaxLanguage::Rust => highlight_rust(content, color),
        SyntaxLanguage::Gherkin => highlight_gherkin(content, color),
        _ => sanitize_structured(content),
    }
}

fn invoke_bat(
    binary: &Path,
    content: &str,
    language: SyntaxLanguage,
    file_name: Option<&str>,
) -> Option<String> {
    let mut cmd = Command::new(binary);
    cmd.args(["--color=always", "--paging=never", "--style=plain"]);
    if let Some(name) = file_name {
        cmd.arg("--file-name").arg(name);
    } else if let Some(lang) = language.bat_language_name() {
        cmd.arg("--language").arg(lang);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            tracing::debug!(%error, binary = %binary.display(), "failed to spawn bat; falling back");
            return None;
        }
    };

    if let Some(mut stdin) = child.stdin.take()
        && let Err(error) = stdin.write_all(content.as_bytes())
    {
        tracing::debug!(%error, "failed writing snippet to bat stdin; falling back");
        if let Err(kill_error) = child.kill() {
            tracing::debug!(%kill_error, "failed killing bat after stdin write error");
        }
        if let Err(wait_error) = child.wait() {
            tracing::debug!(%wait_error, "failed reaping bat after stdin write error");
        }
        return None;
    }

    let output = match child.wait_with_output() {
        Ok(output) => output,
        Err(error) => {
            tracing::debug!(%error, "failed waiting on bat output; falling back");
            return None;
        }
    };

    if !output.status.success() {
        tracing::debug!(status = %output.status, "bat exited non-zero; falling back");
        return None;
    }

    match String::from_utf8(output.stdout) {
        Ok(rendered) if !rendered.is_empty() || content.is_empty() => Some(rendered),
        Ok(_) => None,
        Err(error) => {
            tracing::debug!(%error, "bat output was not valid UTF-8; falling back");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::color::highlight::strip_ansi;

    #[test]
    fn language_extension_detection_covers_supported_formats() {
        let cases = [
            ("js", SyntaxLanguage::JavaScript, Some("js")),
            (".mjs", SyntaxLanguage::JavaScript, Some("js")),
            ("cjs", SyntaxLanguage::JavaScript, Some("js")),
            ("ts", SyntaxLanguage::TypeScript, Some("ts")),
            ("tsx", SyntaxLanguage::TypeScript, Some("ts")),
            ("py", SyntaxLanguage::Python, Some("python")),
            ("css", SyntaxLanguage::Css, Some("css")),
            ("scss", SyntaxLanguage::Css, Some("css")),
            ("html", SyntaxLanguage::Html, Some("html")),
            ("htm", SyntaxLanguage::Html, Some("html")),
            ("xml", SyntaxLanguage::Xml, Some("xml")),
            ("svg", SyntaxLanguage::Xml, Some("xml")),
            ("json", SyntaxLanguage::Json, Some("json")),
            (".JSON", SyntaxLanguage::Json, Some("json")),
            ("toml", SyntaxLanguage::Toml, Some("toml")),
            ("yaml", SyntaxLanguage::Yaml, Some("yaml")),
            ("yml", SyntaxLanguage::Yaml, Some("yaml")),
            ("rs", SyntaxLanguage::Rust, Some("rust")),
            ("sh", SyntaxLanguage::Shell, Some("sh")),
            ("zsh", SyntaxLanguage::Shell, Some("sh")),
            ("bash", SyntaxLanguage::Shell, Some("sh")),
            ("feature", SyntaxLanguage::Gherkin, Some("gherkin")),
            ("md", SyntaxLanguage::Markdown, Some("markdown")),
            ("mdx", SyntaxLanguage::Markdown, Some("markdown")),
            ("diff", SyntaxLanguage::Diff, Some("diff")),
            ("patch", SyntaxLanguage::Diff, Some("diff")),
            ("unknown_ext", SyntaxLanguage::Plain, None),
        ];
        for (ext, expected_lang, expected_bat) in cases {
            let detected = SyntaxLanguage::from_extension(ext);
            assert_eq!(detected, expected_lang, "ext={ext}");
            assert_eq!(detected.bat_language_name(), expected_bat, "ext={ext}");
        }
        assert_eq!(
            SyntaxLanguage::Custom("sql").bat_language_name(),
            Some("sql")
        );
        assert_eq!(SyntaxLanguage::Custom("").bat_language_name(), None);
        assert_eq!(
            SyntaxLanguage::from_path(Path::new("sbase_config.toml")),
            SyntaxLanguage::Toml
        );
        assert_eq!(
            SyntaxLanguage::from_path(Path::new("login.feature")),
            SyntaxLanguage::Gherkin
        );
    }

    #[test]
    fn detect_prefers_bat_over_batcat_and_respects_sb_no_bat_and_color_off() {
        let bat_only = BatHighlighter::detect_with(
            true,
            |_| None,
            |name| (name == "bat").then(|| PathBuf::from("/usr/local/bin/bat")),
        );
        assert_eq!(bat_only.binary(), Some(Path::new("/usr/local/bin/bat")));

        let batcat = BatHighlighter::detect_with(
            true,
            |_| None,
            |name| (name == "batcat").then(|| PathBuf::from("/usr/bin/batcat")),
        );
        assert_eq!(batcat.binary(), Some(Path::new("/usr/bin/batcat")));

        let disabled_env = BatHighlighter::detect_with(
            true,
            |key| (key == SB_NO_BAT_ENV).then(|| OsString::from("1")),
            |_| Some(PathBuf::from("/usr/local/bin/bat")),
        );
        assert_eq!(disabled_env.binary(), None);

        let zero_env = BatHighlighter::detect_with(
            true,
            |key| (key == SB_NO_BAT_ENV).then(|| OsString::from("0")),
            |name| (name == "bat").then(|| PathBuf::from("/usr/local/bin/bat")),
        );
        assert_eq!(zero_env.binary(), Some(Path::new("/usr/local/bin/bat")));

        let color_off = BatHighlighter::detect_with(
            false,
            |_| None,
            |_| Some(PathBuf::from("/usr/local/bin/bat")),
        );
        assert_eq!(color_off.binary(), None);
    }

    #[cfg(unix)]
    #[test]
    fn invokes_fake_bat_with_expected_flags_and_falls_back_on_error_or_no_color() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("temp dir");
        let fake_bat = dir.path().join("bat");
        let script = "#!/bin/sh\nprintf '\\033[36mARGS:%s\\033[0m\\n' \"$*\"\ncat\n";
        std::fs::write(&fake_bat, script).expect("write fake bat");
        std::fs::set_permissions(&fake_bat, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake bat");

        let hl = BatHighlighter::with_binary(Some(fake_bat));
        for (snippet, lang, expected_flag) in [
            (
                "const ok = true;",
                SyntaxLanguage::JavaScript,
                "--language js",
            ),
            (
                "const n: number = 1;",
                SyntaxLanguage::TypeScript,
                "--language ts",
            ),
            (
                "def run(): pass",
                SyntaxLanguage::Python,
                "--language python",
            ),
            (
                ".btn { color: red; }",
                SyntaxLanguage::Css,
                "--language css",
            ),
            (
                "<button id=\"go\">Go</button>",
                SyntaxLanguage::Html,
                "--language html",
            ),
            ("{\"ok\": true}", SyntaxLanguage::Json, "--language json"),
            ("let x = 1;", SyntaxLanguage::Rust, "--language rust"),
            ("headless = true", SyntaxLanguage::Toml, "--language toml"),
            ("key: value", SyntaxLanguage::Yaml, "--language yaml"),
            ("echo hi", SyntaxLanguage::Shell, "--language sh"),
            (
                "Feature: Login",
                SyntaxLanguage::Gherkin,
                "--language gherkin",
            ),
            ("# Title", SyntaxLanguage::Markdown, "--language markdown"),
            ("+added", SyntaxLanguage::Diff, "--language diff"),
            ("SELECT 1;", SyntaxLanguage::Custom("sql"), "--language sql"),
        ] {
            let rendered = hl.highlight_snippet(snippet, lang, None, true);
            assert!(
                rendered.contains(&format!(
                    "--color=always --paging=never --style=plain {expected_flag}"
                )),
                "lang={lang:?} rendered={rendered:?}"
            );
            assert!(
                rendered.contains(snippet),
                "lang={lang:?} rendered={rendered:?}"
            );
            assert!(rendered.contains("\x1b[36m"), "{rendered:?}");
        }

        // Passing a file path (including an unknown extension) uses --file-name
        // so bat can infer any grammar it supports.
        let sample_file = dir.path().join("sample.toml");
        std::fs::write(&sample_file, "headless = true\n").expect("write sample file");
        let file_out = hl
            .highlight_file(&sample_file, true)
            .expect("highlight file");
        assert!(file_out.contains("--file-name sample.toml"), "{file_out:?}");
        assert!(file_out.contains("headless = true"), "{file_out:?}");

        let unknown_file = dir.path().join("custom.kdl");
        std::fs::write(&unknown_file, "node \"value\"\n").expect("write unknown file");
        let unknown_out = hl
            .highlight_file(&unknown_file, true)
            .expect("highlight unknown file");
        assert!(
            unknown_out.contains("--file-name custom.kdl"),
            "{unknown_out:?}"
        );
        assert!(unknown_out.contains("node \"value\""), "{unknown_out:?}");

        // Color disabled never invokes bat and returns plain text.
        let plain = hl.highlight_snippet(r#"{"a": 1}"#, SyntaxLanguage::Json, None, false);
        assert_eq!(plain, r#"{"a": 1}"#);
        assert!(!plain.contains("ARGS:"));
        assert!(!plain.contains('\x1b'));

        // Failing bat script triggers seamless built-in fallback.
        let broken_bat = dir.path().join("broken_bat");
        std::fs::write(&broken_bat, "#!/bin/sh\nexit 1\n").expect("write broken bat");
        std::fs::set_permissions(&broken_bat, std::fs::Permissions::from_mode(0o755))
            .expect("chmod broken bat");
        let fallback_hl = BatHighlighter::with_binary(Some(broken_bat));
        let json_fallback =
            fallback_hl.highlight_snippet(r#"{"ok": true}"#, SyntaxLanguage::Json, None, true);
        assert!(
            json_fallback.contains("\x1b[35m\"ok\"\x1b[0m"),
            "{json_fallback:?}"
        );
        assert_eq!(strip_ansi(&json_fallback), r#"{"ok": true}"#);
    }

    #[test]
    fn disabled_highlighter_falls_back_to_builtin_json_and_xml() {
        let hl = BatHighlighter::disabled();
        let json = hl.highlight_snippet(r#"{"k": 1}"#, SyntaxLanguage::Json, None, true);
        assert!(json.contains("\x1b[35m\"k\"\x1b[0m"));
        assert_eq!(strip_ansi(&json), r#"{"k": 1}"#);

        let xml = hl.highlight_snippet("<a href=\"/\">hi</a>", SyntaxLanguage::Html, None, true);
        assert!(xml.contains("\x1b[33ma\x1b[0m"));
        assert_eq!(strip_ansi(&xml), "<a href=\"/\">hi</a>");
    }
}

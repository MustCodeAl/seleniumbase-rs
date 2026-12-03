//! How a script import chooses a language and a test name.

use std::fmt;
use std::path::Path;

/// Severity of a diagnostic produced while importing a Python test or script.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ImportSeverity {
    /// Non-fatal conversion warning (for example a partial translation).
    Warning,
    /// Fatal conversion diagnostic indicating an unsupported or broken construct.
    Error,
}

/// A source-located migration diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportDiagnostic {
    /// 1-based line number in the input source.
    pub line: usize,
    /// Severity level of the diagnostic.
    pub severity: ImportSeverity,
    /// Human-readable description of the conversion issue.
    pub message: String,
}

/// The language of a source file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ScriptLanguage {
    /// JavaScript (`.js`, `.mjs`, `.cjs`).
    JavaScript,
    /// TypeScript (`.ts`, `.mts`, `.cts`); type annotations are read past.
    TypeScript,
    /// Python (`.py`).
    Python,
    /// The Chrome DevTools Recorder's JSON export (`.json`), for Puppeteer.
    RecorderJson,
}

impl ScriptLanguage {
    /// The language a file extension stands for, if it is one of ours.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::Path;
    /// use seleniumbase_rs::utilities::importer::ScriptLanguage;
    ///
    /// assert_eq!(ScriptLanguage::from_path(Path::new("login.spec.ts")), Some(ScriptLanguage::TypeScript));
    /// assert_eq!(ScriptLanguage::from_path(Path::new("test_login.py")), Some(ScriptLanguage::Python));
    /// assert_eq!(ScriptLanguage::from_path(Path::new("notes.txt")), None);
    /// ```
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "js" | "mjs" | "cjs" | "jsx" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" | "tsx" => Some(Self::TypeScript),
            "py" => Some(Self::Python),
            "json" => Some(Self::RecorderJson),
            _ => None,
        }
    }

    /// Guesses the language from the source text: a JSON object with
    /// `"steps"` is a Recorder export, Python is recognised by `def` and its
    /// Playwright imports, TypeScript by type annotations; anything else is
    /// JavaScript.
    #[must_use]
    pub fn detect(source: &str) -> Self {
        let trimmed = source.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with('{') && trimmed.contains("\"steps\"") {
            return Self::RecorderJson;
        }
        let python = source.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with("def ")
                || line.starts_with("async def ")
                || line.starts_with("from playwright.")
                || line.starts_with("import pytest")
                || line.starts_with("with sync_playwright()")
        });
        if python {
            return Self::Python;
        }
        let typescript = [
            ": Page",
            ": Browser",
            ": Locator",
            "import type ",
            "interface ",
            ": string",
            ": number",
            ": Promise<",
        ]
        .iter()
        .any(|marker| source.contains(marker));
        if typescript {
            Self::TypeScript
        } else {
            Self::JavaScript
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Python => "Python",
            Self::RecorderJson => "Recorder JSON",
        }
    }
}

impl fmt::Display for ScriptLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How to import.
#[derive(Clone, Debug)]
pub struct ScriptImportOptions {
    /// The source language; `None` detects it from the content.
    pub language: Option<ScriptLanguage>,
    /// The name of the test generated for a script that has no test titles
    /// (codegen output, a plain script).
    pub test_name: String,
}

impl Default for ScriptImportOptions {
    fn default() -> Self {
        Self {
            language: None,
            test_name: "imported_test".to_owned(),
        }
    }
}

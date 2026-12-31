//! Discovery of SeleniumBase-rs tests, examples, Behave features, case plans,
//! and failure evidence logs inside a workspace directory.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

mod parsers;

#[cfg(test)]
pub use parsers::scenario_filter;
use parsers::{parse_cargo_toml, parse_feature_file, parse_test_functions};

/// Errors returned by workspace discovery or artifact reading/writing.
#[derive(Debug, Error)]
pub enum DiscoveryError {
    /// Target workspace directory does not exist.
    #[error("workspace folder does not exist: {}", .0.display())]
    WorkspaceNotFound(PathBuf),
    /// Requested path is outside the workspace root or unsafe.
    #[error("unsafe path outside workspace: {0}")]
    UnsafePath(String),
    /// Underlying filesystem error.
    #[error("I/O error at {}: {source}", .path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
}

/// Kind of discovered Cargo target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// Integration test file in `tests/*.rs`.
    IntegrationTest,
    /// Runnable example in `examples/*.rs`.
    Example,
    /// Library unit test suite (`--lib`).
    UnitSuite,
}

/// Single test function found inside a Rust test file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredTestCase {
    /// Function name (e.g. `valid_login`).
    pub name: String,
    /// Line number in the source file (1-indexed).
    pub line: usize,
    /// Whether the test carries `#[ignore]`.
    pub ignored: bool,
}

/// Discovered Cargo test target or example file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredTarget {
    /// Target name passed to `--test` or `--example`.
    pub name: String,
    /// Target classification.
    pub kind: TargetKind,
    /// Relative POSIX path from the workspace root.
    pub path: String,
    /// Individual test functions detected in the file.
    pub cases: Vec<DiscoveredTestCase>,
}

/// One scenario inside a Gherkin `.feature` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredScenario {
    /// Scenario or Scenario Outline title.
    pub name: String,
    /// Line number in the feature file (1-indexed).
    pub line: usize,
    /// Whether it is a `Scenario Outline:`.
    pub outline: bool,
    /// Combined feature + scenario tags (without `@`).
    pub tags: Vec<String>,
    /// Snake-case cargo test filter derived from the scenario name.
    pub filter: String,
}

/// Parsed `.feature` file under `features/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredFeature {
    /// Relative POSIX path.
    pub path: String,
    /// Feature title after `Feature:`.
    pub name: String,
    /// Feature-level tags without `@`.
    pub tags: Vec<String>,
    /// Scenarios in file order.
    pub scenarios: Vec<DiscoveredScenario>,
}

/// Discovered or generated case plan file (`case_plans/<id>.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CasePlanItem {
    /// Test identifier (`tests/foo.rs::bar`).
    pub id: String,
    /// Relative path to `case_plans/<name>.md`.
    pub plan_path: String,
    /// Whether the markdown file already exists on disk.
    pub exists: bool,
}

/// One failure log folder inside `latest_logs/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogFolderItem {
    /// Folder name (test run identifier).
    pub name: String,
    /// Relative POSIX path.
    pub path: String,
    /// Relative path to `screenshot.png` if present.
    pub screenshot_path: Option<String>,
    /// Relative path to `basic_test_info.txt` if present.
    pub info_path: Option<String>,
    /// Relative path to `page_source.html` if present.
    pub page_source_path: Option<String>,
}

/// Complete snapshot of a project workspace for the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    /// Canonical workspace path.
    pub root: String,
    /// Crate/project name parsed from `Cargo.toml` if present.
    pub package_name: Option<String>,
    /// Crate version parsed from `Cargo.toml` if present.
    pub package_version: Option<String>,
    /// Whether `sbrs` binary was found on PATH or inside `target/`.
    pub sbrs_binary: Option<String>,
    /// Discovered Cargo targets (`--lib`, `--test`, `--example`).
    pub targets: Vec<DiscoveredTarget>,
    /// Discovered `.feature` files under `features/`.
    pub features: Vec<DiscoveredFeature>,
    /// Discovered test case plans.
    pub case_plans: Vec<CasePlanItem>,
    /// Failure artifact folders inside `latest_logs/`.
    pub logs: Vec<LogFolderItem>,
}

/// Inspects `workspace_dir` and returns all discovered targets, features, case plans, and logs.
///
/// # Errors
///
/// Returns [`DiscoveryError::WorkspaceNotFound`] if the directory does not exist.
pub fn inspect_workspace(
    workspace_dir: &Path,
    sbrs_binary: Option<String>,
) -> Result<WorkspaceSnapshot, DiscoveryError> {
    if !workspace_dir.is_dir() {
        return Err(DiscoveryError::WorkspaceNotFound(
            workspace_dir.to_path_buf(),
        ));
    }
    let root = workspace_dir
        .canonicalize()
        .unwrap_or_else(|_| workspace_dir.to_path_buf());
    let (package_name, package_version) = parse_cargo_toml(&root.join("Cargo.toml"));

    let mut targets = Vec::new();
    if root.join("src").join("lib.rs").is_file() {
        let cases = discover_unit_test_cases(&root.join("src"))?;
        targets.push(DiscoveredTarget {
            name: package_name.clone().unwrap_or_else(|| "lib".to_owned()),
            kind: TargetKind::UnitSuite,
            path: "src/lib.rs".to_owned(),
            cases,
        });
    }
    discover_rs_targets(
        &root,
        &root.join("tests"),
        TargetKind::IntegrationTest,
        &mut targets,
    )?;
    discover_rs_targets(
        &root,
        &root.join("examples"),
        TargetKind::Example,
        &mut targets,
    )?;

    let mut features = Vec::new();
    discover_feature_files(&root, &root.join("features"), &mut features)?;

    let case_plans = build_case_plans(&root, &targets);
    let logs = discover_logs(&root)?;

    Ok(WorkspaceSnapshot {
        root: root.to_string_lossy().into_owned(),
        package_name,
        package_version,
        sbrs_binary,
        targets,
        features,
        case_plans,
        logs,
    })
}

/// Joins `relative` safely under `workspace_root`, rejecting traversal outside the root.
///
/// # Errors
///
/// Returns [`DiscoveryError::UnsafePath`] when the relative path tries to escape `workspace_root`.
pub fn safe_workspace_path(
    workspace_root: &Path,
    relative: &str,
) -> Result<PathBuf, DiscoveryError> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return Err(DiscoveryError::UnsafePath(relative.to_owned()));
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(DiscoveryError::UnsafePath(relative.to_owned()));
            }
        }
    }
    Ok(workspace_root.join(rel))
}

fn io_err(path: &Path, source: std::io::Error) -> DiscoveryError {
    DiscoveryError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn read_dir_entries(dir: &Path) -> Result<Vec<fs::DirEntry>, DiscoveryError> {
    let entries = fs::read_dir(dir).map_err(|source| io_err(dir, source))?;
    let mut out = Vec::new();
    for entry in entries {
        out.push(entry.map_err(|source| io_err(dir, source))?);
    }
    Ok(out)
}

fn to_posix_rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WalkFilter {
    AllDirs,
    SkipIgnoredDirs,
}

fn collect_files_by_ext(
    dir: &Path,
    extension: &str,
    filter: WalkFilter,
    out: &mut Vec<PathBuf>,
) -> Result<(), DiscoveryError> {
    for entry in read_dir_entries(dir)? {
        let path = entry.path();
        let kind = entry.file_type().map_err(|source| io_err(&path, source))?;
        if kind.is_dir() {
            if filter == WalkFilter::SkipIgnoredDirs {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with('.') || name_str == "target" || name_str == "node_modules" {
                    continue;
                }
            }
            collect_files_by_ext(&path, extension, filter, out)?;
        } else if (kind.is_file() || path.is_file())
            && path.extension().and_then(|s| s.to_str()) == Some(extension)
        {
            out.push(path);
        }
    }
    Ok(())
}

fn discover_rs_targets(
    root: &Path,
    dir: &Path,
    kind: TargetKind,
    out: &mut Vec<DiscoveredTarget>,
) -> Result<(), DiscoveryError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    for entry in read_dir_entries(dir)? {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("rs") {
            paths.push(path);
        }
    }
    paths.sort();

    for path in paths {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let rel = to_posix_rel(root, &path);
        let cases = if kind == TargetKind::IntegrationTest {
            parse_test_functions(&path)
        } else {
            Vec::new()
        };
        out.push(DiscoveredTarget {
            name: stem.to_owned(),
            kind,
            path: rel,
            cases,
        });
    }
    Ok(())
}

fn discover_unit_test_cases(src_dir: &Path) -> Result<Vec<DiscoveredTestCase>, DiscoveryError> {
    if !src_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    collect_files_by_ext(src_dir, "rs", WalkFilter::AllDirs, &mut files)?;
    files.sort();
    let mut cases = Vec::new();
    for path in files {
        cases.extend(parse_test_functions(&path));
    }
    Ok(cases)
}

fn discover_feature_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<DiscoveredFeature>,
) -> Result<(), DiscoveryError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    collect_files_by_ext(dir, "feature", WalkFilter::SkipIgnoredDirs, &mut files)?;
    files.sort();
    for path in files {
        out.push(parse_feature_file(root, &path)?);
    }
    Ok(())
}

fn build_case_plans(root: &Path, targets: &[DiscoveredTarget]) -> Vec<CasePlanItem> {
    let mut plans = Vec::new();
    for target in targets {
        if target.kind != TargetKind::IntegrationTest {
            continue;
        }
        if target.cases.is_empty() {
            let id = target.path.clone();
            let plan_rel = case_plan_rel_path(&target.path, &target.name);
            plans.push(CasePlanItem {
                id,
                exists: root.join(&plan_rel).is_file(),
                plan_path: plan_rel,
            });
        } else {
            for case in &target.cases {
                let id = format!("{}::{}", target.path, case.name);
                let stem = format!("{}.{}", target.name, case.name);
                let plan_rel = case_plan_rel_path(&target.path, &stem);
                plans.push(CasePlanItem {
                    id,
                    exists: root.join(&plan_rel).is_file(),
                    plan_path: plan_rel,
                });
            }
        }
    }
    plans
}

fn case_plan_rel_path(source_rel: &str, plan_stem: &str) -> String {
    let parent = Path::new(source_rel)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    if parent.is_empty() {
        format!("case_plans/{plan_stem}.md")
    } else {
        format!("{parent}/case_plans/{plan_stem}.md")
    }
}

fn discover_logs(root: &Path) -> Result<Vec<LogFolderItem>, DiscoveryError> {
    let dir = root.join("latest_logs");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for entry in read_dir_entries(&dir)? {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("latest_logs/{name}");
        let screenshot = path.join("screenshot.png");
        let info = path.join("basic_test_info.txt");
        let page_source = path.join("page_source.html");
        items.push(LogFolderItem {
            name,
            screenshot_path: screenshot
                .is_file()
                .then(|| format!("{rel}/screenshot.png")),
            info_path: info.is_file().then(|| format!("{rel}/basic_test_info.txt")),
            page_source_path: page_source
                .is_file()
                .then(|| format!("{rel}/page_source.html")),
            path: rel,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

#[cfg(test)]
mod tests;

//! Tauri application entrypoint and IPC commands for SeleniumBase Commander.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::fs;

use base64::Engine as _;
use serde::Serialize;
use tauri::{AppHandle, Runtime, State, command, generate_context, generate_handler};

mod discovery;
mod error;
mod runner;
mod script_commands;
mod script_events;
mod step_runner;
mod ts_runner;

use discovery::{WorkspaceSnapshot, safe_workspace_path};
use error::DesktopError;
use runner::{RunRequest, RunnerState};
use script_commands::{
    ScriptRunnerState, export_steps_to_rust, preview_steps, run_steps, run_ts_script, stop_script,
};

/// Resolves the best default workspace directory on launch.
#[command]
fn default_workspace() -> String {
    std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_owned())
}

/// Inspects a Rust / SeleniumBase project directory and returns all discovered
/// tests, examples, Behave features, case plans, and `latest_logs/` artifacts.
#[command]
async fn inspect_workspace(path: String) -> Result<WorkspaceSnapshot, DesktopError> {
    tokio::task::spawn_blocking(move || {
        let workspace = PathBuf::from(&path);
        let bin = find_sbrs_binary(&workspace);
        discovery::inspect_workspace(&workspace, bin)
    })
    .await?
    .map_err(DesktopError::from)
}

/// Launches a Cargo test/example target or `sbrs` CLI command and streams output
/// back via `runner-log` and `runner-finished` events.
#[command]
async fn start_run<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<RunnerState>>,
    request: RunRequest,
) -> Result<u64, DesktopError> {
    let workspace = PathBuf::from(&request.workspace);
    let bin = tokio::task::spawn_blocking(move || find_sbrs_binary(&workspace)).await?;
    RunnerState::start(state.inner().clone(), app, request, bin).await
}

/// Stops any active test or CLI process.
#[command]
async fn stop_run(state: State<'_, Arc<RunnerState>>) -> Result<bool, DesktopError> {
    state.stop().await
}

/// Reads or generates boilerplate content for a Case Plan markdown file.
#[command]
async fn read_case_plan(workspace: String, plan_path: String) -> Result<String, DesktopError> {
    let root = Path::new(&workspace);
    let full = safe_workspace_path(root, &plan_path)?;
    match fs::read_to_string(&full).await {
        Ok(content) => Ok(content),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(default_case_plan_template(&plan_path))
        }
        Err(err) => Err(DesktopError::io("read", &full, err)),
    }
}

/// Writes an edited Case Plan markdown file and updates `case_summary.md` in its folder.
#[command]
async fn write_case_plan(
    workspace: String,
    plan_path: String,
    content: String,
) -> Result<(), DesktopError> {
    write_case_plan_in(Path::new(&workspace), &plan_path, &content).await
}

async fn write_case_plan_in(
    root: &Path,
    plan_path: &str,
    content: &str,
) -> Result<(), DesktopError> {
    let full = safe_workspace_path(root, plan_path)?;
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| DesktopError::io("create", parent, e))?;
    }
    fs::write(&full, content)
        .await
        .map_err(|e| DesktopError::io("write", &full, e))?;
    if let Some(parent) = full.parent() {
        regenerate_case_summary(parent).await?;
    }
    Ok(())
}

const SUMMARY_FILE: &str = "case_summary.md";
const BOILERPLATE_ROW: &str = "| 1 | Perform Action 1 | Verify Action 1 |";
const READY_MARKER: &str = "\u{1F535}";
const BOILERPLATE_MARKER: &str = "\u{2B55}";
const UNFINISHED_MARKER: &str = "\u{1F6A7}";

#[derive(Clone, Copy, PartialEq, Eq)]
enum CasePlanKind {
    Customized,
    Boilerplate,
    Unfinished,
}

fn classify_case_plan(text: &str) -> CasePlanKind {
    if text.matches('|').count() < 9 || text.matches('-').count() < 3 {
        CasePlanKind::Unfinished
    } else if text.contains(BOILERPLATE_ROW) {
        CasePlanKind::Boilerplate
    } else {
        CasePlanKind::Customized
    }
}

fn fold_case_plan(id: &str, text: &str) -> (CasePlanKind, String) {
    let kind = classify_case_plan(text);
    let normalized = text.replace("\r\n", "\n");
    let mut lines: Vec<String> = normalized.split('\n').map(str::to_owned).collect();
    if kind == CasePlanKind::Unfinished || lines.len() < 3 {
        return (
            CasePlanKind::Unfinished,
            format!("{UNFINISHED_MARKER} <code><b>{id}</b></code>"),
        );
    }
    let marker = if kind == CasePlanKind::Boilerplate {
        BOILERPLATE_MARKER
    } else {
        READY_MARKER
    };
    let title = lines[0].trim();
    if title.starts_with("``") && title.ends_with("``") {
        lines[0] = format!("``{id}``");
    } else {
        lines.insert(0, format!("``{id}``"));
    }
    lines.insert(0, "<details>".to_owned());
    lines[1] = format!("<summary> {marker} <code><b>{id}</b></code></summary>");
    let next = lines[2].trim().to_owned();
    if next.starts_with('-') && next.ends_with('-') {
        lines[2] = String::new();
    } else if !next.is_empty() {
        lines.insert(2, String::new());
    }
    if lines.last().is_some_and(|last| !last.trim().is_empty()) {
        lines.push(String::new());
    }
    lines.push("</details>".to_owned());
    (kind, lines.join("\n"))
}

fn build_case_summary_markdown(plans: &[(String, String)]) -> Option<String> {
    if plans.is_empty() {
        return None;
    }
    let mut customized = 0_usize;
    let mut boilerplate = 0_usize;
    let mut unfinished = 0_usize;
    let mut blocks = Vec::with_capacity(plans.len());
    for (id, text) in plans {
        let (kind, block) = fold_case_plan(id, text);
        match kind {
            CasePlanKind::Customized => customized += 1,
            CasePlanKind::Boilerplate => boilerplate += 1,
            CasePlanKind::Unfinished => unfinished += 1,
        }
        blocks.push(block);
    }
    let mut lines = vec![
        "<h2>Summary of existing Case Plans</h2>".to_owned(),
        String::new(),
        "|   |    |   |".to_owned(),
        "| - | -: | - |".to_owned(),
        format!(
            "| {READY_MARKER} | {customized} | {} |",
            if customized == 1 {
                "Case Plan with a customized table"
            } else {
                "Case Plans with customized tables"
            }
        ),
        format!(
            "| {BOILERPLATE_MARKER} | {boilerplate} | {} |",
            if boilerplate == 1 {
                "Case Plan using boilerplate code"
            } else {
                "Case Plans using boilerplate code"
            }
        ),
        format!(
            "| {UNFINISHED_MARKER} | {unfinished} | {} |",
            if unfinished == 1 {
                "Case Plan that is missing a table"
            } else {
                "Case Plans that are missing tables"
            }
        ),
        String::new(),
        "--------".to_owned(),
        String::new(),
        "<h3>\u{1F50E} (Click rows to expand) \u{1F50D}</h3>".to_owned(),
        String::new(),
    ];
    for block in blocks {
        lines.push(block);
        lines.push(String::new());
    }
    Some(lines.join("\n"))
}

async fn regenerate_case_summary(plans_dir: &Path) -> Result<(), DesktopError> {
    let mut entries = fs::read_dir(plans_dir)
        .await
        .map_err(|e| DesktopError::io("read", plans_dir, e))?;
    let mut files = Vec::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| DesktopError::io("iterate", plans_dir, e))?
    {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let file_type = entry
            .file_type()
            .await
            .map_err(|e| DesktopError::io("inspect", &path, e))?;
        if name == SUMMARY_FILE || !name.ends_with(".md") || !file_type.is_file() {
            continue;
        }
        files.push((name.trim_end_matches(".md").to_owned(), path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut plans = Vec::with_capacity(files.len());
    for (id, path) in files {
        let text = fs::read_to_string(&path)
            .await
            .map_err(|e| DesktopError::io("read", &path, e))?;
        plans.push((id, text));
    }
    if let Some(markdown) = build_case_summary_markdown(&plans) {
        let summary_path = plans_dir.join(SUMMARY_FILE);
        fs::write(&summary_path, markdown)
            .await
            .map_err(|e| DesktopError::io("write", &summary_path, e))?;
    }
    Ok(())
}

/// Creates a new Gherkin `.feature` file inside `features/` without overwriting an existing one.
#[command]
async fn create_feature_file(
    workspace: String,
    name: String,
    title: String,
    scenarios: Vec<String>,
) -> Result<String, DesktopError> {
    let clean = name
        .trim()
        .trim_end_matches(".feature")
        .replace(['/', '\\', ' '], "_");
    if clean.is_empty() || clean.contains("..") {
        return Err(DesktopError::InvalidRequest(
            "invalid feature file name".to_owned(),
        ));
    }
    let rel = format!("features/{clean}.feature");
    let full = safe_workspace_path(Path::new(&workspace), &rel)?;
    if fs::try_exists(&full)
        .await
        .map_err(|e| DesktopError::io("inspect", &full, e))?
    {
        return Err(DesktopError::InvalidRequest(format!(
            "feature file already exists: {rel}"
        )));
    }
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| DesktopError::io("create", parent, e))?;
    }
    let feature_title = if title.trim().is_empty() {
        clean.replace('_', " ")
    } else {
        title.trim().to_owned()
    };
    let mut body = format!("Feature: {feature_title}\n");
    let items: Vec<String> = scenarios
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if items.is_empty() {
        body.push_str(
            "\n  Scenario: Smoke check\n    Given I open the page\n    Then the page loads\n",
        );
    } else {
        for s in items {
            body.push_str(&format!(
                "\n  Scenario: {s}\n    Given I open the page\n    When I act on the page\n    Then I verify the result\n"
            ));
        }
    }
    fs::write(&full, body)
        .await
        .map_err(|e| DesktopError::io("write", &full, e))?;
    Ok(rel)
}

/// Payload for viewing a failure artifact from `latest_logs/`.
#[derive(Debug, Serialize)]
pub struct LogArtifact {
    /// Text content (for `.txt` / `.html`), if text.
    pub text: Option<String>,
    /// Data URI (`data:image/png;base64,...`) when reading `screenshot.png`.
    pub image_data_url: Option<String>,
}

/// Reads an artifact inside `latest_logs/` within the current workspace.
#[command]
async fn read_log_artifact(
    workspace: String,
    artifact_path: String,
) -> Result<LogArtifact, DesktopError> {
    if !artifact_path.starts_with("latest_logs/") {
        return Err(DesktopError::InvalidRequest(
            "artifact path must stay inside latest_logs/".to_owned(),
        ));
    }
    let full = safe_workspace_path(Path::new(&workspace), &artifact_path)?;
    if artifact_path.ends_with(".png") {
        let bytes = fs::read(&full)
            .await
            .map_err(|e| DesktopError::io("read", &full, e))?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok(LogArtifact {
            text: None,
            image_data_url: Some(format!("data:image/png;base64,{encoded}")),
        })
    } else {
        let text = fs::read_to_string(&full)
            .await
            .map_err(|e| DesktopError::io("read", &full, e))?;
        Ok(LogArtifact {
            text: Some(text),
            image_data_url: None,
        })
    }
}

fn default_case_plan_template(plan_path: &str) -> String {
    let title = Path::new(plan_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("test_plan");
    format!(
        "### `{title}`\n\n\
         | Step | Action | Expected Result |\n\
         | :--- | :--- | :--- |\n\
         | 1 | Perform Action 1 | Verify Action 1 |\n"
    )
}

fn find_sbrs_binary(workspace: &Path) -> Option<String> {
    let exe_name = if cfg!(windows) { "sbrs.exe" } else { "sbrs" };
    for rel in [
        format!("target/debug/{exe_name}"),
        format!("target/release/{exe_name}"),
    ] {
        let candidate = workspace.join(rel);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// Launches the SeleniumBase Commander Tauri desktop application.
pub fn run() {
    let state = Arc::new(RunnerState::default());
    let script_state = Arc::new(ScriptRunnerState::default());

    if let Err(error) = tauri::Builder::default()
        .runtime(tauri_runtime_wry::Wry::default())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .manage(script_state)
        .invoke_handler(generate_handler![
            default_workspace,
            inspect_workspace,
            start_run,
            stop_run,
            read_case_plan,
            write_case_plan,
            create_feature_file,
            read_log_artifact,
            preview_steps,
            export_steps_to_rust,
            run_steps,
            run_ts_script,
            stop_script,
        ])
        .run(generate_context!())
    {
        eprintln!("error while running SeleniumBase Commander desktop GUI: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let root = std::env::temp_dir();
            loop {
                let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let path = root.join(format!("sbrs-desktop-{label}-{}-{seq}", std::process::id()));
                match std::fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(err) => panic!("create temp workspace {}: {err}", path.display()),
                }
            }
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            if let Err(err) = std::fs::remove_dir_all(&self.0)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!(
                    "failed to remove scratch workspace {}: {err}",
                    self.0.display()
                );
            }
        }
    }

    #[tokio::test]
    async fn write_case_plan_updates_case_summary_in_plan_folder() {
        let dir = ScratchDir::new("case-summary");
        let custom = "\
``login.valid``
---
| # | Step Description | Expected Result |
| - | ---------------- | --------------- |
| 1 | Open login page | Title is Login |
";
        write_case_plan_in(&dir.0, "tests/case_plans/login.valid.md", custom)
            .await
            .expect("write custom plan");

        let boilerplate = default_case_plan_template("tests/case_plans/login.invalid.md");
        write_case_plan_in(&dir.0, "tests/case_plans/login.invalid.md", &boilerplate)
            .await
            .expect("write boilerplate plan");

        write_case_plan_in(&dir.0, "tests/case_plans/draft.md", "TODO: add steps")
            .await
            .expect("write unfinished plan");

        let summary_path = dir.0.join("tests/case_plans/case_summary.md");
        let summary = std::fs::read_to_string(&summary_path).expect("summary exists");
        assert!(
            summary.contains("1 | Case Plan with a customized table"),
            "{summary}"
        );
        assert!(
            summary.contains("1 | Case Plan using boilerplate code"),
            "{summary}"
        );
        assert!(
            summary.contains("1 | Case Plan that is missing a table"),
            "{summary}"
        );
        assert!(summary.contains("<summary> \u{1F535} <code><b>login.valid</b></code></summary>"));
        assert!(summary.contains("<summary> \u{2B55} <code><b>login.invalid</b></code></summary>"));
        assert!(summary.contains("\u{1F6A7} <code><b>draft</b></code>"));
    }
}

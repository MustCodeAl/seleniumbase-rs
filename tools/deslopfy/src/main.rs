//! Standalone `deslopfy` and zero-suppression invariant checker for `seleniumbase-rs`.
//!
//! Runs `cargo deslopfy --format json` alongside repository-specific invariants:
//! - No `deslopfy-baseline.toml` at the repository root.
//! - No inline suppression markers (`deslopfy:allow`, `deslop-please:allow`, `lint-allow`)
//!   in Rust source trees (`src/`, `crates/`, `tests/`, `examples/`, `benches/`).
//! - Zero `findings` and zero `disabled_core` rules from `cargo deslopfy --format json`.
//! - Optional `--with-deslop-please` check (`count == 0` and `fixed_allowed == 0`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::{Value, json};

const SOURCE_ROOTS: [&str; 5] = ["src", "crates", "tests", "examples", "benches"];
const FORBIDDEN_MARKERS: [&str; 3] = ["deslopfy:allow", "deslop-please:allow", "lint-allow"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Debug, PartialEq, Eq)]
struct Config {
    format: OutputFormat,
    changed_since: Option<String>,
    repo_root: PathBuf,
    with_deslop_please: bool,
    help: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Report {
    invariant_violations: Vec<String>,
    deslopfy_findings: usize,
    disabled_core: usize,
    deslop_please_count: Option<usize>,
    deslop_please_fixed_allowed: Option<usize>,
}

impl Report {
    fn is_clean(&self) -> bool {
        self.invariant_violations.is_empty()
            && self.deslopfy_findings == 0
            && self.disabled_core == 0
            && self.deslop_please_count.unwrap_or(0) == 0
            && self.deslop_please_fixed_allowed.unwrap_or(0) == 0
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = match parse_args(&args) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if config.help {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }

    match run(&config) {
        Ok(report) => {
            print_report(&report, config.format);
            if report.is_clean() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> &'static str {
    "usage: seleniumbase-rs-deslopfy [--check] [--format text|json] \
     [--changed-since <git-rev>] [--with-deslop-please] [--repo-root <path>]"
}

fn parse_args(args: &[String]) -> Result<Config, String> {
    let mut format = OutputFormat::Text;
    let mut changed_since = None;
    let mut repo_root = PathBuf::from(".");
    let mut with_deslop_please = false;
    let mut help = false;
    let mut idx = 0;

    while idx < args.len() {
        match args[idx].as_str() {
            "--check" => {}
            "-h" | "--help" => help = true,
            "--with-deslop-please" => with_deslop_please = true,
            "--format" => {
                idx += 1;
                let value = args.get(idx).ok_or("--format requires `text` or `json`")?;
                format = match value.as_str() {
                    "text" => OutputFormat::Text,
                    "json" => OutputFormat::Json,
                    other => return Err(format!("unsupported format `{other}`")),
                };
            }
            "--changed-since" => {
                idx += 1;
                let rev = args
                    .get(idx)
                    .ok_or("--changed-since requires a git revision")?;
                validate_git_rev(rev)?;
                changed_since = Some(rev.clone());
            }
            "--repo-root" => {
                idx += 1;
                let root = args.get(idx).ok_or("--repo-root requires a path")?;
                repo_root = PathBuf::from(root);
            }
            other => return Err(format!("unknown argument `{other}`\n{}", usage())),
        }
        idx += 1;
    }

    Ok(Config {
        format,
        changed_since,
        repo_root,
        with_deslop_please,
        help,
    })
}

fn validate_git_rev(rev: &str) -> Result<(), String> {
    if rev.is_empty()
        || rev.starts_with('-')
        || !rev
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '/' | '~' | '^' | '-'))
    {
        return Err(format!("invalid git revision `{rev}`"));
    }
    Ok(())
}

fn run(config: &Config) -> Result<Report, String> {
    let invariant_violations = check_repo_invariants(&config.repo_root)?;
    let (deslopfy_findings, disabled_core) =
        run_cargo_deslopfy(&config.repo_root, config.changed_since.as_deref())?;
    let (deslop_please_count, deslop_please_fixed_allowed) = if config.with_deslop_please {
        let (count, fixed) = run_deslop_please(&config.repo_root)?;
        (Some(count), Some(fixed))
    } else {
        (None, None)
    };

    Ok(Report {
        invariant_violations,
        deslopfy_findings,
        disabled_core,
        deslop_please_count,
        deslop_please_fixed_allowed,
    })
}

fn check_repo_invariants(repo_root: &Path) -> Result<Vec<String>, String> {
    let mut violations = Vec::new();
    let baseline = repo_root.join("deslopfy-baseline.toml");
    if baseline.exists() {
        violations.push(format!(
            "forbidden baseline file present: {}",
            baseline.display()
        ));
    }

    let mut rust_files = Vec::new();
    for root in SOURCE_ROOTS {
        let dir = repo_root.join(root);
        if dir.is_dir() {
            collect_rust_files(&dir, &mut rust_files)?;
        }
    }
    rust_files.sort();

    for file in rust_files {
        let content = fs::read_to_string(&file)
            .map_err(|err| format!("failed to read {}: {err}", file.display()))?;
        scan_file_markers(repo_root, &file, &content, &mut violations);
    }

    Ok(violations)
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|err| format!("failed to read directory {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("failed to read entry: {err}"))?;
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                continue;
            }
            collect_rust_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn scan_file_markers(repo_root: &Path, file: &Path, content: &str, violations: &mut Vec<String>) {
    let rel = file.strip_prefix(repo_root).unwrap_or(file);
    for (idx, line) in content.lines().enumerate() {
        if let Some(marker) = FORBIDDEN_MARKERS.iter().find(|m| line.contains(**m)) {
            violations.push(format!(
                "{}:{}: forbidden suppression marker `{marker}`",
                rel.display(),
                idx + 1
            ));
        }
    }
}

fn run_cargo_deslopfy(
    repo_root: &Path,
    changed_since: Option<&str>,
) -> Result<(usize, usize), String> {
    let mut cmd = Command::new("cargo");
    cmd.arg("deslopfy").arg("--format").arg("json");
    if let Some(rev) = changed_since {
        cmd.arg("--changed-since").arg(rev);
    }
    let output = cmd
        .current_dir(repo_root)
        .output()
        .map_err(|err| format!("failed to run `cargo deslopfy`: {err}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(stdout.trim()).map_err(|err| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        format!(
            "invalid JSON from `cargo deslopfy`: {err}; stderr: {}",
            stderr.trim()
        )
    })?;

    let findings = parsed
        .get("findings")
        .and_then(Value::as_array)
        .map(Vec::len)
        .ok_or("`cargo deslopfy` JSON missing `findings` array")?;
    let disabled_core = parsed
        .get("disabled_core")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);

    Ok((findings, disabled_core))
}

fn run_deslop_please(repo_root: &Path) -> Result<(usize, usize), String> {
    let output = Command::new("deslop-please")
        .arg("--json")
        .current_dir(repo_root)
        .output()
        .map_err(|err| format!("failed to run `deslop-please`: {err}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(stdout.trim()).map_err(|err| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        format!(
            "invalid JSON from `deslop-please`: {err}; stderr: {}",
            stderr.trim()
        )
    })?;

    let count = parsed
        .get("count")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .ok_or("`deslop-please` JSON missing `count`")?;
    let fixed_allowed = parsed
        .get("fixed_allowed")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);

    Ok((count, fixed_allowed))
}

fn print_report(report: &Report, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            let payload = json!({
                "clean": report.is_clean(),
                "invariant_violations": report.invariant_violations,
                "deslopfy_findings": report.deslopfy_findings,
                "disabled_core": report.disabled_core,
                "deslop_please_count": report.deslop_please_count,
                "deslop_please_fixed_allowed": report.deslop_please_fixed_allowed,
            });
            println!("{payload}");
        }
        OutputFormat::Text => {
            println!(
                "deslopfy: {} findings, {} disabled_core, {} invariant violations",
                report.deslopfy_findings,
                report.disabled_core,
                report.invariant_violations.len()
            );
            for violation in &report.invariant_violations {
                eprintln!("  - {violation}");
            }
            if let (Some(count), Some(fixed)) = (
                report.deslop_please_count,
                report.deslop_please_fixed_allowed,
            ) {
                println!("deslop-please: count={count}, fixed_allowed={fixed}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_args_accepts_json_and_changed_since() {
        let args = vec![
            "--check".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
            "--changed-since".to_owned(),
            "origin/main".to_owned(),
            "--with-deslop-please".to_owned(),
        ];
        let cfg = parse_args(&args).unwrap();
        assert_eq!(cfg.format, OutputFormat::Json);
        assert_eq!(cfg.changed_since.as_deref(), Some("origin/main"));
        assert!(cfg.with_deslop_please);
    }

    #[test]
    fn parse_args_rejects_flag_like_git_rev() {
        let args = vec!["--changed-since".to_owned(), "--exec=evil".to_owned()];
        assert!(parse_args(&args).is_err());
    }

    #[test]
    fn scan_file_markers_detects_forbidden_suppressions() {
        let root = Path::new("/repo");
        let file = Path::new("/repo/src/lib.rs");
        let mut violations = Vec::new();
        scan_file_markers(
            root,
            file,
            "fn ok() {}\n// deslopfy:allow\n",
            &mut violations,
        );
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("src/lib.rs:2"));
    }

    #[test]
    fn report_is_clean_requires_zero_findings_and_violations() {
        let clean = Report {
            invariant_violations: Vec::new(),
            deslopfy_findings: 0,
            disabled_core: 0,
            deslop_please_count: Some(0),
            deslop_please_fixed_allowed: Some(0),
        };
        assert!(clean.is_clean());

        let dirty = Report {
            invariant_violations: vec!["bad".to_owned()],
            ..clean
        };
        assert!(!dirty.is_clean());
    }
}

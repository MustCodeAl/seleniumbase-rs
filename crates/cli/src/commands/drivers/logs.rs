//! Driver log management: `sbrs drivers logs {dir, path, list, clean, tail}`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use seleniumbase_rs::SeleniumBaseError;
use serde_json::{Value, json};

use super::DriverPaths;

struct LogEntryInfo {
    name: String,
    path: String,
    size_bytes: u64,
    modified_epoch: u64,
}

fn collect_logs(dir: &Path) -> Result<Vec<(PathBuf, LogEntryInfo)>, SeleniumBaseError> {
    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "cannot read {}: {e}",
                dir.display()
            ))
            .with_source(e));
        }
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(err) => {
                tracing::debug!(
                    path = %path.display(),
                    error = %err,
                    "skipping unreadable driver log entry"
                );
                continue;
            }
        };
        let modified_epoch = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let name = entry.file_name().to_string_lossy().into_owned();
        out.push((
            path.clone(),
            LogEntryInfo {
                name,
                path: path.display().to_string(),
                size_bytes: meta.len(),
                modified_epoch,
            },
        ));
    }
    out.sort_by(|a, b| {
        b.1.modified_epoch
            .cmp(&a.1.modified_epoch)
            .then_with(|| b.1.name.cmp(&a.1.name))
    });
    Ok(out)
}

pub(crate) fn log_file_for(log_dir: &Path, driver: Option<&str>) -> PathBuf {
    let stem = driver.unwrap_or("driver");
    log_dir.join(format!("{stem}.log"))
}

/// Runs `sbrs drivers logs {dir, path, list, clean, tail}`.
pub(crate) fn run_logs(
    sub: &crate::DriversLogsCommand,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match sub {
        crate::DriversLogsCommand::Dir => {
            writeln!(out, "{}", paths.log_dir.display())?;
        }
        crate::DriversLogsCommand::Path { driver } => {
            writeln!(
                out,
                "{}",
                log_file_for(&paths.log_dir, driver.as_deref()).display()
            )?;
        }
        crate::DriversLogsCommand::List { json } => {
            let entries = collect_logs(&paths.log_dir)?;
            if *json {
                let infos: Vec<Value> = entries
                    .iter()
                    .map(|(_, info)| {
                        json!({
                            "name": info.name,
                            "path": info.path,
                            "size_bytes": info.size_bytes,
                            "modified_epoch": info.modified_epoch,
                        })
                    })
                    .collect();
                writeln!(out, "{}", serde_json::to_string_pretty(&infos)?)?;
            } else if entries.is_empty() {
                writeln!(out, "(no driver logs in {})", paths.log_dir.display())?;
            } else {
                for (_, info) in &entries {
                    writeln!(
                        out,
                        "{} ({} bytes) {}",
                        info.name, info.size_bytes, info.path
                    )?;
                }
            }
        }
        crate::DriversLogsCommand::Clean { keep, all } => {
            let entries = collect_logs(&paths.log_dir)?;
            let keep_count = if *all { 0 } else { *keep };
            let mut removed = 0usize;
            for (path, _) in entries.into_iter().skip(keep_count) {
                fs::remove_file(&path)?;
                removed += 1;
            }
            writeln!(
                out,
                "Removed {removed} driver log file(s) from {}",
                paths.log_dir.display()
            )?;
        }
        crate::DriversLogsCommand::Tail { driver, lines } => {
            let target = if let Some(drv) = driver {
                let candidate = log_file_for(&paths.log_dir, Some(drv));
                if candidate.exists() {
                    candidate
                } else {
                    let all = collect_logs(&paths.log_dir)?;
                    all.into_iter()
                        .find(|(_, info)| info.name.contains(drv))
                        .map(|(p, _)| p)
                        .ok_or_else(|| {
                            format!(
                                "no log file found for `{drv}` in {}",
                                paths.log_dir.display()
                            )
                        })?
                }
            } else {
                let all = collect_logs(&paths.log_dir)?;
                all.into_iter()
                    .next()
                    .map(|(p, _)| p)
                    .ok_or_else(|| format!("no driver logs in {}", paths.log_dir.display()))?
            };
            let content = fs::read_to_string(&target)?;
            let all_lines: Vec<&str> = content.lines().collect();
            let start = all_lines.len().saturating_sub(*lines);
            for line in &all_lines[start..] {
                writeln!(out, "{line}")?;
            }
        }
    }
    Ok(())
}

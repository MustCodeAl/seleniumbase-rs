//! Native Rust Mermaid diagram validator and SVG renderer backed by `sebastian`,
//! paired with Mermaid.js (Docs7) compatibility lints.
//!
//! Usage:
//! - `seleniumbase-rs-diagrams --check <path>...`
//!   Recursively scans Markdown/MDX files under each path, runs Mermaid.js
//!   compatibility lints, renders every ```` ```mermaid ```` block with
//!   `sebastian::render_diagram`, and verifies that each produces an `<svg`
//!   document.
//! - `seleniumbase-rs-diagrams --render <input.md> <out-dir>`
//!   Renders every Mermaid block in `<input.md>` to `<out-dir>/<stem>-<n>.svg`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

extern crate usage_rs as usage;

mod mermaid;
mod svg_polish;

use mermaid::{extract_mermaid_blocks, lint_mermaid_js_compat};

#[derive(Debug, usage::Cli)]
#[usage(
    name = "seleniumbase-rs-diagrams",
    about = "Native Rust Mermaid diagram validator and SVG renderer backed by sebastian."
)]
struct Cli {
    /// Recursively scan Markdown/MDX paths, lint for Mermaid.js compatibility, and render each block.
    #[usage(long, bool_value, conflicts("--render"))]
    check: bool,
    /// Render every Mermaid block from `<input.md>` into `<out-dir>/<stem>-<n>.svg`.
    #[usage(long, bool_value, conflicts("--check"))]
    render: bool,
    /// Target paths (`<path>...` for `--check`, `<input.md> <out-dir>` for `--render`).
    #[usage(value_name = "PATH", value_hint = usage::ValueHint::AnyPath)]
    paths: Vec<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    if cli.check {
        if cli.paths.is_empty() {
            return Err(usage_text());
        }
        check_paths(&cli.paths)
    } else if cli.render {
        let [input, out_dir] = cli.paths.as_slice() else {
            return Err(usage_text());
        };
        render_file(input, out_dir)
    } else {
        Err(usage_text())
    }
}

fn usage_text() -> String {
    "usage:\n  \
     seleniumbase-rs-diagrams --check <path>...\n  \
     seleniumbase-rs-diagrams --render <input.md> <out-dir>"
        .to_owned()
}

fn check_paths(targets: &[PathBuf]) -> Result<(), String> {
    let mut files = Vec::new();
    for target in targets {
        collect_markdown_files(target, &mut files)?;
    }
    files.sort();

    let mut total_blocks = 0_usize;
    let mut failures = Vec::new();

    for file in &files {
        let content = fs::read_to_string(file)
            .map_err(|err| format!("failed to read {}: {err}", file.display()))?;
        let blocks = extract_mermaid_blocks(&content);
        for (index, block) in blocks.iter().enumerate() {
            total_blocks += 1;
            let id = format!("diagram-{}", index + 1);
            let kind = sebastian::detect_diagram_type(&block.source);
            for lint in lint_mermaid_js_compat(&block.source) {
                failures.push(format!(
                    "{}:{} ({kind}): Mermaid.js compat: {lint}",
                    file.display(),
                    block.line
                ));
            }
            match sebastian::render_diagram(&block.source, &id) {
                Ok(svg) if svg.trim_start().starts_with("<svg") => {}
                Ok(_) => failures.push(format!(
                    "{}:{} ({kind}): output did not start with <svg",
                    file.display(),
                    block.line
                )),
                Err(err) => {
                    failures.push(format!("{}:{} ({kind}): {err}", file.display(), block.line))
                }
            }
        }
    }

    if failures.is_empty() {
        println!(
            "ok: checked {total_blocks} Mermaid diagram(s) across {} Markdown file(s)",
            files.len()
        );
        Ok(())
    } else {
        for failure in &failures {
            eprintln!("FAIL {failure}");
        }
        Err(format!(
            "{} of {total_blocks} Mermaid diagram(s) failed validation",
            failures.len()
        ))
    }
}

fn render_file(input: &Path, out_dir: &Path) -> Result<(), String> {
    let content = fs::read_to_string(input)
        .map_err(|err| format!("failed to read {}: {err}", input.display()))?;
    let blocks = extract_mermaid_blocks(&content);
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("diagram");

    fs::create_dir_all(out_dir)
        .map_err(|err| format!("failed to create {}: {err}", out_dir.display()))?;

    for (index, block) in blocks.iter().enumerate() {
        let number = index + 1;
        let id = format!("{stem}-{number}");
        let svg = sebastian::render_diagram(&block.source, &id)
            .map_err(|err| format!("{}:{} failed to render: {err}", input.display(), block.line))?;
        if !svg.trim_start().starts_with("<svg") {
            return Err(format!(
                "{}:{} rendered output did not start with <svg",
                input.display(),
                block.line
            ));
        }
        let svg = svg_polish::polish_rendered_svg(&svg, &id);
        let out_path = out_dir.join(format!("{stem}-{number}.svg"));
        fs::write(&out_path, svg)
            .map_err(|err| format!("failed to write {}: {err}", out_path.display()))?;
        println!("wrote {}", out_path.display());
    }

    println!(
        "ok: rendered {} Mermaid diagram(s) from {}",
        blocks.len(),
        input.display()
    );
    Ok(())
}

fn collect_markdown_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    let entries = fs::read_dir(path)
        .map_err(|err| format!("failed to read directory {}: {err}", path.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("directory entry error: {err}"))?;
        let child = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if child.is_dir() {
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            collect_markdown_files(&child, out)?;
        } else if is_markdown_file(&child) {
            out.push(child);
        }
    }
    Ok(())
}

fn is_markdown_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("md" | "mdx" | "MD" | "MDX")
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        let argv: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        Cli::parse_from_argv(&argv).map_err(|err| format!("{err:?}"))
    }

    #[test]
    fn cli_parses_check_and_render_modes() {
        let check = parse(&["seleniumbase-rs-diagrams", "--check", "README.md", "docs"]).expect("parse value");
        assert!(check.check);
        assert!(!check.render);
        assert_eq!(
            check.paths,
            vec![PathBuf::from("README.md"), PathBuf::from("docs")]
        );

        let render = parse(&[
            "seleniumbase-rs-diagrams",
            "--render",
            "docs/concepts/architecture.mdx",
            "out/",
        ])
        .expect("parse value");
        assert!(!render.check);
        assert!(render.render);
        assert_eq!(
            render.paths,
            vec![
                PathBuf::from("docs/concepts/architecture.mdx"),
                PathBuf::from("out/")
            ]
        );
    }

    #[test]
    fn cli_rejects_conflicting_modes_and_missing_targets() {
        assert!(
            parse(&[
                "seleniumbase-rs-diagrams",
                "--check",
                "--render",
                "README.md"
            ])
            .is_err()
        );
        let empty = parse(&["seleniumbase-rs-diagrams", "--check"]).expect("parse value");
        assert!(run(&empty).is_err());

        let one_render = parse(&["seleniumbase-rs-diagrams", "--render", "a.md"]).expect("parse value");
        assert!(run(&one_render).is_err());
    }

    #[test]
    fn renders_simple_flowchart_to_svg() {
        let svg = sebastian::render_diagram("flowchart TD\n    A[Start] --> B[End]", "test-svg")
            .expect("flowchart renders");
        assert!(svg.trim_start().starts_with("<svg"));
    }
}

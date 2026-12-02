//! Native Rust Mermaid diagram validator and SVG renderer backed by `sebastian`.
//!
//! Usage:
//! - `seleniumbase-rs-diagrams --check <path>...`
//!   Recursively scans Markdown/MDX files under each path, renders every
//!   ```` ```mermaid ```` block with `sebastian::render_diagram`, and verifies
//!   that each produces an `<svg` document.
//! - `seleniumbase-rs-diagrams --render <input.md> <out-dir>`
//!   Renders every Mermaid block in `<input.md>` to `<out-dir>/<stem>-<n>.svg`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
struct MermaidBlock {
    line: usize,
    source: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("--check") => {
            let targets = &args[1..];
            if targets.is_empty() {
                return Err(usage());
            }
            check_paths(targets)
        }
        Some("--render") => {
            if args.len() != 3 {
                return Err(usage());
            }
            render_file(Path::new(&args[1]), Path::new(&args[2]))
        }
        Some("-h" | "--help") => {
            println!("{}", usage());
            Ok(())
        }
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage:\n  \
     seleniumbase-rs-diagrams --check <path>...\n  \
     seleniumbase-rs-diagrams --render <input.md> <out-dir>"
        .to_owned()
}

fn check_paths(targets: &[String]) -> Result<(), String> {
    let mut files = Vec::new();
    for target in targets {
        collect_markdown_files(Path::new(target), &mut files)?;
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

fn parse_fence_open(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line.trim_start();
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let info = trimmed[count..].trim();
    // Backtick fence info strings cannot contain backticks per CommonMark.
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, count, info))
}

fn is_fence_close(line: &str, fence_char: char, min_len: usize) -> bool {
    let trimmed = line.trim();
    if trimmed.len() < min_len {
        return false;
    }
    trimmed.chars().all(|c| c == fence_char)
}

fn extract_mermaid_blocks(markdown: &str) -> Vec<MermaidBlock> {
    let mut blocks = Vec::new();
    let mut active_fence: Option<(char, usize, bool, usize, Vec<&str>)> = None;

    for (idx, raw_line) in markdown.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);

        if let Some((fence_char, fence_len, is_mermaid, start_line, ref mut buf)) = active_fence {
            if is_fence_close(line, fence_char, fence_len) {
                if is_mermaid {
                    let source = buf.join("\n");
                    if !source.trim().is_empty() {
                        blocks.push(MermaidBlock {
                            line: start_line,
                            source,
                        });
                    }
                }
                active_fence = None;
            } else if is_mermaid {
                buf.push(line);
            }
            continue;
        }

        if let Some((fence_char, fence_len, info)) = parse_fence_open(line) {
            let lang = info.split_whitespace().next().unwrap_or("");
            let is_mermaid = lang.eq_ignore_ascii_case("mermaid");
            active_fence = Some((fence_char, fence_len, is_mermaid, line_no, Vec::new()));
        }
    }

    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mermaid_and_ignores_nested_examples() {
        let md = "\
# Title

```mermaid
flowchart TD
    A[Start] --> B[End]
```

````markdown
```mermaid
not a real diagram
```
````

```rust
let x = 1;
```

~~~mermaid
sequenceDiagram
    Alice->>Bob: Hi
~~~
";
        let blocks = extract_mermaid_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].line, 3);
        assert!(blocks[0].source.contains("A[Start] --> B[End]"));
        assert_eq!(blocks[1].line, 18);
        assert!(blocks[1].source.contains("Alice->>Bob: Hi"));
    }

    #[test]
    fn renders_simple_flowchart_to_svg() {
        let svg = sebastian::render_diagram("flowchart TD\n    A[Start] --> B[End]", "test-svg")
            .expect("flowchart renders");
        assert!(svg.trim_start().starts_with("<svg"));
    }
}

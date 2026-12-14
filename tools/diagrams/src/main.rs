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

/// Checks a Mermaid block for constructs accepted by `sebastian` that fail to parse
/// or silently lose text in Mermaid.js (v10/v11/v12) as used by Docs7.
fn lint_mermaid_js_compat(source: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let header = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("%%"))
        .unwrap_or("");
    let is_sequence = header.starts_with("sequenceDiagram");
    let is_flowchart = header.starts_with("flowchart") || header.starts_with("graph");

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        let line = trimmed.split("%%").next().unwrap_or(trimmed).trim_end();

        if let Some(tag) = find_non_br_html_tag(line) {
            errors.push(format!(
                "line {line_no}: raw angle-bracket tag `<{tag}>` is stripped by Mermaid.js/DOMPurify (use plain text instead)"
            ));
        }

        if is_sequence {
            lint_sequence_line(line_no, line, &mut errors);
        } else if is_flowchart {
            lint_flowchart_line(line_no, line, &mut errors);
        }
    }

    errors
}

fn lint_sequence_line(line_no: usize, line: &str, errors: &mut Vec<String>) {
    if line.contains(';') {
        errors.push(format!(
            "line {line_no}: unescaped `;` terminates statements in Mermaid.js sequenceDiagram (replace with `,` or plain text)"
        ));
    }
    if line.contains('#') {
        errors.push(format!(
            "line {line_no}: `#` truncates text in Mermaid.js sequenceDiagram (avoid `#` in sequence labels)"
        ));
    }
    if line.contains(" & ") {
        errors.push(format!(
            "line {line_no}: spaced `&` in sequenceDiagram prose (write `and` instead)"
        ));
    }
    if let Some(alias) = extract_participant_alias(line)
        && alias.chars().any(|c| matches!(c, ':' | '(' | ')'))
    {
        errors.push(format!(
            "line {line_no}: colon or parentheses in participant/actor alias `{alias}` (use plain words without `:` or `()`)"
        ));
    }
}

fn extract_participant_alias(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("participant ")
        .or_else(|| line.strip_prefix("actor "))?;
    let (_, alias) = rest.split_once(" as ")?;
    Some(alias.trim())
}

fn lint_flowchart_line(line_no: usize, line: &str, errors: &mut Vec<String>) {
    if line.contains("--\"") || line.contains("\"-->") || line.contains("\"---") {
        errors.push(format!(
            "line {line_no}: unspaced inline edge label (use `-->|\"label\"|` or `-- \"label\" -->`)"
        ));
    }
    if line.contains("<-- \"") && line.contains("\" -->") {
        errors.push(format!(
            "line {line_no}: non-standard bidirectional edge `<-- \"...\" -->` (use `<-->|\"label\"|`)"
        ));
    }

    for quoted in extract_double_quoted(line) {
        if quoted.contains("->") {
            errors.push(format!(
                "line {line_no}: `->` inside quoted flowchart label `{quoted}` (use `to` instead)"
            ));
        }
        if quoted.contains(';') {
            errors.push(format!(
                "line {line_no}: `;` inside quoted flowchart label `{quoted}` (use `,` instead)"
            ));
        }
        if quoted.contains(" & ") {
            errors.push(format!(
                "line {line_no}: spaced `&` inside quoted flowchart label `{quoted}` (use `and` instead)"
            ));
        }
    }

    for pipe_label in extract_pipe_labels(line) {
        let trimmed = pipe_label.trim();
        if !trimmed.starts_with('"') && has_fragile_unquoted_punct(trimmed) {
            errors.push(format!(
                "line {line_no}: unquoted pipe edge label `|{pipe_label}|` contains punctuation (wrap in double quotes: `|\"...\"|`)"
            ));
        }
    }

    for bracket_label in extract_unquoted_bracket_labels(line) {
        if has_fragile_unquoted_punct(bracket_label) {
            errors.push(format!(
                "line {line_no}: unquoted node label `[{bracket_label}]` contains punctuation (wrap in double quotes: `[\"...\" ]`)"
            ));
        }
    }
}

fn has_fragile_unquoted_punct(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, ',' | ';' | ':' | '(' | ')' | '{' | '}'))
}

fn find_non_br_html_tag(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i + 1;
            let mut j = start;
            if j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-')
                {
                    j += 1;
                }
                let tag_name = &line[start..j];
                let mut k = j;
                while k < bytes.len() && bytes[k] != b'>' && bytes[k] != b'<' {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'>' && !tag_name.eq_ignore_ascii_case("br") {
                    return Some(line[start..k].to_owned());
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_double_quoted(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            if let Some(open) = start.take() {
                out.push(&line[open + 1..idx]);
            } else {
                start = Some(idx);
            }
        }
    }
    out
}

fn extract_pipe_labels(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_quotes = false;
    let mut pipe_start = None;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '|' && !in_quotes {
            if let Some(open) = pipe_start.take() {
                let inner = &line[open + 1..idx];
                if !inner.is_empty() {
                    out.push(inner);
                }
            } else {
                pipe_start = Some(idx);
            }
        }
    }
    out
}

fn extract_unquoted_bracket_labels(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_quotes = false;
    let mut open_idx = None;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '[' if !in_quotes && open_idx.is_none() => open_idx = Some(idx),
            ']' if !in_quotes => {
                if let Some(start) = open_idx.take() {
                    let inner = &line[start + 1..idx];
                    // Skip quoted labels like ["..."] and cylinder shapes [("...")]
                    if !inner.is_empty() && !inner.contains('"') {
                        out.push(inner);
                    }
                }
            }
            _ => {}
        }
    }
    out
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

    #[test]
    fn lint_rejects_sequence_semicolon_hash_and_alias_punct() {
        let bad = "\
sequenceDiagram
    participant MitM as Loopback MitM Proxy (127.0.0.1:PORT)
    MitM->>Chrome: Response forwarded; Set-Cookie synced
    Chrome->>MitM: selector #go
";
        let errs = lint_mermaid_js_compat(bad);
        assert!(
            errs.iter().any(|e| e.contains("participant/actor alias")),
            "expected alias lint error, got: {errs:?}"
        );
        assert!(
            errs.iter().any(|e| e.contains("unescaped `;`")),
            "expected semicolon lint error, got: {errs:?}"
        );
        assert!(
            errs.iter().any(|e| e.contains("`#` truncates")),
            "expected hash lint error, got: {errs:?}"
        );
    }

    #[test]
    fn lint_rejects_raw_html_tag_but_allows_br() {
        let bad = "flowchart TD\n    A[\"In-Memory Vec<HarEntry>\"] --> B[\"Line 1<br/>Line 2\"]";
        let errs = lint_mermaid_js_compat(bad);
        assert_eq!(errs.len(), 1, "expected 1 error, got: {errs:?}");
        assert!(errs[0].contains("HarEntry"));
    }

    #[test]
    fn lint_rejects_fragile_flowchart_edges_and_unquoted_punct() {
        let bad = "\
flowchart LR
    A[Move, then resize] -->|Strip a, b| B[\"ALPN -> JA3; QPACK & H3\"]
    B --\"push\"--> C[\"Done\"]
    A <-- \"duplex\" --> C
";
        let errs = lint_mermaid_js_compat(bad);
        assert!(errs.iter().any(|e| e.contains("unquoted node label")));
        assert!(errs.iter().any(|e| e.contains("unquoted pipe edge label")));
        assert!(errs.iter().any(|e| e.contains("`->` inside quoted")));
        assert!(errs.iter().any(|e| e.contains("`;` inside quoted")));
        assert!(errs.iter().any(|e| e.contains("spaced `&` inside quoted")));
        assert!(
            errs.iter()
                .any(|e| e.contains("unspaced inline edge label"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("non-standard bidirectional edge"))
        );
    }

    #[test]
    fn lint_accepts_clean_diagrams() {
        let clean_seq = "\
sequenceDiagram
    participant Chrome as Chromium Browser
    participant MitM as Loopback MitM Proxy
    Chrome->>MitM: HTTP CONNECT example.com:443
    MitM-->>Chrome: Response forwarded, Set-Cookie synced
";
        assert!(lint_mermaid_js_compat(clean_seq).is_empty());

        let clean_flow = "\
flowchart LR
    A[\"Browser A\"] <-->|\"data channel, direct or via TURN\"| B[\"Browser B<br/>(peer)\"]
";
        assert!(lint_mermaid_js_compat(clean_flow).is_empty());
    }
}

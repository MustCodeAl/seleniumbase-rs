//! Pure CDP (`sb_cdp`) Rust code generator.
//!
//! Mirrors `ActionRecorder::to_cdp_test` / `to_cdp_script` in `seleniumbase-rs`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::codegen::common::{
    Entry, ProgramOptions, entry_attribute, file_path_literals, int_literal, is_cdp_key,
    secret_note, skipped,
};
use crate::rust_fmt::{fn_ident, rust_str};
use crate::steps::{Step, StepType, pick_selector};

/// Generated `sb_cdp` statements for one step and the `sb_cdp` symbols they require.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdpStatements {
    /// Statement lines without leading indentation.
    pub lines: Vec<String>,
    /// Additional `seleniumbase_rs::sb_cdp` imports needed by these statements.
    pub imports: Vec<String>,
}

fn emit_locator_call(lines: &mut Vec<String>, loc: Option<&str>, step_type: &StepType, call: &str) {
    if let Some(l) = loc {
        lines.push(format!("{l}.{call}.await?;"));
    } else {
        lines.push(skipped(&format!("{} has no selector", step_type.as_str())));
    }
}

fn emit_select(lines: &mut Vec<String>, imports: &mut Vec<String>, loc: Option<&str>, step: &Step) {
    let Some(l) = loc else {
        lines.push(skipped("select has no selector"));
        return;
    };
    let by = if let Some(text) = step.text.as_deref()
        && !text.is_empty()
    {
        format!("SelectBy::Text({})", rust_str(text))
    } else if let Some(val) = step.value.as_deref()
        && !val.is_empty()
    {
        format!("SelectBy::Value({})", rust_str(val))
    } else if let Some(idx) = int_literal(step.index)
        && idx >= 0
    {
        format!("SelectBy::Index({idx})")
    } else {
        lines.push(skipped("select has no option"));
        return;
    };
    imports.push(String::from("SelectBy"));
    lines.push(format!("{l}.select_option({by}).await?;"));
}

fn emit_change(lines: &mut Vec<String>, loc: Option<&str>, step: &Step) {
    let Some(l) = loc else {
        lines.push(skipped("change has no selector"));
        return;
    };
    if step.sensitive == Some(true) {
        let (variable, comment) = secret_note(step);
        lines.push(comment);
        lines.push(format!(
            "{l}.type_text(std::env::var({}).unwrap_or_default()).await?;",
            rust_str(&variable)
        ));
    } else {
        let val = step.value.as_deref().unwrap_or("");
        lines.push(format!("{l}.type_text({}).await?;", rust_str(val)));
    }
}

fn emit_set_files(lines: &mut Vec<String>, loc: Option<&str>, step: &Step) {
    let Some(l) = loc else {
        lines.push(skipped("setFiles has no selector"));
        return;
    };
    let paths = file_path_literals(step.names.as_deref());
    lines.push(String::from("{"));
    lines.push(format!("    {l}.focus().await?;"));
    lines.push(String::from(
        "    let active = page.execute(\"Runtime.evaluate\", seleniumbase_rs::json::json!({ \"expression\": \"document.activeElement\" })).await?;",
    ));
    lines.push(format!(
        "    let files: Vec<String> = [{}].into_iter().map(|p| std::fs::canonicalize(p).map(|abs| abs.to_string_lossy().into_owned())).collect::<Result<Vec<_>, _>>()?;",
        paths.join(", ")
    ));
    lines.push(String::from(
        "    page.execute(\"DOM.setFileInputFiles\", seleniumbase_rs::json::json!({ \"files\": files, \"objectId\": active[\"result\"][\"objectId\"] })).await?;",
    ));
    lines.push(String::from("}"));
}

/// Generates unindented `sb_cdp` Rust statements and required imports for a single [`Step`].
#[must_use]
pub fn cdp_statements(step: &Step) -> CdpStatements {
    let mut lines = Vec::new();
    let mut imports = Vec::new();
    let loc = pick_selector(step).map(|s| format!("page.locator({})", rust_str(s)));
    let loc_ref = loc.as_deref();

    match &step.step_type {
        StepType::Navigate => match step.url.as_deref() {
            Some(url) if !url.is_empty() => {
                lines.push(format!("page.goto({}).await?;", rust_str(url)))
            }
            _ => lines.push(skipped("navigate has no url")),
        },
        StepType::Click => emit_locator_call(&mut lines, loc_ref, &step.step_type, "click()"),
        StepType::DoubleClick => {
            emit_locator_call(&mut lines, loc_ref, &step.step_type, "double_click()");
        }
        StepType::RightClick => {
            emit_locator_call(&mut lines, loc_ref, &step.step_type, "right_click()");
        }
        StepType::Hover => emit_locator_call(&mut lines, loc_ref, &step.step_type, "hover()"),
        StepType::ScrollIntoView => {
            emit_locator_call(&mut lines, loc_ref, &step.step_type, "scroll_into_view()");
        }
        StepType::Change => emit_change(&mut lines, loc_ref, step),
        StepType::SetValue => {
            if let Some(l) = loc_ref {
                let val = step.value.as_deref().unwrap_or("");
                lines.push(format!("{l}.set_value({}).await?;", rust_str(val)));
            } else {
                lines.push(skipped("setValue has no selector"));
            }
        }
        StepType::Select => emit_select(&mut lines, &mut imports, loc_ref, step),
        StepType::Check => emit_locator_call(&mut lines, loc_ref, &step.step_type, "check()"),
        StepType::Uncheck => emit_locator_call(&mut lines, loc_ref, &step.step_type, "uncheck()"),
        StepType::KeyPress => match step.key.as_deref() {
            Some(k) if is_cdp_key(k) => {
                imports.push(String::from("Key"));
                let target = loc_ref.unwrap_or("page.keyboard()");
                lines.push(format!("{target}.press(Key::{k}).await?;"));
            }
            other => {
                let raw = other.unwrap_or("");
                lines.push(skipped(&format!("key {} has no sb_cdp Key", rust_str(raw))));
            }
        },
        StepType::SetFiles => emit_set_files(&mut lines, loc_ref, step),
        StepType::Scroll => match (int_literal(step.x), int_literal(step.y)) {
            (Some(x), Some(y)) => {
                let expr = format!("window.scrollTo({x}, {y})");
                lines.push(format!("page.evaluate({}).await?;", rust_str(&expr)));
            }
            _ => lines.push(skipped("scroll has no numeric position")),
        },
        StepType::Viewport => match (int_literal(step.width), int_literal(step.height)) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                lines.push(format!("page.window().set_bounds(0, 0, {w}, {h}).await?;"));
            }
            _ => lines.push(skipped("viewport has no size")),
        },
        StepType::WaitFor => {
            if let Some(l) = loc_ref {
                imports.push(String::from("State"));
                let state = if step.visible == Some(false) {
                    "Present"
                } else {
                    "Visible"
                };
                lines.push(format!("{l}.wait_for(State::{state}).await?;"));
            } else {
                lines.push(skipped("waitFor has no selector"));
            }
        }
        StepType::AssertText => {
            if let Some(l) = loc_ref {
                let text = step.text.as_deref().unwrap_or("");
                lines.push(format!(
                    "{l}.expect().to_contain_text({}).await?;",
                    rust_str(text)
                ));
            } else {
                lines.push(skipped("assertText has no selector"));
            }
        }
        StepType::AssertExactText => {
            if let Some(l) = loc_ref {
                let text = step.text.as_deref().unwrap_or("");
                lines.push(format!(
                    "{l}.expect().to_have_text({}).await?;",
                    rust_str(text)
                ));
            } else {
                lines.push(skipped("assertExactText has no selector"));
            }
        }
        StepType::AssertElement => {
            emit_locator_call(
                &mut lines,
                loc_ref,
                &step.step_type,
                "expect().to_be_visible()",
            );
        }
        StepType::AssertTitle => {
            let text = step.text.as_deref().unwrap_or("");
            lines.push(format!(
                "page.expect().to_have_title({}).await?;",
                rust_str(text)
            ));
        }
        StepType::AssertUrl => {
            let url = step.url.as_deref().unwrap_or("");
            lines.push(format!(
                "page.expect().to_have_url({}).await?;",
                rust_str(url)
            ));
        }
        StepType::WaitForLoad => lines.push(String::from("page.wait_for_load().await?;")),
        StepType::Sleep => match int_literal(step.duration_ms) {
            Some(ms) if ms >= 0 => {
                lines.push(format!(
                    "tokio::time::sleep(std::time::Duration::from_millis({ms})).await;"
                ));
            }
            _ => lines.push(skipped("sleep has no duration")),
        },
        StepType::Screenshot => match step.value.as_deref() {
            Some(path) if !path.is_empty() => {
                lines.push(format!(
                    "std::fs::write({}, page.screenshot().await?)?;",
                    rust_str(path)
                ));
            }
            _ => lines.push(String::from("let _ = page.screenshot().await?;")),
        },
        StepType::Evaluate => match step.value.as_deref() {
            Some(script) if !script.is_empty() => {
                lines.push(format!("page.evaluate({}).await?;", rust_str(script)));
            }
            _ => lines.push(skipped("evaluate has no script")),
        },
        StepType::Unsupported => {
            let reason = step
                .description
                .as_deref()
                .unwrap_or("a step with no equivalent");
            lines.push(skipped(reason));
        }
        StepType::Unknown(raw) => {
            lines.push(skipped(&format!("unknown step {}", rust_str(raw))));
        }
    }

    if step.navigates == Some(true) && step.step_type != StepType::Navigate {
        lines.push(String::from("page.wait_for_load().await?;"));
    }

    CdpStatements { lines, imports }
}

/// Generates a complete `sb_cdp` Rust source file for `steps`.
#[must_use]
pub fn cdp_program(steps: &[Step], options: &ProgramOptions) -> String {
    let entry = options.entry.unwrap_or(Entry::Test);
    let mut imports = BTreeSet::from([String::from("Browser"), String::from("LaunchOptions")]);
    let mut body = String::new();

    for step in steps {
        let emitted = cdp_statements(step);
        for name in emitted.imports {
            imports.insert(name);
        }
        for line in emitted.lines {
            let _ = writeln!(body, "    {line}");
        }
    }

    let names: Vec<&str> = imports.iter().map(String::as_str).collect();
    let ident = fn_ident(options.name.as_deref().unwrap_or("recorded_test"));
    let head = entry_attribute(entry, &ident);
    format!(
        "use seleniumbase_rs::sb_cdp::{{{}}};\n\
         use seleniumbase_rs::tokio;\n\n\
         {head} -> Result<(), Box<dyn std::error::Error>> {{\n\
         \x20   let browser = Browser::launch(LaunchOptions::builder().build()?).await?;\n\
         \x20   let page = browser.default_page().await?;\n\
         {body}\
         \x20   browser.close().await?;\n\
         \x20   Ok(())\n\
         }}\n",
        names.join(", ")
    )
}

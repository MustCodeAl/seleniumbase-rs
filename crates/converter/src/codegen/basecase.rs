//! `BaseCase` WebDriver Rust code generator.
//!
//! Mirrors `ActionRecorder::to_rust_test` / `to_rust_script` in `seleniumbase-rs`.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::codegen::common::{
    Entry, ProgramOptions, entry_attribute, file_path_literals, int_literal, secret_note,
    selenium_key, skipped,
};
use crate::rust_fmt::{comment_text, fn_ident, rust_str};
use crate::steps::{Step, StepType, pick_selector};

/// Generated `BaseCase` statements for a single step, without indentation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasecaseStatements {
    /// Statement lines without leading indentation.
    pub lines: Vec<String>,
}

fn format_sleep_seconds(ms: i64) -> String {
    let whole = ms / 1000;
    let frac = ms % 1000;
    if frac == 0 {
        return format!("{whole}.0");
    }
    let frac_str = format!("{frac:03}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{whole}.{trimmed}")
}

fn emit_simple_target_call(
    lines: &mut Vec<String>,
    sel: Option<&str>,
    step_type: &StepType,
    method: &str,
) {
    if let Some(s) = sel {
        lines.push(format!("sb.{method}({s}).await?;"));
    } else {
        lines.push(skipped(&format!("{} has no selector", step_type.as_str())));
    }
}

fn emit_select(lines: &mut Vec<String>, sel: Option<&str>, step: &Step) {
    let Some(s) = sel else {
        lines.push(skipped("select has no selector"));
        return;
    };
    if let Some(text) = step.text.as_deref()
        && !text.is_empty()
    {
        lines.push(format!(
            "sb.select_option_by_text({s}, {}).await?;",
            rust_str(text)
        ));
    } else if let Some(val) = step.value.as_deref()
        && !val.is_empty()
    {
        lines.push(format!(
            "sb.select_option_by_value({s}, {}).await?;",
            rust_str(val)
        ));
    } else if let Some(idx) = int_literal(step.index)
        && idx >= 0
    {
        lines.push(format!("sb.select_option_by_index({s}, {idx}).await?;"));
    } else {
        lines.push(skipped("select has no option"));
    }
}

fn emit_key_press(lines: &mut Vec<String>, sel: Option<&str>, step: &Step) {
    let resolved = step
        .key
        .as_deref()
        .and_then(|raw| selenium_key(raw).or_else(|| (raw.chars().count() == 1).then_some(raw)));
    if let Some(key) = resolved {
        let target = sel.unwrap_or("\"body\"");
        lines.push(format!("sb.send_keys({target}, {}).await?;", rust_str(key)));
    } else {
        let raw = step.key.as_deref().unwrap_or("");
        lines.push(skipped(&format!("key {} cannot be sent", rust_str(raw))));
    }
}

fn emit_change_or_set_value(lines: &mut Vec<String>, sel: Option<&str>, step: &Step) {
    let Some(s) = sel else {
        lines.push(skipped(&format!(
            "{} has no selector",
            step.step_type.as_str()
        )));
        return;
    };
    if step.step_type == StepType::Change && step.sensitive == Some(true) {
        let (variable, comment) = secret_note(step);
        lines.push(comment);
        lines.push(format!(
            "sb.type_text({s}, &std::env::var({}).unwrap_or_default()).await?;",
            rust_str(&variable)
        ));
    } else {
        let val = step.value.as_deref().unwrap_or("");
        lines.push(format!("sb.type_text({s}, {}).await?;", rust_str(val)));
    }
}

fn emit_set_files(lines: &mut Vec<String>, sel: Option<&str>, step: &Step) {
    let Some(s) = sel else {
        lines.push(skipped("setFiles has no selector"));
        return;
    };
    let paths = file_path_literals(step.names.as_deref());
    if let Some(first) = paths.first() {
        lines.push(format!("sb.choose_file({s}, {first}).await?;"));
    }
    if paths.len() > 1 {
        let extra = paths[1..].join(", ");
        lines.push(format!(
            "// additional selected files: {}",
            comment_text(&extra)
        ));
    }
}

/// Generates unindented `BaseCase` Rust statements for a single [`Step`].
#[must_use]
pub fn basecase_statements(step: &Step) -> BasecaseStatements {
    let mut lines = Vec::new();
    let sel = pick_selector(step).map(rust_str);
    let sel_ref = sel.as_deref();

    match &step.step_type {
        StepType::Navigate => match step.url.as_deref() {
            Some(url) if !url.is_empty() => {
                lines.push(format!("sb.open({}).await?;", rust_str(url)))
            }
            _ => lines.push(skipped("navigate has no url")),
        },
        StepType::Click => emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "click"),
        StepType::DoubleClick => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "double_click");
        }
        StepType::RightClick => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "context_click");
        }
        StepType::Hover => emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "hover"),
        StepType::ScrollIntoView => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "scroll_into_view");
        }
        StepType::Change | StepType::SetValue => {
            emit_change_or_set_value(&mut lines, sel_ref, step)
        }
        StepType::Select => emit_select(&mut lines, sel_ref, step),
        StepType::Check => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "check_if_unchecked");
        }
        StepType::Uncheck => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "uncheck_if_checked");
        }
        StepType::KeyPress => emit_key_press(&mut lines, sel_ref, step),
        StepType::SetFiles => emit_set_files(&mut lines, sel_ref, step),
        StepType::Scroll => match (int_literal(step.x), int_literal(step.y)) {
            (Some(x), Some(y)) => {
                let script = format!("window.scrollTo({x}, {y})");
                lines.push(format!("sb.execute_script({}).await?;", rust_str(&script)));
            }
            _ => lines.push(skipped("scroll has no numeric position")),
        },
        StepType::Viewport => match (int_literal(step.width), int_literal(step.height)) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                lines.push(format!("sb.set_window_size({w}, {h}).await?;"));
            }
            _ => lines.push(skipped("viewport has no size")),
        },
        StepType::WaitFor => {
            if let Some(s) = sel_ref {
                let method = if step.visible == Some(false) {
                    "wait_for_element_present"
                } else {
                    "wait_for_element_visible"
                };
                lines.push(format!("sb.{method}({s}, 10).await?;"));
            } else {
                lines.push(skipped("waitFor has no selector"));
            }
        }
        StepType::AssertText => {
            if let Some(s) = sel_ref {
                let text = step.text.as_deref().unwrap_or("");
                lines.push(format!("sb.assert_text({}, {s}).await?;", rust_str(text)));
            } else {
                lines.push(skipped("assertText has no selector"));
            }
        }
        StepType::AssertExactText => {
            if let Some(s) = sel_ref {
                let text = step.text.as_deref().unwrap_or("");
                lines.push(format!(
                    "sb.assert_exact_text({}, {s}).await?;",
                    rust_str(text)
                ));
            } else {
                lines.push(skipped("assertExactText has no selector"));
            }
        }
        StepType::AssertElement => {
            emit_simple_target_call(&mut lines, sel_ref, &step.step_type, "assert_element");
        }
        StepType::AssertTitle => {
            let text = step.text.as_deref().unwrap_or("");
            lines.push(format!("sb.assert_title({}).await?;", rust_str(text)));
        }
        StepType::AssertUrl => {
            let url = step.url.as_deref().unwrap_or("");
            lines.push(format!("sb.assert_url({}).await?;", rust_str(url)));
        }
        StepType::WaitForLoad => {
            lines.push(String::from("sb.wait_for_ready_state_complete().await?;"))
        }
        StepType::Sleep => match int_literal(step.duration_ms) {
            Some(ms) if ms >= 0 => {
                lines.push(format!("sb.sleep({}).await;", format_sleep_seconds(ms)));
            }
            _ => lines.push(skipped("sleep has no duration")),
        },
        StepType::Screenshot => {
            let path = step
                .value
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("screenshot.png");
            lines.push(format!("sb.save_screenshot({}).await?;", rust_str(path)));
        }
        StepType::Evaluate => match step.value.as_deref() {
            Some(script) if !script.is_empty() => {
                lines.push(format!("sb.execute_script({}).await?;", rust_str(script)));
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
        lines.push(String::from("sb.wait_for_ready_state_complete().await?;"));
    }

    BasecaseStatements { lines }
}

/// Generates a complete `BaseCase` Rust source file for `steps`.
#[must_use]
pub fn basecase_program(steps: &[Step], options: &ProgramOptions) -> String {
    let entry = options.entry.unwrap_or(Entry::Test);
    let mut body = String::new();
    for step in steps {
        for line in basecase_statements(step).lines {
            let _ = writeln!(body, "    {line}");
        }
    }
    let ident = fn_ident(options.name.as_deref().unwrap_or("recorded_test"));
    let head = entry_attribute(entry, &ident);
    format!(
        "use seleniumbase_rs::{{tokio, BaseCase, BrowserConfig}};\n\n\
         {head} -> Result<(), Box<dyn std::error::Error>> {{\n\
         \x20   let mut sb = BaseCase::new(BrowserConfig::default()).await?;\n\
         {body}\
         \x20   sb.quit().await?;\n\
         \x20   Ok(())\n\
         }}\n"
    )
}

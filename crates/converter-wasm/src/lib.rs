//! WebAssembly bindings exposing `seleniumbase-rs-converter` to JavaScript/TypeScript.

#![forbid(unsafe_code)]

use seleniumbase_rs_converter::{
    ConvertOptions, GenerateOptions, ProgramOptions, ReplayOptions, Step, basecase_program,
    basecase_statements, cdp_program, cdp_statements, comment_text, convert_script, detect_format,
    env_name, fn_ident, from_replay, generate_by_name, rust_str, test_ident, to_replay,
};
use serde_json::Value;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

fn js_err(message: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&message.to_string())
}

fn parse_optional_json<T: serde::de::DeserializeOwned + Default>(raw: &str) -> Result<T, JsValue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(trimmed).map_err(|err| js_err(format!("invalid options JSON: {err}")))
}

fn serialize_json<T: serde::Serialize>(value: &T) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|err| js_err(format!("JSON serialization failed: {err}")))
}

/// Detects the source test format (`"selenium-ide"`, `"playwright"`, `"puppeteer"`, `"python-sb"`).
#[wasm_bindgen]
pub fn detect_format_wasm(source: &str) -> String {
    detect_format(source).as_str().to_owned()
}

/// Converts a test script into JSON-serialized `ConvertResult`.
///
/// # Errors
///
/// Returns a JS error string if `options_json` is malformed or conversion fails.
#[wasm_bindgen]
pub fn convert_script_wasm(source: &str, options_json: &str) -> Result<String, JsValue> {
    let options: ConvertOptions = parse_optional_json(options_json)?;
    let result = convert_script(source, &options).map_err(js_err)?;
    serialize_json(&result)
}

/// Generates an `ExportedFile` JSON payload for `format` (`"cdp"`, `"basecase"`, `"devtools"`).
///
/// # Errors
///
/// Returns a JS error string if JSON inputs are invalid or `format` is unknown.
#[wasm_bindgen]
pub fn generate_code_wasm(
    format: &str,
    steps_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    let steps: Vec<Step> = serde_json::from_str(steps_json)
        .map_err(|err| js_err(format!("invalid steps JSON: {err}")))?;
    let options: GenerateOptions = parse_optional_json(options_json)?;
    let file = generate_by_name(format, &steps, &options).map_err(js_err)?;
    serialize_json(&file)
}

/// Generates a full `BaseCase` Rust source file from JSON-encoded `Step[]` and `ProgramOptions`.
///
/// # Errors
///
/// Returns a JS error string if `steps_json` or `options_json` cannot be decoded.
#[wasm_bindgen]
pub fn basecase_program_wasm(steps_json: &str, options_json: &str) -> Result<String, JsValue> {
    let steps: Vec<Step> = serde_json::from_str(steps_json)
        .map_err(|err| js_err(format!("invalid steps JSON: {err}")))?;
    let options: ProgramOptions = parse_optional_json(options_json)?;
    Ok(basecase_program(&steps, &options))
}

/// Generates unindented `BaseCase` statements JSON (`{ lines: string[] }`) for one `Step`.
///
/// # Errors
///
/// Returns a JS error string if `step_json` cannot be decoded.
#[wasm_bindgen]
pub fn basecase_statements_wasm(step_json: &str) -> Result<String, JsValue> {
    let step: Step = serde_json::from_str(step_json)
        .map_err(|err| js_err(format!("invalid step JSON: {err}")))?;
    serialize_json(&basecase_statements(&step))
}

/// Generates a full `sb_cdp` Rust source file from JSON-encoded `Step[]` and `ProgramOptions`.
///
/// # Errors
///
/// Returns a JS error string if `steps_json` or `options_json` cannot be decoded.
#[wasm_bindgen]
pub fn cdp_program_wasm(steps_json: &str, options_json: &str) -> Result<String, JsValue> {
    let steps: Vec<Step> = serde_json::from_str(steps_json)
        .map_err(|err| js_err(format!("invalid steps JSON: {err}")))?;
    let options: ProgramOptions = parse_optional_json(options_json)?;
    Ok(cdp_program(&steps, &options))
}

/// Generates unindented `sb_cdp` statements JSON (`{ lines, imports }`) for one `Step`.
///
/// # Errors
///
/// Returns a JS error string if `step_json` cannot be decoded.
#[wasm_bindgen]
pub fn cdp_statements_wasm(step_json: &str) -> Result<String, JsValue> {
    let step: Step = serde_json::from_str(step_json)
        .map_err(|err| js_err(format!("invalid step JSON: {err}")))?;
    serialize_json(&cdp_statements(&step))
}

/// Converts JSON-encoded `Step[]` and `ReplayOptions` into a `@puppeteer/replay` JSON string.
///
/// # Errors
///
/// Returns a JS error string if `steps_json` or `options_json` cannot be decoded.
#[wasm_bindgen]
pub fn to_replay_wasm(steps_json: &str, options_json: &str) -> Result<String, JsValue> {
    let steps: Vec<Step> = serde_json::from_str(steps_json)
        .map_err(|err| js_err(format!("invalid steps JSON: {err}")))?;
    let options: ReplayOptions = parse_optional_json(options_json)?;
    serialize_json(&to_replay(&steps, &options))
}

/// Parses a Chrome DevTools Recorder (`@puppeteer/replay`) JSON string into JSON-encoded `Step[]`.
///
/// # Errors
///
/// Returns a JS error string if `recording_json` is invalid JSON.
#[wasm_bindgen]
pub fn from_replay_wasm(recording_json: &str) -> Result<String, JsValue> {
    let value: Value = serde_json::from_str(recording_json)
        .map_err(|err| js_err(format!("invalid replay JSON: {err}")))?;
    serialize_json(&from_replay(&value))
}

/// Formats `s` as a safely escaped Rust string literal.
#[wasm_bindgen]
pub fn rust_str_wasm(s: &str) -> String {
    rust_str(s)
}

/// Formats `raw` as a `snake_case` Rust test identifier, using `fallback` when empty.
#[wasm_bindgen]
pub fn test_ident_wasm(raw: &str, fallback: &str) -> String {
    test_ident(raw, fallback)
}

/// Formats `s` as safe single-line `//` comment body text.
#[wasm_bindgen]
pub fn comment_text_wasm(s: &str) -> String {
    comment_text(s)
}

/// Formats `s` as a safe Rust function identifier.
#[wasm_bindgen]
pub fn fn_ident_wasm(s: &str) -> String {
    fn_ident(s)
}

/// Formats `s` as a `RECORDED_*` environment variable name.
#[wasm_bindgen]
pub fn env_name_wasm(s: &str) -> String {
    env_name(s)
}

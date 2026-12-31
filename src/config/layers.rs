//! Layered settings merging and per-key source provenance over `serde_json::Map`.
//!
//! The settings of a run come from up to four sources, each over the one before: the defaults,
//! the settings file, the `SB_*` variables, and explicit code (the pairs of `SettingsOverrides`,
//! or a plain assignment to the `Settings` that `load` returns). A source is read into a
//! [`Layer`], a JSON object with the settings it sets at the paths of serialized
//! [`Settings`] (`browser.proxy.server`, `session.grid.port`). Layers merge key by key so a
//! higher source wins for each setting it gives while preserving sibling settings and per-key
//! source provenance for error reporting.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
pub(crate) use serde_json::Value;

use crate::config::text::Inputs;
use crate::error::SeleniumBaseError;

/// Object map holding layered settings keyed by serialized field names.
pub(crate) type Dict = serde_json::Map<String, Value>;

type KeyFormatter = Arc<dyn Fn(&[String]) -> String + Send + Sync>;

/// Provenance metadata for one settings layer: source name and key formatter.
#[derive(Clone)]
pub(crate) struct SourceMeta {
    pub(crate) name: String,
    formatter: Option<KeyFormatter>,
}

impl fmt::Debug for SourceMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceMeta")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl SourceMeta {
    /// Creates source metadata with the given human-readable `name`.
    pub(crate) fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            formatter: None,
        }
    }

    /// Attaches a custom path-to-source-key formatter for error messages.
    pub(crate) fn with_interpolater(
        mut self,
        formatter: impl Fn(&[String]) -> String + Send + Sync + 'static,
    ) -> Self {
        self.formatter = Some(Arc::new(formatter));
        self
    }

    /// Formats a dotted field `path` as this source writes it.
    pub(crate) fn interpolate(&self, path: &[String]) -> String {
        match &self.formatter {
            Some(formatter) => formatter(path),
            None => path.join("."),
        }
    }
}

/// Deserialization or post-processing error from extracting merged [`Layer`]s.
#[derive(Debug)]
pub(crate) struct LayerError {
    pub(crate) path: Vec<String>,
    pub(crate) message: String,
    pub(crate) metadata: Option<SourceMeta>,
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&describe(self))
    }
}

impl std::error::Error for LayerError {}

/// Something wrong with the settings, and where it came from.
#[derive(Debug)]
pub struct SettingsProblem {
    /// The settings file, an `SB_*` variable, or `validation` or `plugins` for a check of the
    /// result.
    pub source: String,
    /// What is wrong.
    pub error: SeleniumBaseError,
}

/// The settings one source gives, as a dictionary at the paths of the serialized [`Settings`],
/// and what the source is called in an error.
#[derive(Clone)]
pub(crate) struct Layer {
    metadata: SourceMeta,
    dict: Dict,
    /// The variables the source gave that no path holds by itself, to be worked out when the
    /// layers are merged.
    inputs: Inputs,
}

impl Layer {
    /// A layer named by `metadata` with the settings in `dict`.
    pub(crate) fn new(metadata: SourceMeta, dict: Dict) -> Self {
        Self {
            metadata,
            dict,
            inputs: Inputs::default(),
        }
    }

    /// This layer with the variables `inputs` that the source gave.
    pub(crate) fn with_inputs(mut self, inputs: Inputs) -> Self {
        self.inputs = inputs;
        self
    }

    /// The layer of the defaults: no setting, so that every group takes its `Default`.
    pub(crate) fn defaults() -> Self {
        Self::new(SourceMeta::named("defaults"), Dict::new())
    }

    /// Serializes `value` as one layer named `source`.
    pub(crate) fn from_serializable<T: Serialize>(
        source: &'static str,
        value: &T,
    ) -> Result<Self, SeleniumBaseError> {
        match serde_json::to_value(value).map_err(unserializable)? {
            Value::Object(dict) => Ok(Self::new(SourceMeta::named(source), dict)),
            other => Err(SeleniumBaseError::invalid_config(format!(
                "the settings serialize as {}, not as a table",
                value_kind(&other)
            ))),
        }
    }

    /// Forgets the setting at `path`, or the nearest table above it that holds one, so that a
    /// value that was refused is left out of the next extraction. `false` when nothing at or
    /// above `path` is in the layer.
    pub(crate) fn forget(&mut self, path: &[String]) -> bool {
        (1..=path.len())
            .rev()
            .any(|len| forget_at(&mut self.dict, &path[..len]))
    }

    /// The setting at `path`, when it is a string.
    pub(crate) fn text_at(&self, path: &[String]) -> Option<&str> {
        let (last, parents) = path.split_last()?;
        let mut dict = &self.dict;
        for key in parents {
            dict = dict.get(key)?.as_object()?;
        }
        dict.get(last)?.as_str()
    }

    /// Whether the layer holds no setting.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.dict.is_empty()
    }
}

/// A setting that a source refused, and the row of the option table it belongs to. The
/// problems of all sources are listed in the order of the rows, whichever source gave each.
pub(crate) struct Refused {
    /// The index of the row in the option table; the rows run in table order.
    pub(crate) row: usize,
    /// What is wrong and where it came from.
    pub(crate) problem: SettingsProblem,
}

/// Merges `layers`, extracts `T`, and lets `finish` post-process it with merged variable inputs.
pub(crate) fn extract_with<T: DeserializeOwned>(
    layers: &[&Layer],
    finish: impl FnOnce(&mut T, &Inputs) -> Result<(), SeleniumBaseError>,
) -> Result<T, Box<LayerError>> {
    let mut merged = Dict::new();
    let mut origins: BTreeMap<Vec<&str>, &SourceMeta> = BTreeMap::new();
    let mut inputs = Inputs::default();
    let mut prefix = Vec::new();
    for layer in layers {
        inputs.lay(&layer.inputs);
        merge_with_origins(
            &mut merged,
            &layer.dict,
            &mut origins,
            &layer.metadata,
            &mut prefix,
        );
    }
    let root = Value::Object(merged);
    let mut value: T = match T::deserialize(&root) {
        Ok(value) => value,
        Err(root_err) => {
            let merged_ref = root.as_object().unwrap_or(&EMPTY_DICT);
            let (path, message) = locate_error::<T>(merged_ref, &root_err);
            let fallback = layers.last().map(|layer| &layer.metadata);
            let metadata = lookup_origin(&origins, &path).or(fallback).cloned();
            return Err(Box::new(LayerError {
                path,
                message,
                metadata,
            }));
        }
    };
    finish(&mut value, &inputs).map_err(|error| {
        Box::new(LayerError {
            path: Vec::new(),
            message: format!("{error:#}"),
            metadata: None,
        })
    })?;
    Ok(value)
}

/// Constructs a single-entry layer for probing `path` with `candidate`.
pub(crate) fn probe_layer(path: &str, candidate: Value) -> Layer {
    let mut dict = Dict::new();
    put(&mut dict, path, candidate);
    Layer::new(SourceMeta::named("probe"), dict)
}

/// Formats a [`LayerError`] naming its source, the key as that source writes it, and the reason.
pub(crate) fn describe(error: &LayerError) -> String {
    match &error.metadata {
        Some(metadata) if !error.path.is_empty() => {
            let key = metadata.interpolate(&error.path);
            format!("{}: {key}: {}", metadata.name, error.message)
        }
        Some(metadata) => format!("{}: {}", metadata.name, error.message),
        None => error.message.to_owned(),
    }
}

/// Looks up dotted `path` (`browser.proxy.server`) inside a serialized JSON value.
pub(crate) fn value_at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for segment in path.split('.') {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

/// Sets `path` (`browser.proxy.server`) in `dict` to `value`, making the tables on the way.
/// A value already at `path` is replaced; the tables beside it are kept.
pub(crate) fn put(dict: &mut Dict, path: &str, value: Value) {
    match path.split_once('.') {
        None => {
            dict.insert(path.to_owned(), value);
        }
        Some((head, rest)) => {
            let slot = dict
                .entry(head.to_owned())
                .or_insert_with(|| Value::Object(Dict::new()));
            if !slot.is_object() {
                *slot = Value::Object(Dict::new());
            }
            if let Value::Object(inner) = slot {
                put(inner, rest, value);
            }
        }
    }
}

/// Lays `over` on `dict`, key by key: two tables are merged, anything else is replaced.
pub(crate) fn merge_into(dict: &mut Dict, over: Dict) {
    for (key, value) in over {
        match (dict.get_mut(&key), value) {
            (Some(Value::Object(below)), Value::Object(above)) => merge_into(below, above),
            (_, value) => {
                dict.insert(key, value);
            }
        }
    }
}

/// The value that stands for "nothing", which an `Option` reads as `None`.
pub(crate) fn nothing() -> Value {
    Value::Null
}

/// A boolean value.
pub(crate) fn flag(on: bool) -> Value {
    Value::Bool(on)
}

/// An empty list.
pub(crate) fn no_items() -> Value {
    Value::Array(Vec::new())
}

static EMPTY_DICT: std::sync::LazyLock<Dict> = std::sync::LazyLock::new(Dict::new);

fn merge_with_origins<'a>(
    target: &mut Dict,
    over: &'a Dict,
    origins: &mut BTreeMap<Vec<&'a str>, &'a SourceMeta>,
    meta: &'a SourceMeta,
    prefix: &mut Vec<&'a str>,
) {
    for (key, value) in over {
        prefix.push(key.as_str());
        origins.insert(prefix.clone(), meta);
        match (target.get_mut(key), value) {
            (Some(Value::Object(below)), Value::Object(above)) => {
                merge_with_origins(below, above, origins, meta, prefix);
            }
            (_, Value::Object(above)) => {
                let mut fresh = Dict::new();
                merge_with_origins(&mut fresh, above, origins, meta, prefix);
                target.insert(key.to_owned(), Value::Object(fresh));
            }
            (_, value) => {
                target.insert(key.to_owned(), value.clone());
            }
        }
        prefix.pop();
    }
}

fn lookup_origin<'a>(
    origins: &BTreeMap<Vec<&'a str>, &'a SourceMeta>,
    path: &[String],
) -> Option<&'a SourceMeta> {
    let borrowed: Vec<&str> = path.iter().map(String::as_str).collect();
    (1..=borrowed.len())
        .rev()
        .find_map(|len| origins.get(&borrowed[..len]).copied())
}

fn wrap_at_path(path: &[&str], value: Value) -> Value {
    path.iter().rev().fold(value, |acc, key| {
        let mut map = Dict::new();
        map.insert((*key).to_owned(), acc);
        Value::Object(map)
    })
}

fn locate_error<T: DeserializeOwned>(
    merged: &Dict,
    root_err: &serde_json::Error,
) -> (Vec<String>, String) {
    let mut prefix: Vec<&str> = Vec::new();
    let mut current = merged;
    let mut message = root_err.to_string();
    loop {
        let mut narrowed: Option<(&str, &Value, String)> = None;
        for (key, child) in current {
            prefix.push(key.as_str());
            let probe = wrap_at_path(&prefix, child.clone());
            prefix.pop();
            if let Err(err) = serde_json::from_value::<T>(probe) {
                let text = err.to_string();
                if !text.starts_with("missing field") {
                    narrowed = Some((key.as_str(), child, text));
                    break;
                }
            }
        }
        let Some((key, child, err_text)) = narrowed else {
            break;
        };
        prefix.push(key);
        message = err_text;
        match child {
            Value::Object(sub) if !sub.is_empty() => current = sub,
            _ => break,
        }
    }
    (prefix.into_iter().map(str::to_owned).collect(), message)
}

fn forget_at(dict: &mut Dict, path: &[String]) -> bool {
    match path {
        [] => false,
        [last] => dict.remove(last).is_some(),
        [head, rest @ ..] => {
            let Some(Value::Object(inner)) = dict.get_mut(head) else {
                return false;
            };
            let removed = forget_at(inner, rest);
            if removed && inner.is_empty() {
                dict.remove(head);
            }
            removed
        }
    }
}

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "a table",
    }
}

fn unserializable(error: serde_json::Error) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!("the settings cannot be layered: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Value {
        Value::String(value.to_owned())
    }

    #[test]
    fn a_path_makes_the_tables_on_the_way_and_keeps_the_ones_beside_it() {
        let mut dict = Dict::new();
        put(&mut dict, "browser.proxy.server", text("a"));
        put(&mut dict, "browser.proxy.pac_url", text("b"));
        put(&mut dict, "browser.lang", text("fr"));
        let browser = dict
            .get("browser")
            .and_then(Value::as_object)
            .expect("a table");
        assert_eq!(browser.len(), 2);
        let proxy = browser
            .get("proxy")
            .and_then(Value::as_object)
            .expect("a table");
        assert_eq!(proxy.len(), 2);
        // A whole table written over its parts replaces them.
        put(&mut dict, "browser.proxy", text("whole"));
        let browser = dict
            .get("browser")
            .and_then(Value::as_object)
            .expect("a table");
        assert_eq!(browser.get("proxy").and_then(Value::as_str), Some("whole"));
    }

    #[test]
    fn a_higher_layer_wins_key_by_key_and_leaves_the_rest() {
        let mut low = Dict::new();
        put(&mut low, "browser.window_size.width", Value::from(800_u32));
        put(&mut low, "browser.window_size.height", Value::from(600_u32));
        let mut high = Dict::new();
        put(
            &mut high,
            "browser.window_size.width",
            Value::from(1024_u32),
        );
        merge_into(&mut low, high);
        let size = low
            .get("browser")
            .and_then(Value::as_object)
            .and_then(|browser| browser.get("window_size"))
            .and_then(Value::as_object)
            .expect("a table");
        assert_eq!(size.get("width").and_then(Value::as_u64), Some(1024));
        assert_eq!(size.get("height").and_then(Value::as_u64), Some(600));
    }

    #[test]
    fn the_inputs_of_a_higher_layer_replace_the_lower_ones_variable_by_variable() {
        use crate::config::text::Given;
        let given = |text: &str| Given::Text(text.to_owned());
        let mut inputs = Inputs::default();
        inputs.give("SB_XVFB", given("true"));
        inputs.give("SB_XVFB_METRICS", given("800,600"));
        let mut over = Inputs::default();
        over.give("SB_XVFB_METRICS", given("1920,1080"));
        over.give("SB_CHROMIUM_ARG", Given::Items(vec!["--a".to_owned()]));
        inputs.lay(&over);
        // A variable the higher layer leaves alone is the lower layer's.
        assert_eq!(inputs.get("SB_XVFB"), Some(&given("true")));
        assert_eq!(inputs.get("SB_XVFB_METRICS"), Some(&given("1920,1080")));
        assert_eq!(
            inputs.get("SB_CHROMIUM_ARG"),
            Some(&Given::Items(vec!["--a".to_owned()]))
        );
        assert_eq!(inputs.get("SB_DISABLE_FEATURES"), None);
    }

    #[test]
    fn a_refused_key_is_forgotten_with_the_table_that_it_leaves_empty() {
        let mut dict = Dict::new();
        put(&mut dict, "run.demo_mode", text("later"));
        let mut layer = Layer::new(SourceMeta::named("test"), dict);
        assert!(layer.forget(&["run".to_owned(), "demo_mode".to_owned()]));
        assert!(layer.is_empty());
        assert!(!layer.forget(&["run".to_owned(), "demo_mode".to_owned()]));
    }
}

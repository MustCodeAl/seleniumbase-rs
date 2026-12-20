//! Persistent driver launch aliases (`<config_dir>/driver_aliases.toml`) and
//! `sbrs drivers alias {set, list, show, remove, env}`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use seleniumbase_rs::SeleniumBaseError;
use serde_json::{Value, json};

use super::DriverPaths;
use super::config::{
    load_text_store, quote_toml, save_text_store, strip_toml_comment, unquote_toml,
};

/// A saved driver launch preset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DriverAlias {
    pub(crate) driver: String,
    pub(crate) port: Option<u16>,
    pub(crate) flags: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
}

impl DriverAlias {
    fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("driver".to_owned(), json!(self.driver));
        if let Some(port) = self.port {
            obj.insert("port".to_owned(), json!(port));
        }
        if !self.flags.is_empty() {
            obj.insert("flags".to_owned(), json!(self.flags));
        }
        if !self.env.is_empty() {
            obj.insert("env".to_owned(), json!(self.env));
        }
        Value::Object(obj)
    }
}

/// Collection of driver aliases stored in `driver_aliases.toml`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AliasStore {
    pub(crate) aliases: BTreeMap<String, DriverAlias>,
}

impl AliasStore {
    pub(crate) fn load(path: &Path) -> Result<Self, SeleniumBaseError> {
        load_text_store(path, Self::parse)
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        save_text_store(path, &self.render())
    }

    pub(crate) fn parse(text: &str) -> Result<Self, SeleniumBaseError> {
        let mut store = Self::default();
        let mut current: Option<String> = None;
        let mut in_env = false;
        for (idx, raw) in text.lines().enumerate() {
            let line = strip_toml_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(sec) = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .map(str::trim)
            {
                if let Some(rest) = sec.strip_prefix("aliases.") {
                    if let Some(name) = rest.strip_suffix(".env") {
                        current = Some(name.to_owned());
                        in_env = true;
                    } else {
                        current = Some(rest.to_owned());
                        in_env = false;
                        store
                            .aliases
                            .entry(rest.to_owned())
                            .or_insert_with(|| DriverAlias {
                                driver: String::new(),
                                port: None,
                                flags: Vec::new(),
                                env: BTreeMap::new(),
                            });
                    }
                }
                continue;
            }
            let Some(name) = current.as_deref() else {
                continue;
            };
            let Some((key, val)) = line.split_once('=') else {
                return Err(SeleniumBaseError::parse(
                    "driver_aliases.toml",
                    format!("line {}: expected `key = value`", idx + 1),
                ));
            };
            let key = key.trim();
            let val = val.trim();
            let entry = store
                .aliases
                .entry(name.to_owned())
                .or_insert_with(|| DriverAlias {
                    driver: String::new(),
                    port: None,
                    flags: Vec::new(),
                    env: BTreeMap::new(),
                });
            if in_env {
                let s = unquote_toml(val).ok_or_else(|| {
                    SeleniumBaseError::parse(
                        "driver_aliases.toml",
                        format!("line {}: invalid env string", idx + 1),
                    )
                })?;
                entry.env.insert(key.to_owned(), s);
                continue;
            }
            match key {
                "driver" => {
                    entry.driver = unquote_toml(val).ok_or_else(|| {
                        SeleniumBaseError::parse(
                            "driver_aliases.toml",
                            format!("line {}: invalid driver string", idx + 1),
                        )
                    })?;
                }
                "port" => {
                    let port: u16 = val.parse().map_err(|e| {
                        SeleniumBaseError::parse(
                            val,
                            format!("line {}: invalid port `{val}`", idx + 1),
                        )
                        .with_source(e)
                    })?;
                    entry.port = Some(port);
                }
                "flags" => {
                    entry.flags = parse_toml_string_array(val).ok_or_else(|| {
                        SeleniumBaseError::parse(
                            "driver_aliases.toml",
                            format!("line {}: invalid flags array", idx + 1),
                        )
                    })?;
                }
                _ => {}
            }
        }
        Ok(store)
    }

    pub(crate) fn render(&self) -> String {
        let mut blocks = Vec::new();
        for (name, alias) in &self.aliases {
            let mut lines = vec![format!("[aliases.{name}]")];
            lines.push(format!("driver = {}", quote_toml(&alias.driver)));
            if let Some(port) = alias.port {
                lines.push(format!("port = {port}"));
            }
            if !alias.flags.is_empty() {
                let items: Vec<String> = alias.flags.iter().map(|f| quote_toml(f)).collect();
                lines.push(format!("flags = [{}]", items.join(", ")));
            }
            if !alias.env.is_empty() {
                lines.push(format!("[aliases.{name}.env]"));
                for (k, v) in &alias.env {
                    lines.push(format!("{k} = {}", quote_toml(v)));
                }
            }
            blocks.push(lines.join("\n"));
        }
        if blocks.is_empty() {
            String::new()
        } else {
            let mut out = blocks.join("\n\n");
            out.push('\n');
            out
        }
    }
}

fn parse_toml_string_array(raw: &str) -> Option<Vec<String>> {
    let inner = raw.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    let mut escaped = false;
    for (i, b) in inner.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quote && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'"' {
            in_quote = !in_quote;
            continue;
        }
        if b == b',' && !in_quote {
            let part = inner[start..i].trim();
            if !part.is_empty() {
                items.push(unquote_toml(part)?);
            }
            start = i + 1;
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(unquote_toml(tail)?);
    }
    Some(items)
}

fn validate_alias_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "invalid alias name `{name}`: use ASCII letters, digits, `-`, or `_`"
        ));
    }
    Ok(())
}

/// Runs `sbrs drivers alias {set, list, show, remove, env}`.
pub(crate) fn run_alias(
    sub: &crate::DriversAliasCommand,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let store_path = paths.config_dir.join("driver_aliases.toml");
    let mut store = AliasStore::load(&store_path)?;
    match sub {
        crate::DriversAliasCommand::Set {
            name,
            driver,
            port,
            env,
            flags,
        } => {
            validate_alias_name(name)?;
            let mut env_map = BTreeMap::new();
            for pair in env {
                let Some((k, v)) = pair.split_once('=') else {
                    return Err(format!("invalid --env `{pair}`; expected KEY=VALUE").into());
                };
                env_map.insert(k.to_owned(), v.to_owned());
            }
            store.aliases.insert(
                name.clone(),
                DriverAlias {
                    driver: driver.clone(),
                    port: *port,
                    flags: flags.clone(),
                    env: env_map,
                },
            );
            store.save(&store_path)?;
            writeln!(out, "Saved alias `{name}` in {}", store_path.display())?;
        }
        crate::DriversAliasCommand::List { json } => {
            if *json {
                let mut map = serde_json::Map::new();
                for (k, v) in &store.aliases {
                    map.insert(k.clone(), v.to_json());
                }
                writeln!(
                    out,
                    "{}",
                    serde_json::to_string_pretty(&Value::Object(map))?
                )?;
            } else if store.aliases.is_empty() {
                writeln!(out, "(no driver aliases in {})", store_path.display())?;
            } else {
                for (name, alias) in &store.aliases {
                    let port_txt = alias
                        .port
                        .map_or_else(String::new, |p| format!(" port={p}"));
                    writeln!(out, "{name}: driver={}{port_txt}", alias.driver)?;
                }
            }
        }
        crate::DriversAliasCommand::Show { name } => {
            let alias = store
                .aliases
                .get(name)
                .ok_or_else(|| format!("unknown driver alias `{name}`"))?;
            writeln!(out, "{}", serde_json::to_string_pretty(&alias.to_json())?)?;
        }
        crate::DriversAliasCommand::Remove { name } => {
            if store.aliases.remove(name).is_some() {
                store.save(&store_path)?;
                writeln!(out, "Removed alias `{name}`")?;
            } else {
                return Err(format!("unknown driver alias `{name}`").into());
            }
        }
        crate::DriversAliasCommand::Env { name } => {
            let alias = store
                .aliases
                .get(name)
                .ok_or_else(|| format!("unknown driver alias `{name}`"))?;
            for (k, v) in &alias.env {
                writeln!(out, "export {k}={}", quote_toml(v))?;
            }
        }
    }
    Ok(())
}

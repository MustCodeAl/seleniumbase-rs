//! Typed readers for the text of an option.
//!
//! An `SB_*` variable, a flag of `sbrs` and a flat key of the settings file all give the
//! value of an option as text. This module turns that text into the typed field of
//! `Settings` the option table names (`browser.window_size`,
//! `session.grid.port`, ...), so that a value is refused in one place, when it is read, and
//! says which variable it came from.
//!
//! [`OptionValue`] reads the options whose text is the value of one field. The functions
//! below it read the options that are derived: several of them write one field
//! (`xvfb` and `xvfb_metrics` make `browser.virtual_display`), or one of them writes two
//! (`chromium_arg` fills `browser.chromium.args` and `browser.chromium.disable_features`).
//! Each takes the text of one variable and writes the field; within one source the rows of
//! the option table run in table order, and a higher source runs after a lower one, so the
//! higher source wins. The variables of [`REPLAYED`], which write one setting together, are
//! the exception: a source keeps their text and `replay` reads them once the sources are
//! merged, the one nearest the top deciding each variable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};

use crate::base::config::{Browser, DriverMode, split_extension_dirs};
use crate::base::options::{
    BrowserSettings, CapabilityOverrides, CdpEventCapture, DeviceMetrics, DriverVersion,
    ExtensionArchive, FirefoxOptions, GridProtocol, LocaleCode, PageLoadStrategy, ProxyBypassList,
    ProxyPreset, ReuseClass, SessionSettings, VirtualDisplay, WindowPosition, WindowSize,
};
use crate::error::SeleniumBaseError;

/// A list of Chromium switches, written in a settings file either as a comma-separated
/// string or as an array.
///
/// A string (and the variable `SB_CHROMIUM_ARG`, and the flag `--chromium-arg`) is split at
/// the commas, as Python SeleniumBase splits it. The items of an array are kept as they are,
/// so a switch whose value holds a comma needs the array form.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::config::browser_options::ArgList;
///
/// let text = ArgList::from_text("--mute-audio, lang=fr");
/// assert_eq!(text.items(), ["--mute-audio", "lang=fr"]);
///
/// let array: ArgList = serde_json::from_str(r#"["--host-resolver-rules=MAP a b,EXCLUDE c"]"#)?;
/// assert_eq!(array.items(), ["--host-resolver-rules=MAP a b,EXCLUDE c"]);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ArgList(Vec<String>);

impl ArgList {
    /// The items of `text`, split at the commas, trimmed, without the empty ones.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self(
            text.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    /// The items, in the order they were written.
    #[must_use]
    pub fn items(&self) -> &[String] {
        &self.0
    }

    /// Whether the list has no item.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for ArgList {
    fn from(text: &str) -> Self {
        Self::from_text(text)
    }
}

impl From<Vec<String>> for ArgList {
    fn from(items: Vec<String>) -> Self {
        Self(items)
    }
}

impl<'de> Deserialize<'de> for ArgList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Text(String),
            Items(Vec<String>),
        }
        Ok(match Written::deserialize(deserializer)? {
            Written::Text(text) => Self::from_text(&text),
            Written::Items(items) => Self(
                items
                    .into_iter()
                    .map(|item| item.trim().to_owned())
                    .filter(|item| !item.is_empty())
                    .collect(),
            ),
        })
    }
}

pub(crate) use crate::base::env_read::parse_bool;

/// What a source gave for a variable of [`Inputs`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Given {
    /// The text of the variable, or of the flat key of a settings file.
    Text(String),
    /// The items of the array form of a flat key of a settings file
    /// (`chromium_arg = ["--a", "--b"]`).
    Items(Vec<String>),
}

/// The variables that no path of the settings holds by itself, as the layers gave them.
///
/// A setting that two variables write together (the virtual display and its size, the
/// DevTools events of every session and of the undetected ones, the Chromium switches and
/// the features they name) cannot be read one source at a time: half of it may come from the
/// file and half from the environment, and what a source's half shows in the settings (a size
/// with no display) may be nothing. So each source keeps the variables it gave, as it was
/// given, the source nearest the top that gives a variable decides it, and the setting is
/// worked out from the variables of all the sources once the layers are merged
/// (`replay`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Inputs {
    given: BTreeMap<&'static str, Given>,
}

impl Inputs {
    /// Records what a source gave for `variable`; a later record replaces an earlier one.
    pub(crate) fn give(&mut self, variable: &'static str, given: Given) {
        self.given.insert(variable, given);
    }

    /// What the layers gave for `variable`, if anything.
    pub(crate) fn get(&self, variable: &str) -> Option<&Given> {
        self.given.get(variable)
    }

    /// The inputs `over` laid over these: for each variable `over` gives, its value replaces
    /// ours.
    pub(crate) fn lay(&mut self, over: &Self) {
        for (variable, given) in &over.given {
            self.given.insert(variable, given.clone());
        }
    }
}

/// How an option's text is written into a `Settings` field.
pub(crate) trait OptionValue {
    /// Reads `text`, the value of the variable `name`.
    fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError>;
}

impl OptionValue for bool {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = parse_bool(text)?;
        Ok(())
    }
}

impl OptionValue for String {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        text.clone_into(self);
        Ok(())
    }
}

impl OptionValue for Option<String> {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = Some(text.to_owned());
        Ok(())
    }
}

impl OptionValue for Option<PathBuf> {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = Some(PathBuf::from(text));
        Ok(())
    }
}

/// The folders of `SB_EXTENSION_DIR`, separated by commas.
impl OptionValue for Vec<PathBuf> {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = split_extension_dirs(text);
        Ok(())
    }
}

/// The archives of `SB_EXTENSION_ZIP`, separated by commas.
impl OptionValue for Vec<ExtensionArchive> {
    fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = ExtensionArchive::parse_list(text)?;
        Ok(())
    }
}

fn parse_number<T>(name: &str, text: &str) -> Result<T, SeleniumBaseError>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    text.parse().map_err(|error| {
        SeleniumBaseError::invalid_config(format!("{name}: {error:#}")).with_source(error)
    })
}

fn parse_seconds(name: &str, text: &str) -> Result<f64, SeleniumBaseError> {
    match text.trim().parse::<f64>() {
        Ok(seconds) if seconds.is_finite() && seconds >= 0.0 => Ok(seconds),
        _ => Err(SeleniumBaseError::invalid_config(format!(
            "{name}: expected a number of seconds, 0 or more, not '{text}'"
        ))),
    }
}

macro_rules! number_values {
    ($($t:ty),+ $(,)?) => {$(
        impl OptionValue for Option<$t> {
            fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError> {
                *self = Some(parse_number(name, text.trim())?);
                Ok(())
            }
        }
    )+};
}

number_values!(u16, u32, u64, usize);

impl OptionValue for u32 {
    fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = parse_number(name, text.trim())?;
        Ok(())
    }
}

impl OptionValue for f64 {
    fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = parse_seconds(name, text)?;
        Ok(())
    }
}

impl OptionValue for Option<f64> {
    fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        *self = Some(parse_seconds(name, text)?);
        Ok(())
    }
}

impl OptionValue for Option<Duration> {
    fn assign(&mut self, name: &str, text: &str) -> Result<(), SeleniumBaseError> {
        let seconds = parse_seconds(name, text)?;
        *self = Some(Duration::try_from_secs_f64(seconds).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "{name}: expected a number of seconds, 0 or more, not '{text}'"
            ))
            .with_source(error)
        })?);
        Ok(())
    }
}

/// Fields whose text is the name or the notation of a typed value: the type reads it with
/// [`FromStr`](std::str::FromStr), as the Python command line writes it (`"1280,720"`,
/// `"eager"`, `"firefox"`).
macro_rules! from_text {
    ($($t:ty),+ $(,)?) => {$(
        impl OptionValue for $t {
            fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
                *self = text.parse::<$t>()?;
                Ok(())
            }
        }

        impl OptionValue for Option<$t> {
            fn assign(&mut self, _name: &str, text: &str) -> Result<(), SeleniumBaseError> {
                *self = Some(text.parse::<$t>()?);
                Ok(())
            }
        }
    )+};
}

from_text!(
    Browser,
    DriverMode,
    DeviceMetrics,
    DriverVersion,
    GridProtocol,
    PageLoadStrategy,
    ProxyBypassList,
    ProxyPreset,
    WindowPosition,
    WindowSize,
);

/// The items of a comma-separated list, trimmed, without the empty ones.
pub(crate) fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

/// `SB_LOCALE_CODE`: a language code such as `fr` or `ar_eg`, written the way Chrome reads it
/// (`ar-EG`). It is the browser's language, as `SB_LOCALE` is.
pub(crate) fn locale_code(
    browser: &mut BrowserSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    browser.lang = Some(text.parse::<LocaleCode>()?.as_str().to_owned());
    Ok(())
}

/// `SB_XVFB`: on opens a virtual display of the size already asked for, else of the default
/// size; off closes it. The size comes from `SB_XVFB_METRICS` ([`xvfb_metrics`]), which
/// `replay` reads after this variable, whichever source gave each.
pub(crate) fn xvfb(browser: &mut BrowserSettings, text: &str) -> Result<(), SeleniumBaseError> {
    if !parse_bool(text)? {
        browser.virtual_display = None;
    } else if browser.virtual_display.is_none() {
        browser.virtual_display = Some(VirtualDisplay::default());
    }
    Ok(())
}

/// `SB_XVFB_METRICS`: the size of the virtual display. It is checked always and used when the
/// display is on; a size with no display asked for opens none.
pub(crate) fn xvfb_metrics(
    browser: &mut BrowserSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let display = text.parse::<VirtualDisplay>()?;
    if browser.virtual_display.is_some() {
        browser.virtual_display = Some(display);
    }
    Ok(())
}

/// `SB_REMOTE_DEBUG`: on opens Chrome's remote debugger on the default port, or on another
/// one when that one is busy; off closes it.
pub(crate) fn remote_debug(
    browser: &mut BrowserSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let on = parse_bool(text)?;
    browser.debugging_port = on.then_some(crate::base::options::DEFAULT_REMOTE_DEBUG_PORT);
    browser.debugging_any_port = on;
    Ok(())
}

/// Adds the items of a `chromium_arg` list to `browser`: each item is one switch, written with
/// its leading `--`, and a `disable-features=` item joins the features to disable. The
/// switches replace the earlier ones; the features are added to the earlier ones.
///
/// An item is not split at commas here, which is what the array form of the settings file is
/// for; [`chromium_arg`] splits the text of a variable.
pub(crate) fn add_chromium_items(browser: &mut BrowserSettings, items: &[String]) {
    browser.chromium.args.clear();
    let mut features = Vec::new();
    for item in items.iter().map(|item| item.trim()) {
        if item.len() < 3 {
            continue;
        }
        let switch = item.trim_start_matches('-');
        if let Some(feature) = switch.strip_prefix("disable-features=") {
            let feature = feature.trim();
            if !feature.is_empty() {
                features.push(feature.to_owned());
            }
        } else if !switch.is_empty() {
            browser.chromium.args.push(format!("--{switch}"));
        }
    }
    add_disable_features(browser, features);
}

/// `SB_CHROMIUM_ARG`: extra Chromium switches, separated by commas.
pub(crate) fn chromium_arg(
    browser: &mut BrowserSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let items = ArgList::from_text(text);
    add_chromium_items(browser, items.items());
    Ok(())
}

/// Adds `features` to the Chromium features to switch off, once each.
fn add_disable_features(browser: &mut BrowserSettings, features: Vec<String>) {
    for feature in features {
        if !browser.chromium.disable_features.contains(&feature) {
            browser.chromium.disable_features.push(feature);
        }
    }
}

/// `SB_DISABLE_FEATURES`: Chromium features to switch off, separated by commas. They are added
/// to the earlier ones, those that the items of `SB_CHROMIUM_ARG` named; `replay` clears the
/// features first when the variable is given, so that its list replaces a lower source's.
pub(crate) fn disable_features(
    browser: &mut BrowserSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    add_disable_features(browser, list(text).map(str::to_owned).collect());
    Ok(())
}

/// `SB_REUSE_CLASS_SESSION`: on shares a browser among the tests of one Rust module.
pub(crate) fn reuse_class(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    session.reuse_class = parse_bool(text)?.then_some(ReuseClass::TestModule);
    Ok(())
}

/// `SB_CAP_FILE`: the capabilities in a JSON file, laid over the ones already asked for.
pub(crate) fn cap_file(session: &mut SessionSettings, text: &str) -> Result<(), SeleniumBaseError> {
    let capabilities = CapabilityOverrides::from_file(Path::new(text))?;
    session.capabilities.merge(&capabilities);
    Ok(())
}

/// `SB_CAP_STRING`: the capabilities in a JSON object, laid over the ones already asked for
/// (the table reads it after the file, so it wins over it within one source).
pub(crate) fn cap_string(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    session
        .capabilities
        .merge(&CapabilityOverrides::from_text(text)?);
    Ok(())
}

/// `SB_FIREFOX_ARG`: Firefox arguments, separated by commas. They replace the earlier
/// arguments and keep the preferences.
pub(crate) fn firefox_arg(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let mut firefox = FirefoxOptions::default();
    firefox.add_args(text)?;
    for (name, value) in session.firefox.preferences() {
        firefox.set_preference(name.clone(), value.clone());
    }
    session.firefox = firefox;
    Ok(())
}

/// `SB_FIREFOX_PREF`: Firefox preferences as `NAME:VALUE`, separated by commas. They replace
/// the earlier preferences and keep the arguments.
pub(crate) fn firefox_pref(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let mut firefox = FirefoxOptions::default();
    for arg in session.firefox.args() {
        firefox.add_arg(arg)?;
    }
    firefox.add_preferences(text)?;
    session.firefox = firefox;
    Ok(())
}

/// `SB_LOG_CDP_EVENTS`: log the DevTools Protocol events in every Chromium session. Off turns
/// that off and leaves the undetected-only capture as it was.
pub(crate) fn log_cdp_events(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    if parse_bool(text)? {
        session.cdp_events = CdpEventCapture::Always;
    } else if matches!(session.cdp_events, CdpEventCapture::Always) {
        session.cdp_events = CdpEventCapture::Off;
    }
    Ok(())
}

/// `SB_UC_CDP_EVENTS`: log the DevTools Protocol events in undetected mode only. It never
/// lowers the capture of every session (`SB_LOG_CDP_EVENTS`).
pub(crate) fn uc_cdp_events(
    session: &mut SessionSettings,
    text: &str,
) -> Result<(), SeleniumBaseError> {
    let on = parse_bool(text)?;
    match session.cdp_events {
        CdpEventCapture::Always => {}
        _ if on => session.cdp_events = CdpEventCapture::UndetectedOnly,
        CdpEventCapture::UndetectedOnly => session.cdp_events = CdpEventCapture::Off,
        _ => {}
    }
    Ok(())
}

/// The variables that `replay` works out, because two of them write one setting (or one writes
/// what the other also writes) and a source may give only one of the two. The option table
/// does not read them into a path: each source keeps the text it gave
/// ([`Inputs`]).
pub(crate) const REPLAYED: [&str; 6] = [
    "SB_XVFB",
    "SB_XVFB_METRICS",
    "SB_CHROMIUM_ARG",
    "SB_DISABLE_FEATURES",
    "SB_LOG_CDP_EVENTS",
    "SB_UC_CDP_EVENTS",
];

/// The text of a value of the settings file, for an option the file writes as a flat key: a
/// string as it is, a number or a boolean as it prints. `None` for any other value (a table,
/// an array, a null).
pub(crate) fn text_of(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::python_literals::{python_dict_to_json, python_literal_to_json};

    #[test]
    fn a_name_or_a_notation_is_read_into_its_type() {
        let mut browser = Browser::default();
        browser
            .assign("SB_BROWSER", "Firefox")
            .expect("assign should succeed");
        assert_eq!(browser, Browser::Firefox);
        let mut size: Option<WindowSize> = None;
        size.assign("SB_WINDOW_SIZE", "1280,720")
            .expect("assign should succeed");
        assert_eq!(size, Some(WindowSize::new(1280, 720)));
        assert!(size.assign("SB_WINDOW_SIZE", "0,720").is_err());
        let mut mode = DriverMode::default();
        assert!(mode.assign("SB_MODE", "stealth").is_err());
    }

    #[test]
    fn a_display_needs_its_switch_and_takes_the_metrics_after_it() {
        let mut browser = BrowserSettings::default();
        xvfb_metrics(&mut browser, "1920,1080").expect("xvfb metrics should succeed");
        assert_eq!(browser.virtual_display, None);
        xvfb(&mut browser, "true").expect("xvfb should succeed");
        assert_eq!(browser.virtual_display, Some(VirtualDisplay::default()));
        xvfb_metrics(&mut browser, "1920,1080").expect("xvfb metrics should succeed");
        assert_eq!(
            browser.virtual_display,
            Some(VirtualDisplay::new(1920, 1080))
        );
        xvfb(&mut browser, "false").expect("xvfb should succeed");
        assert_eq!(browser.virtual_display, None);
        assert!(xvfb_metrics(&mut browser, "wide").is_err());
    }

    #[test]
    fn the_chromium_items_keep_their_switches_and_send_the_features_apart() {
        let mut browser = BrowserSettings::default();
        chromium_arg(&mut browser, "--mute-audio,disable-features=Foo, lang=fr")
            .expect("chromium arg should succeed");
        assert_eq!(browser.chromium.args, ["--mute-audio", "--lang=fr"]);
        assert_eq!(browser.chromium.disable_features, ["Foo"]);
        disable_features(&mut browser, "Foo,Bar").expect("disable features should succeed");
        assert_eq!(browser.chromium.disable_features, ["Foo", "Bar"]);
        // A later list of switches replaces the earlier one.
        chromium_arg(&mut browser, "--no-first-run").expect("chromium arg should succeed");
        assert_eq!(browser.chromium.args, ["--no-first-run"]);
    }

    #[test]
    fn the_cdp_events_keep_the_wider_capture() {
        let mut session = SessionSettings::default();
        uc_cdp_events(&mut session, "true").expect("uc cdp events should succeed");
        assert_eq!(session.cdp_events, CdpEventCapture::UndetectedOnly);
        log_cdp_events(&mut session, "true").expect("log cdp events should succeed");
        assert_eq!(session.cdp_events, CdpEventCapture::Always);
        uc_cdp_events(&mut session, "true").expect("uc cdp events should succeed");
        assert_eq!(session.cdp_events, CdpEventCapture::Always);
        log_cdp_events(&mut session, "false").expect("log cdp events should succeed");
        assert_eq!(session.cdp_events, CdpEventCapture::Off);
    }

    #[test]
    fn the_firefox_arguments_and_preferences_replace_their_own_kind_only() {
        let mut session = SessionSettings::default();
        firefox_arg(&mut session, "-headless").expect("firefox arg should succeed");
        firefox_pref(&mut session, "a.b:1").expect("firefox pref should succeed");
        firefox_arg(&mut session, "width=800").expect("firefox arg should succeed");
        assert_eq!(session.firefox.args(), ["--width=800"]);
        assert!(session.firefox.preferences().contains_key("a.b"));
    }

    #[test]
    fn the_text_of_a_file_value_is_a_string_a_number_or_a_boolean() {
        use serde_json::json;
        assert_eq!(text_of(&json!("a")).as_deref(), Some("a"));
        assert_eq!(text_of(&json!(7)).as_deref(), Some("7"));
        assert_eq!(text_of(&json!(true)).as_deref(), Some("true"));
        assert_eq!(text_of(&json!(["a"])), None);
        assert_eq!(text_of(&json!({"a": 1})), None);
    }

    #[test]
    fn python_literal_converts_quotes_booleans_none_and_trailing_commas() {
        let out = python_literal_to_json("{'a': True, 'b': False, 'c': None, 'd': [1, 2,],}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).expect("parse JSON string"),
            serde_json::json!({"a": true, "b": false, "c": null, "d": [1, 2]})
        );
        // `#` outside strings is preserved when comment stripping is off.
        assert_eq!(
            python_literal_to_json("{'k': 1} # trailing"),
            "{\"k\": 1} # trailing"
        );
    }

    #[test]
    fn python_dict_slices_braces_and_strips_comments() {
        assert_eq!(python_dict_to_json("no braces here"), None);
        let text = "# header\ncaps = {'name': 'it\\'s \"ok\"', # comment\n 'flag': True,}\n";
        let out = python_dict_to_json(text).expect("python dict to json should succeed");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).expect("parse JSON string"),
            serde_json::json!({"name": "it's \"ok\"", "flag": true})
        );
    }
}

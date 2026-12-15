use super::*;

/// What `sbrs plugin list` prints: the built-in plugins of this build, with
/// their category, whether `selection` turns them on, and a summary.
#[must_use]
pub fn list(selection: &PluginSelection) -> String {
    #[cfg(feature = "plugins")]
    {
        list_with(&crate::plugin_host::builtin_registry(), selection)
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = selection;
        format!("No plugins: {NO_PLUGINS}.\n")
    }
}

/// What `sbrs plugin info NAME` prints: what the plugin declares about itself
/// and what `selection` does with it.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] when this build has no plugin called
/// `name`; the message lists the ones it has.
pub fn info(name: &str, selection: &PluginSelection) -> Result<String, SeleniumBaseError> {
    #[cfg(feature = "plugins")]
    {
        info_with(&crate::plugin_host::builtin_registry(), name, selection)
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = selection;
        Err(SeleniumBaseError::invalid_config(format!(
            "no plugin named `{name}`: {NO_PLUGINS}"
        )))
    }
}

/// [`check_selection`] against the plugins of `registry`.
///
/// # Errors
///
/// As [`check_selection`].
#[cfg(feature = "plugins")]
pub fn check_selection_with(
    registry: &Registry,
    selection: &PluginSelection,
) -> Result<(), SeleniumBaseError> {
    if let Some(name) = selection
        .enabled()
        .iter()
        .find(|name| registry.get(name).is_none())
    {
        return Err(unknown(name, registry));
    }
    crate::plugin_host::build_with(registry, selection)
        .map(drop)
        .map_err(as_usage_error)
}

/// Whether a capability is one the operator has to grant: the settings file of a project that
/// is cloned must not give it on its own.
#[cfg(feature = "plugins")]
pub(super) fn needs_the_operator(capability: &str) -> bool {
    capability == "launch.proxy"
        || capability == "artifacts.write"
        || capability.starts_with("host.")
}

/// The capabilities of `descriptor` that [`needs_the_operator`], in the order declared: those
/// its `describe()` lists and those the plugin lists once built with its options from
/// `selection`, because an option can add one (the crawler's `state_file` and the batcher's
/// `resume_file` add `host.fs.*` for that file). A plugin that does not build is refused by
/// [`check_selection_with`]; its descriptor still speaks for it here.
#[cfg(feature = "plugins")]
pub(super) fn operator_powers(
    registry: &Registry,
    descriptor: &Descriptor,
    selection: &PluginSelection,
) -> Vec<String> {
    let mut spec = PluginSpec::new(descriptor.name());
    if let Some(options) = selection.options_of(descriptor.name()) {
        spec = spec.options(options.clone());
    }
    let built = registry.build(&spec).ok().map(|plugin| plugin.metadata());
    let mut powers: Vec<String> = Vec::new();
    for meta in std::iter::once(descriptor.metadata()).chain(built.as_ref()) {
        for capability in meta.capabilities.iter().chain(meta.optional.iter()) {
            let capability = capability.to_string();
            if needs_the_operator(&capability) && !powers.contains(&capability) {
                powers.push(capability);
            }
        }
    }
    powers
}

/// The check of [`PluginChoice::check`] that depends on where a name came from, against
/// the plugins of `registry`: a plugin that declares `launch.proxy`, `artifacts.write` or a
/// `host.*` capability, and was named only by the settings file of the current folder, is
/// refused. What it declares is read twice: from its descriptor, and from the plugin built
/// with its options in `selection`, since an option may add a capability. A name nothing in
/// `registry` has is left to [`check_selection_with`].
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] naming the plugin, the capabilities and how to name
/// the plugin yourself.
#[cfg(feature = "plugins")]
pub fn check_origins_with(
    registry: &Registry,
    selection: &PluginSelection,
    origins: &[PluginOrigin],
) -> Result<(), SeleniumBaseError> {
    for origin in origins.iter().filter(|origin| !origin.source.is_trusted()) {
        let Some(descriptor) = registry.get(&origin.name) else {
            continue;
        };
        let powers = operator_powers(registry, descriptor, selection);
        if !powers.is_empty() {
            let name = &origin.name;
            return Err(SeleniumBaseError::invalid_config(format!(
                "plugin `{name}` asks for {}, which {} cannot grant by itself: a project you \
                 clone would decide. Name the plugin yourself, with `--plugin {name}`, \
                 `SB_PLUGINS={name}`, or in your user settings file",
                powers.join(", "),
                origin.source.describe(),
            )));
        }
    }
    Ok(())
}

/// Formats the built-in plugin summary table from a caller-supplied `registry` and `selection`.
#[cfg(feature = "plugins")]
#[must_use]
pub fn list_with(registry: &Registry, selection: &PluginSelection) -> String {
    list_with_caps(registry, selection, TerminalCaps::PLAIN)
}

#[cfg(feature = "plugins")]
pub(super) fn list_with_caps(
    registry: &Registry,
    selection: &PluginSelection,
    caps: TerminalCaps,
) -> String {
    let descriptors: Vec<&Descriptor> = registry
        .names()
        .into_iter()
        .filter_map(|name| registry.get(name))
        .collect();
    if descriptors.is_empty() {
        return format!("No plugins: {NO_PLUGINS}.\n");
    }

    let header = ["NAME", "CATEGORY", "ENABLED", "SUMMARY"].map(str::to_owned);
    let mut rows = vec![header];
    for descriptor in &descriptors {
        let meta = descriptor.metadata();
        let enabled = selection
            .enabled()
            .iter()
            .any(|name| name == descriptor.name());
        rows.push([
            descriptor.name().to_owned(),
            category_of(meta),
            if enabled { "yes" } else { "no" }.to_owned(),
            dash_if_empty(&meta.summary),
        ]);
    }
    let width = |column: usize| rows.iter().map(|row| row[column].len()).max().unwrap_or(0);
    let widths = [width(0), width(1), width(2)];

    let mut text = String::new();
    for (row_idx, row) in rows.iter().enumerate() {
        for (col_idx, (cell, width)) in row.iter().zip(widths).enumerate() {
            let padded = format!("{cell:<width$}");
            let styled = if row_idx == 0 {
                Style::keyword().paint_for(padded, caps)
            } else if col_idx == 0 {
                Style::singleton().paint_for(padded, caps)
            } else if col_idx == 2 {
                if cell == "yes" {
                    palette::SUCCESS.paint_for(padded, caps)
                } else {
                    palette::DIM.paint_for(padded, caps)
                }
            } else {
                padded
            };
            text.push_str(&styled);
            text.push_str("  ");
        }
        // The last column is not padded: the summary ends the line.
        if row_idx == 0 {
            text.push_str(&Style::keyword().paint_for(&row[3], caps));
        } else {
            text.push_str(&row[3]);
        }
        text.push('\n');
    }

    let missing: Vec<&str> = selection
        .enabled()
        .iter()
        .map(String::as_str)
        .filter(|name| registry.get(name).is_none())
        .collect();
    if !missing.is_empty() {
        let _ = write!(
            text,
            "\n{} {}\n",
            palette::WARNING.paint_for("Plugins enabled but not in this build:", caps),
            missing
                .iter()
                .map(|name| Style::invalid_expr().paint_for(name, caps))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    text.push('\n');
    push_env_highlighted_with(
        &mut text,
        "Turn one on with --plugin NAME, SB_PLUGINS, or `enable` in the [plugins] table of the \
         settings file. `sbrs plugin info NAME` shows what a plugin may do.\n",
        Style::PLAIN,
        caps,
    );
    text
}

/// Formats metadata and capability details for `name` within a caller-supplied `registry`.
///
/// # Errors
///
/// Returns an error when `name` is not registered in `registry`.
#[cfg(feature = "plugins")]
pub fn info_with(
    registry: &Registry,
    name: &str,
    selection: &PluginSelection,
) -> Result<String, SeleniumBaseError> {
    info_with_caps(registry, name, selection, TerminalCaps::PLAIN)
}

#[cfg(feature = "plugins")]
pub(super) fn info_with_caps(
    registry: &Registry,
    name: &str,
    selection: &PluginSelection,
    caps: TerminalCaps,
) -> Result<String, SeleniumBaseError> {
    let descriptor = registry.get(name).ok_or_else(|| unknown(name, registry))?;
    let meta = descriptor.metadata();
    let name = descriptor.name();
    let enabled = selection.enabled().iter().any(|enabled| enabled == name);

    let mut text = String::new();
    let title = Style::singleton().paint_for(name, caps);
    if meta.version.is_empty() {
        let _ = writeln!(text, "{title}");
    } else {
        let version = palette::DIM.paint_for(&meta.version, caps);
        let _ = writeln!(text, "{title} {version}");
    }
    if !meta.summary.is_empty() {
        let _ = writeln!(text, "{}", meta.summary);
    }
    text.push('\n');

    let phase = meta
        .phase
        .or_else(|| meta.category.map(Category::default_phase))
        .map_or_else(
            || "-".to_owned(),
            |phase| format!("{phase:?}").to_lowercase(),
        );
    row_styled(&mut text, "category", [category_of(meta)], caps);
    row_styled(
        &mut text,
        "enabled",
        [if enabled {
            palette::SUCCESS.paint_for("yes", caps)
        } else {
            palette::DIM.paint_for("no", caps)
        }],
        caps,
    );
    row_styled(
        &mut text,
        "phase",
        [Style::inferred().paint_for(phase, caps)],
        caps,
    );

    let (plugin, refusal) = build_for_info(registry, name, selection);
    row_styled(
        &mut text,
        "needs",
        [plugin.map_or_else(|| "-".to_owned(), |plugin| needs_of(plugin.requirements()))],
        caps,
    );

    let capabilities = |set: &CapabilitySet| {
        let names: Vec<String> = set.iter().map(ToString::to_string).collect();
        let width = names.iter().map(String::len).max().unwrap_or(0);
        set.iter()
            .zip(names)
            .map(|(capability, cap_name)| {
                let risk_raw = format!("{:?}", capability.risk()).to_lowercase();
                let risk = risk_style(&risk_raw).paint_for(format!("{risk_raw:<8}"), caps);
                let enforcement = match capability.enforcement(false) {
                    Enforcement::Enforced => palette::SUCCESS.paint_for("enforced", caps),
                    _ => Style::reassigned().paint_for("declared only", caps),
                };
                let padded_name = format!("{cap_name:<width$}");
                format!("{padded_name}  {risk}{enforcement}")
            })
            .collect::<Vec<_>>()
    };
    let declared_only = meta
        .capabilities
        .iter()
        .chain(meta.optional.iter())
        .any(|capability| capability.enforcement(false) != Enforcement::Enforced);
    row_styled(
        &mut text,
        "capabilities",
        capabilities(&meta.capabilities),
        caps,
    );
    row_styled(&mut text, "optional", capabilities(&meta.optional), caps);
    let names = |names: &[std::borrow::Cow<'static, str>]| {
        names
            .iter()
            .map(|item| Style::singleton().paint_for(item, caps))
            .collect::<Vec<_>>()
    };
    row_styled(&mut text, "requires", names(&meta.requires), caps);
    row_styled(&mut text, "conflicts", names(&meta.conflicts), caps);
    row_styled(&mut text, "runs after", names(&meta.after), caps);
    row_styled(&mut text, "runs before", names(&meta.before), caps);
    let seals: Vec<String> = [
        (Seals::PROXY, "proxy"),
        (Seals::CONTEXT_PROXY, "context-proxy"),
        (Seals::WEBRTC, "webrtc"),
        (Seals::HEADLESS, "headless"),
        (Seals::FULFILL, "fulfill"),
    ]
    .into_iter()
    .filter(|(seal, _)| meta.seals.contains(*seal))
    .map(|(_, label)| Style::keyword().paint_for(label, caps))
    .collect();
    row_styled(&mut text, "seals", seals, caps);

    if !meta.options.is_empty() {
        let width = meta
            .options
            .iter()
            .map(|spec| spec.name.len())
            .max()
            .unwrap_or(0);
        let spec_lines = meta
            .options
            .iter()
            .map(|spec| format_option_spec(spec, width, caps))
            .collect::<Vec<_>>();
        row_styled(&mut text, "accepts", spec_lines, caps);
    }

    let given = selection.options_of(name);
    let mut lines: Vec<String> = match given {
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| format!("{key} = {value}"))
            .collect(),
        Some(other) => vec![other.to_string()],
        None => Vec::new(),
    };
    if lines.is_empty() {
        lines.push(format!(
            "none set; give them as [plugins.{name}] in the settings file, or on the command line \
             as --plugin-opt '{name}.KEY=VALUE'"
        ));
    }
    if let Some(refusal) = refusal {
        let prefix = if given.is_some() {
            "refused by the plugin:"
        } else {
            "the plugin does not start without options:"
        };
        lines.push(format!(
            "{} {}",
            palette::ERROR.paint_for(prefix, caps),
            Style::invalid_expr().paint_for(refusal, caps)
        ));
    }
    row_styled(&mut text, "options", lines, caps);

    if declared_only {
        text.push_str(
            "\nA capability marked `declared only` is a promise: native Rust plugins are not \
             sandboxed, so the host cannot stop one that goes beyond it.\n",
        );
    }
    Ok(text)
}

/// The error for a plugin name `registry` does not have: the names it does,
/// and where to see them.
#[cfg(feature = "plugins")]
pub(super) fn unknown(name: &str, registry: &Registry) -> SeleniumBaseError {
    let known = registry.names();
    if known.is_empty() {
        SeleniumBaseError::invalid_config(format!("no plugin named `{name}`: {NO_PLUGINS}"))
    } else {
        SeleniumBaseError::invalid_config(format!(
            "no plugin named `{name}` (known: {}); `sbrs plugin list` shows them",
            known.join(", ")
        ))
    }
}

/// A mistake in what the person typed, which the plugin host reports as a
/// plugin error, as a usage error: exit status 2 and no advice about hooks.
#[cfg(feature = "plugins")]
fn as_usage_error(error: SeleniumBaseError) -> SeleniumBaseError {
    error.into_plugin_usage_error()
}

/// The plugin `name` built with the options `selection` gives it, and, when it
/// refuses them, what it says about them and the plugin built with its
/// defaults instead.
#[cfg(feature = "plugins")]
fn build_for_info(
    registry: &Registry,
    name: &str,
    selection: &PluginSelection,
) -> (Option<std::sync::Arc<dyn Plugin>>, Option<String>) {
    let spec = match selection.options_of(name) {
        Some(options) => PluginSpec::new(name).options(options.clone()),
        None => PluginSpec::new(name),
    };
    match registry.build(&spec) {
        Ok(plugin) => (Some(plugin), None),
        Err(error) => (
            registry.build(&PluginSpec::new(name)).ok(),
            Some(error.to_string()),
        ),
    }
}

/// Formats one declared [`OptionSpec`] for `sbrs plugin info`.
#[cfg(feature = "plugins")]
fn format_option_spec(spec: &OptionSpec, width: usize, caps: TerminalCaps) -> String {
    let kind_raw = match &spec.kind {
        OptionType::Bool => "bool".to_owned(),
        OptionType::Integer => "integer".to_owned(),
        OptionType::Float => "float".to_owned(),
        OptionType::String => "string".to_owned(),
        OptionType::Enum(values) => format!("enum({})", values.join("|")),
        OptionType::StringList => "string-list".to_owned(),
        OptionType::Object => "object".to_owned(),
        _ => "value".to_owned(),
    };
    let name_padded = format!("{:<width$}", spec.name);
    let mut parts = vec![
        Style::singleton().paint_for(&name_padded, caps),
        Style::inferred().paint_for(&kind_raw, caps),
    ];
    if spec.required {
        parts.push(palette::WARNING.paint_for("required", caps));
    } else if let Some(default) = &spec.default {
        parts.push(palette::DIM.paint_for(format!("default={default}"), caps));
    }
    if !spec.description.is_empty() {
        parts.push(format!("- {}", spec.description));
    }
    parts.join("  ")
}

/// The conditions in `requirements` in words, or a dash.
#[cfg(feature = "plugins")]
fn needs_of(requirements: Requirements) -> String {
    let needs: Vec<&str> = [
        (Requirements::CHROMIUM_ONLY, "a Chromium-based browser"),
        (
            Requirements::LAUNCH_ONLY,
            "a browser it starts itself, not one it attaches to",
        ),
        (Requirements::HEADFUL, "a window, not headless"),
        (
            Requirements::RUN_LAST,
            "to run after the plugins without this flag",
        ),
    ]
    .into_iter()
    .filter(|(flag, _)| requirements.contains(*flag))
    .map(|(_, words)| words)
    .collect();
    if needs.is_empty() {
        "-".to_owned()
    } else {
        needs.join("; ")
    }
}

/// The category in the words the settings use (`privacy`), or a dash for a
/// plugin that declares none.
#[cfg(feature = "plugins")]
pub(super) fn category_of(meta: &Metadata) -> String {
    meta.category
        .and_then(|category| serde_json::to_value(category).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "-".to_owned())
}

/// `text`, or a dash when it is empty.
#[cfg(feature = "plugins")]
fn dash_if_empty(text: &str) -> String {
    let shown = if text.is_empty() { "-" } else { text };
    shown.to_owned()
}

/// Writes `label` and its `lines`: the first on the label's line, the others
/// indented under it. No line at all is a dash.
#[cfg(feature = "plugins")]
fn row_styled(
    text: &mut String,
    label: &str,
    lines: impl IntoIterator<Item = String>,
    caps: TerminalCaps,
) {
    let mut lines = lines.into_iter();
    let first = lines.next().unwrap_or_else(|| "-".to_owned());
    let styled_label = palette::DIM.paint_for(format!("{label:<14}"), caps);
    let _ = writeln!(text, "{styled_label}{first}");
    for line in lines {
        let _ = writeln!(text, "{:14}{line}", "");
    }
}

/// The names of the plugins of `registry` that offer a task, in registry order.
///
/// A plugin that refuses its default options is not listed, because its task cannot be seen
/// without them.
#[cfg(feature = "plugins")]
#[must_use]
pub fn task_names_with(registry: &Registry) -> Vec<String> {
    registry
        .names()
        .into_iter()
        .filter(|name| {
            registry
                .build(&PluginSpec::new(*name))
                .is_ok_and(|plugin| plugin.task().is_some())
        })
        .map(|name| name.to_string())
        .collect()
}

/// The error for a name that is not a plugin with a task: what is wrong, and which plugins do
/// offer one.
#[cfg(feature = "plugins")]
fn no_task(name: &str, registry: &Registry) -> SeleniumBaseError {
    let with_task = task_names_with(registry);
    let known = if with_task.is_empty() {
        "no plugin of this build offers a task".to_owned()
    } else {
        format!("plugins with a task: {}", with_task.join(", "))
    };
    let problem = if registry.get(name).is_none() {
        format!("no plugin named `{name}`")
    } else {
        format!("plugin `{name}` offers no task")
    };
    SeleniumBaseError::invalid_config(format!(
        "{problem} ({known}); `sbrs plugin list` shows the plugins"
    ))
}

/// The launch options for `sbrs plugin run NAME`: the browser `settings` describe, with the
/// plugins `settings` selects and the plugin `name` on top (enabled implicitly), all built from
/// the built-in registry.
///
/// Everything that can be wrong with the name, the options and the capabilities is found here,
/// before a browser starts.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] when no built-in plugin called `name` offers a task (the
/// message lists the ones that do), when a plugin or its options are refused, and what
/// [`Settings::to_launch_options`] returns.
#[cfg(feature = "plugins")]
pub fn task_launch_options(
    settings: Settings,
    name: &str,
) -> Result<crate::sb_cdp::LaunchOptions, SeleniumBaseError> {
    task_launch_options_with(&crate::plugin_host::builtin_registry(), settings, name)
}

/// [`task_launch_options`] against the plugins of `registry`.
///
/// # Errors
///
/// As [`task_launch_options`].
#[cfg(feature = "plugins")]
pub fn task_launch_options_with(
    registry: &Registry,
    settings: Settings,
    name: &str,
) -> Result<crate::sb_cdp::LaunchOptions, SeleniumBaseError> {
    if registry.get(name).is_none() {
        return Err(no_task(name, registry));
    }
    let mut selection = settings.plugins.clone();
    selection.enable_once(name);
    let set = crate::plugin_host::build_with(registry, &selection).map_err(as_usage_error)?;
    if !set.task_names().contains(&name) {
        return Err(no_task(name, registry));
    }
    crate::plugin_host::check_task(&set, name).map_err(as_usage_error)?;
    // The set above replaces the one the settings would build from the built-in registry.
    let mut options = Settings {
        plugins: PluginSelection::new(),
        ..settings
    }
    .to_launch_options()?;
    options.plugins = set;
    Ok(options)
}

/// Reads the input of a task: JSON from the file `source`, from standard input when it is `-`,
/// and an empty object when there is none.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] when the input cannot be read or is not JSON.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::cli::plugin_cmd::read_task_input;
///
/// assert_eq!(read_task_input(None)?, serde_json::json!({}));
/// assert!(read_task_input(Some("no/such/input.json")).is_err());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[cfg(feature = "plugins")]
pub fn read_task_input(source: Option<&str>) -> Result<Value, SeleniumBaseError> {
    read_task_input_from(source, std::io::stdin().lock())
}

/// [`read_task_input`] with the reader that `-` means.
#[cfg(feature = "plugins")]
pub(super) fn read_task_input_from(
    source: Option<&str>,
    mut stdin: impl std::io::Read,
) -> Result<Value, SeleniumBaseError> {
    let Some(source) = source else {
        return Ok(Value::Object(serde_json::Map::new()));
    };
    let (text, from) = if source == "-" {
        let mut text = String::new();
        stdin.read_to_string(&mut text).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "cannot read the task input from standard input: {error:#}"
            ))
            .with_source(error)
        })?;
        (text, "standard input".to_owned())
    } else {
        let text = std::fs::read_to_string(source).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "cannot read the task input file {source}: {error:#}"
            ))
            .with_source(error)
        })?;
        (text, format!("file {source}"))
    };
    serde_json::from_str(&text).map_err(|error| {
        SeleniumBaseError::invalid_config(format!(
            "the task input from {from} is not JSON: {error:#}"
        ))
        .with_source(error)
    })
}

/// Where the results of `sbrs plugin run` go: one JSON value per line, on standard output or in
/// the file `--out` names. Every line is flushed, so a task that is stopped leaves what it found.
#[cfg(feature = "plugins")]
pub struct JsonlSink {
    out: std::sync::Mutex<Box<dyn std::io::Write + Send>>,
}

#[cfg(feature = "plugins")]
impl JsonlSink {
    /// A sink over any writer.
    #[must_use]
    pub fn new(out: impl std::io::Write + Send + 'static) -> Self {
        Self {
            out: std::sync::Mutex::new(Box::new(out)),
        }
    }

    /// The sink `--out` asks for: the file `path` (created, with its folders; an existing file
    /// is replaced), or standard output when there is none.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] when the file cannot be created.
    pub fn open(path: Option<&Path>) -> Result<Self, SeleniumBaseError> {
        let Some(path) = path else {
            return Ok(Self::new(std::io::stdout()));
        };
        let refused = |error: std::io::Error| {
            SeleniumBaseError::invalid_config(format!(
                "cannot create the output file {}: {error}",
                path.display()
            ))
        };
        if let Some(folder) = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder).map_err(refused)?;
        }
        std::fs::File::create(path).map(Self::new).map_err(refused)
    }
}

#[cfg(feature = "plugins")]
impl std::fmt::Debug for JsonlSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsonlSink").finish_non_exhaustive()
    }
}

#[cfg(feature = "plugins")]
fn to_plugin_error(error: &dyn std::error::Error) -> seleniumbase_rs_plugin::PluginError {
    seleniumbase_rs_plugin::PluginError::other(format!("{error:#}"))
}

#[cfg(feature = "plugins")]
impl seleniumbase_rs_plugin::Sink for JsonlSink {
    fn record(&self, line: &Value) -> seleniumbase_rs_plugin::Result<()> {
        use std::io::Write as _;

        let mut text = serde_json::to_string(line).map_err(|e| to_plugin_error(&e))?;
        text.push('\n');
        let mut out = crate::common::poison::locked(&self.out);
        out.write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|e| to_plugin_error(&e))
    }
}

/// How a task asks a person for help on the command line: it says what to do on standard error
/// and waits for Enter. Without a terminal there is nobody to ask, and waiting fails.
#[cfg(feature = "plugins")]
#[derive(Debug, Clone, Copy, Default)]
pub struct TerminalPrompt;

#[cfg(feature = "plugins")]
#[seleniumbase_rs_plugin::async_trait]
impl seleniumbase_rs_plugin::Prompt for TerminalPrompt {
    async fn wait(
        &self,
        message: &str,
        _page: &dyn seleniumbase_rs_plugin::PageHandle,
    ) -> seleniumbase_rs_plugin::Result<()> {
        use std::io::{IsTerminal as _, Write as _};

        if !std::io::stdin().is_terminal() {
            return Err(seleniumbase_rs_plugin::PluginError::unsupported(
                "waiting for a person: standard input is not a terminal",
            ));
        }
        // A closed standard error is nothing to stop the wait for.
        let _ = writeln!(
            std::io::stderr().lock(),
            "{message}\nPress Enter when you are done."
        );
        tokio::task::spawn_blocking(|| std::io::stdin().read_line(&mut String::new()))
            .await
            .map_err(|e| to_plugin_error(&e))?
            .map(drop)
            .map_err(|e| to_plugin_error(&e))
    }
}

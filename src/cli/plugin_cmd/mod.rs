//! `sbrs plugin list` and `sbrs plugin info NAME`, and the check of a plugin
//! selection that `sbrs` and `sbrs-mcp` make before they start a browser.
//!
//! The functions return the text to print and the error to report, so the
//! binaries only print them and the logic is tested without a process. A
//! mistake in what the person typed (an unknown plugin, an option the plugin
//! refuses, an option of a plugin nothing turns on) is
//! [`ErrorKind::InvalidConfig`], which `sbrs` reports with exit status
//! 2, as it does for every other value that does not parse.
//!
//! Without the feature `plugins` there is nothing to list: [`list`] says so,
//! [`info`] fails, and [`check_selection`] refuses any selection.
//!
//! [`PluginChoice`] is the whole choice a program makes: the `[plugins]` table of the
//! settings file, `SB_PLUGINS` and the command-line flags, with the place each plugin was
//! named kept, so that the program can refuse what a project file may not turn on alone
//! and tell the operator what is active.

#[cfg(feature = "plugins")]
use std::fmt::Write as _;

#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::{
    CapabilitySet, Category, Descriptor, Enforcement, Metadata, OptionSpec, OptionType, Plugin,
    PluginSpec, Registry, Requirements, Seals,
};
#[cfg(feature = "plugins")]
use serde_json::Value;

use serde::Serialize;
use std::path::Path;

use crate::browser::config::BrowserConfig;
use crate::common::color::{Style, TerminalCaps, palette, push_env_highlighted_with};
use crate::config::plugins::{PLUGINS_ENV, PluginSelection};
use crate::config::settings::Settings;
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

/// What a build without the built-in plugins says, in place of a list.
const NO_PLUGINS: &str = "this build has no built-in plugin; rebuild with \
                          --features plugins-builtin (or one of plugin-shield, \
                          plugin-block-resources, plugin-crx, plugin-fetcher, plugin-extractor, \
                          plugin-batcher, plugin-crawler, plugin-browser, plugin-json-capture, \
                          plugin-proxy-health, plugin-response-cache, plugin-imap, plugin-tor)";

/// Checks `selection` the way a command line program should before it starts a
/// browser: this build can run plugins, every name is one it has, and the
/// plugins accept their options.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] naming the mistake. For an unknown
/// name it lists the known ones.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::cli::plugin_cmd::check_selection;
/// use seleniumbase_rs::config::plugins::PluginSelection;
///
/// check_selection(&PluginSelection::new())?;
///
/// let error = check_selection(&PluginSelection::new().enable("no-such-plugin")).unwrap_err();
/// assert_eq!(error.exit_code(), 2);
/// assert!(error.to_string().contains("no-such-plugin"));
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
pub fn check_selection(selection: &PluginSelection) -> Result<(), SeleniumBaseError> {
    selection.ensure_supported()?;
    #[cfg(feature = "plugins")]
    check_selection_with(&crate::plugin_host::builtin_registry(), selection)?;
    Ok(())
}

/// Where the name of a plugin was given.
///
/// The precedence is the command line over `SB_PLUGINS` over `--config` over the
/// user settings file over the project settings file. Files are distinguished by how
/// they were found, because the user's own config (`~/.config/seleniumbase-rs/sbase_config.toml`)
/// and a file named with `--config` are trusted operator choices, whereas the
/// `sbase_config.toml` of the current folder may come from a cloned project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginSource {
    /// The `[plugins]` table of the settings file found in the current folder.
    ProjectFile,
    /// The `[plugins]` table of the user-level settings file (`~/.config/seleniumbase-rs/sbase_config.toml`
    /// or platform config directory).
    UserFile,
    /// The `[plugins]` table of the file that `--config` or `SB_SETTINGS_FILE` names.
    ConfigFile,
    /// The `SB_PLUGINS` variable.
    Environment,
    /// A `--plugin` flag.
    CommandLine,
}

impl PluginSource {
    /// The source in words, as the launch log and the errors say it.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::ProjectFile => "the settings file in the current folder",
            Self::UserFile => "the user settings file",
            Self::ConfigFile => "the settings file named by --config",
            Self::Environment => "SB_PLUGINS",
            Self::CommandLine => "--plugin",
        }
    }

    /// Whether this source is trusted by the operator to grant privileged plugin
    /// capabilities (`launch.proxy`, `artifacts.write`, `host.*`).
    ///
    /// Only [`PluginSource::ProjectFile`] is untrusted.
    #[must_use]
    pub const fn is_trusted(self) -> bool {
        !matches!(self, Self::ProjectFile)
    }
}

/// Plugin tables and environment variable fed into [`PluginChoice::from_layers`].
///
/// Separating the inputs lets callers and tests resolve precedence and trust provenance
/// deterministically without reading the process environment or `$HOME`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginLayers {
    /// `[plugins]` table from the project-level `sbase_config.toml` (untrusted).
    pub project: Option<PluginSelection>,
    /// `[plugins]` table from the user-level `sbase_config.toml` (trusted).
    pub user: Option<PluginSelection>,
    /// `[plugins]` table from an explicit `--config` / `SB_SETTINGS_FILE` file (trusted).
    pub config_file: Option<PluginSelection>,
    /// Raw value of `SB_PLUGINS`, if set (trusted; an empty string clears file plugins).
    pub env_list: Option<String>,
}

/// An enabled plugin and where its name was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginOrigin {
    /// The plugin's name.
    pub name: String,
    /// Where the name came from. The strongest place wins: the command line, then
    /// `SB_PLUGINS`, then the file.
    pub source: PluginSource,
}

/// The plugins an operator chose for a program: what the settings file, `SB_PLUGINS` and the
/// command line turn on and configure, and where each name came from.
///
/// `sbrs`, `sbrs devtools` and `sbrs-mcp` build one so that the precedence is the same for
/// all of them. [`check`](Self::check) refuses a mistake, and a plugin with a power that a
/// project file may not grant on its own; [`log`](Self::log) says what is active.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
///
/// use seleniumbase_rs::cli::plugin_cmd::{PluginChoice, PluginSource};
///
/// // The settings file of the current folder, SB_PLUGINS, then `--plugin shield`.
/// let choice = PluginChoice::load(
///     None::<&Path>,
///     &["shield"],
///     &[r#"shield.level="strict""#],
/// )?;
/// assert_eq!(choice.selection().enabled(), ["shield"]);
/// assert_eq!(choice.origins()[0].source, PluginSource::CommandLine);
/// choice.check()?;
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct PluginChoice {
    selection: PluginSelection,
    origins: Vec<PluginOrigin>,
}

impl PluginChoice {
    /// An empty choice with all plugins disabled (used when `--no-plugins` is passed).
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            selection: PluginSelection::new(),
            origins: Vec::new(),
        }
    }

    /// Reads the `[plugins]` tables of the project and user settings files (or `--config`
    /// over user config when `config` is `Some`), replaces the names with `SB_PLUGINS` when
    /// it is set, and applies `--plugin` (`plugins`) and `--plugin-opt` (`options`) on top.
    ///
    /// Only the plugin part of each file is read, so a value that is wrong for a browser does
    /// not stop a program that starts none. The options of the files stay for a plugin the
    /// flags turn on again, even when `SB_PLUGINS` does not name it; those of plugins
    /// nothing turns on are dropped after the flags, as `SB_PLUGINS` has always dropped them.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] for a file that cannot be read, and for a flag
    /// that is not a plugin name or `NAME.KEY=VALUE`, or sets an option of a plugin that
    /// nothing turns on.
    pub fn load<P, N, O>(
        config: Option<P>,
        plugins: &[N],
        options: &[O],
    ) -> Result<Self, SeleniumBaseError>
    where
        P: AsRef<Path>,
        N: AsRef<str>,
        O: AsRef<str>,
    {
        Self::load_with_flags(config, plugins, options, /* no_plugins = */ false)
    }

    /// Like [`load`](Self::load), with `--no-plugins` support.
    ///
    /// When `no_plugins` is `true`, every plugin from config files and `SB_PLUGINS` is
    /// disabled; combining `no_plugins` with `--plugin` or `--plugin-opt` is refused.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load), and [`ErrorKind::InvalidConfig`] when `no_plugins` is
    /// combined with `--plugin` or `--plugin-opt`.
    pub fn load_with_flags<P, N, O>(
        config: Option<P>,
        plugins: &[N],
        options: &[O],
        no_plugins: bool,
    ) -> Result<Self, SeleniumBaseError>
    where
        P: AsRef<Path>,
        N: AsRef<str>,
        O: AsRef<str>,
    {
        if no_plugins {
            return Self::from_layers(
                PluginLayers::default(),
                plugins,
                options,
                /* no_plugins = */ true,
            );
        }
        let user_path = Settings::user_config_file();
        let env_config = crate::config::env_vars::text(crate::config::settings::SETTINGS_FILE_ENV)
            .map(std::path::PathBuf::from);
        let explicit = config
            .as_ref()
            .map(|path| path.as_ref().to_path_buf())
            .or(env_config);
        let project_path = if explicit.is_none() {
            Settings::project_file()
        } else {
            None
        };
        Self::load_from_paths(
            explicit.as_deref(),
            user_path.as_deref(),
            project_path.as_deref(),
            std::env::var(PLUGINS_ENV).ok(),
            plugins,
            options,
            /* no_plugins = */ false,
        )
    }

    /// Injectable path-based loader for deterministic tests without reading `$HOME` or cwd.
    ///
    /// # Errors
    ///
    /// As [`load_with_flags`](Self::load_with_flags).
    pub fn load_from_paths<N, O>(
        config_file: Option<&Path>,
        user_file: Option<&Path>,
        project_file: Option<&Path>,
        env_list: Option<String>,
        plugins: &[N],
        options: &[O],
        no_plugins: bool,
    ) -> Result<Self, SeleniumBaseError>
    where
        N: AsRef<str>,
        O: AsRef<str>,
    {
        if no_plugins {
            return Self::from_layers(
                PluginLayers::default(),
                plugins,
                options,
                /* no_plugins = */ true,
            );
        }
        let user = match user_file {
            Some(path) if config_file != Some(path) && project_file != Some(path) => {
                Some(Settings::load_plugin_table_from_path(path)?)
            }
            Some(path) if config_file.is_none() && project_file == Some(path) => {
                // If the user config path coincides with cwd, treat it as trusted UserFile.
                Some(Settings::load_plugin_table_from_path(path)?)
            }
            _ => None,
        };
        let config_table = config_file
            .map(Settings::load_plugin_table_from_path)
            .transpose()?;
        let project = match project_file {
            Some(path) if config_file.is_none() && user_file != Some(path) => {
                Some(Settings::load_plugin_table_from_path(path)?)
            }
            _ => None,
        };
        Self::from_layers(
            PluginLayers {
                project,
                user,
                config_file: config_table,
                env_list,
            },
            plugins,
            options,
            /* no_plugins = */ false,
        )
    }

    /// Resolves a [`PluginChoice`] from already-parsed [`PluginLayers`] and CLI flags.
    ///
    /// Precedence (lowest to highest):
    /// - Auto-discovered files: `project` < `user` < `SB_PLUGINS` < `--plugin` / `--plugin-opt`
    /// - Explicit `--config`: `user` < `config_file` < `SB_PLUGINS` < `--plugin` / `--plugin-opt`
    ///
    /// Each enabled plugin records the highest-precedence source that named it.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] when `no_plugins` is combined with `--plugin` or
    /// `--plugin-opt`, or when a flag is malformed.
    pub fn from_layers<N, O>(
        layers: PluginLayers,
        plugins: &[N],
        options: &[O],
        no_plugins: bool,
    ) -> Result<Self, SeleniumBaseError>
    where
        N: AsRef<str>,
        O: AsRef<str>,
    {
        if no_plugins {
            if !plugins.is_empty() || !options.is_empty() {
                return Err(SeleniumBaseError::invalid_config(
                    "cannot combine --no-plugins with --plugin or --plugin-opt",
                ));
            }
            return Ok(Self::disabled());
        }

        let mut selection = PluginSelection::new();
        if let Some(config_table) = &layers.config_file {
            if let Some(user) = &layers.user {
                selection.merge_over(user);
            }
            selection.merge_over(config_table);
        } else {
            if let Some(project) = &layers.project {
                selection.merge_over(project);
            }
            if let Some(user) = &layers.user {
                selection.merge_over(user);
            }
        }

        // An empty variable is an answer, not an unset one: it turns the files' plugins off.
        let variable = layers.env_list.as_deref().map(PluginSelection::from_list);
        if let Some(list) = &layers.env_list {
            selection.set_enabled_keeping_options(list);
        }
        selection.apply_flags(plugins, options)?;
        if variable.is_some() {
            selection.prune_unused();
        }

        let origins = selection
            .enabled()
            .iter()
            .map(|name| {
                let source = if plugins.iter().any(|flag| flag.as_ref() == name) {
                    PluginSource::CommandLine
                } else if variable
                    .as_ref()
                    .is_some_and(|named| named.enabled().contains(name))
                {
                    PluginSource::Environment
                } else if layers
                    .config_file
                    .as_ref()
                    .is_some_and(|named| named.enabled().contains(name))
                {
                    PluginSource::ConfigFile
                } else if layers
                    .user
                    .as_ref()
                    .is_some_and(|named| named.enabled().contains(name))
                {
                    PluginSource::UserFile
                } else {
                    PluginSource::ProjectFile
                };
                PluginOrigin {
                    name: name.clone(),
                    source,
                }
            })
            .collect();
        Ok(Self { selection, origins })
    }

    /// [`load`](Self::load) from one `[plugins]` table (`table`, found as
    /// `file_source` says) and the value of `SB_PLUGINS`, when it is set.
    #[cfg(test)]
    fn from_parts<N, O>(
        table: PluginSelection,
        file_source: PluginSource,
        plugins: &[N],
        options: &[O],
        list: Option<String>,
    ) -> Result<Self, SeleniumBaseError>
    where
        N: AsRef<str>,
        O: AsRef<str>,
    {
        let mut layers = PluginLayers {
            env_list: list,
            ..PluginLayers::default()
        };
        match file_source {
            PluginSource::ConfigFile => layers.config_file = Some(table),
            PluginSource::UserFile => layers.user = Some(table),
            _ => layers.project = Some(table),
        }
        Self::from_layers(layers, plugins, options, false)
    }

    /// The plugins to turn on and their options.
    #[must_use]
    pub fn selection(&self) -> &PluginSelection {
        &self.selection
    }

    /// The selection, to hand to a builder.
    #[must_use]
    pub fn into_selection(self) -> PluginSelection {
        self.selection
    }

    /// The enabled plugins in order, each with where its name was given.
    #[must_use]
    pub fn origins(&self) -> &[PluginOrigin] {
        &self.origins
    }

    /// Checks the choice the way a program should before it starts a browser:
    /// [`check_selection`], and a plugin that declares a power the settings file of the
    /// current folder may not grant alone (`launch.proxy`, `host.*`, `artifacts.write`) has
    /// to be named by the operator too, with `--plugin` or in `SB_PLUGINS`.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] naming the mistake.
    pub fn check(&self) -> Result<(), SeleniumBaseError> {
        check_selection(&self.selection)?;
        #[cfg(feature = "plugins")]
        check_origins_with(
            &crate::plugin_host::builtin_registry(),
            &self.selection,
            &self.origins,
        )?;
        Ok(())
    }

    /// Logs one `INFO` line for each enabled plugin with the place that enabled it, so that
    /// the operator can see what a file in the folder turned on.
    pub fn log(&self) {
        for origin in &self.origins {
            tracing::info!(
                plugin = %origin.name,
                source = origin.source.describe(),
                "plugin enabled"
            );
        }
    }

    /// Formats `sbrs plugin list` output for this selection.
    #[must_use]
    pub fn list(&self) -> String {
        self.list_for(TerminalCaps::PLAIN)
    }

    /// Formats `sbrs plugin list` output adapted to `caps`.
    #[must_use]
    pub fn list_for(&self, caps: TerminalCaps) -> String {
        #[cfg(feature = "plugins")]
        {
            list_with_caps(
                &crate::plugin_host::builtin_registry(),
                &self.selection,
                caps,
            )
        }
        #[cfg(not(feature = "plugins"))]
        {
            let _ = caps;
            list(&self.selection)
        }
    }

    /// Formats `sbrs plugin info` output for `name` using this selection.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when this build has no plugin called `name`.
    pub fn info(&self, name: &str) -> Result<String, SeleniumBaseError> {
        self.info_for(name, TerminalCaps::PLAIN)
    }

    /// Formats `sbrs plugin info` output for `name` adapted to `caps`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when this build has no plugin called `name`.
    pub fn info_for(&self, name: &str, caps: TerminalCaps) -> Result<String, SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        {
            info_with_caps(
                &crate::plugin_host::builtin_registry(),
                name,
                &self.selection,
                caps,
            )
        }
        #[cfg(not(feature = "plugins"))]
        {
            let _ = caps;
            info(name, &self.selection)
        }
    }

    /// Produces a capability, risk, and trust audit report for active (or all) built-in plugins.
    ///
    /// When `name` is `Some`, audits only that plugin. When `include_all` is `true` (or when no
    /// plugins are enabled and `name` is `None`), audits every built-in plugin in this build.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when `name` is given and no such built-in plugin exists.
    pub fn audit(
        &self,
        name: Option<&str>,
        include_all: bool,
    ) -> Result<PluginAuditReport, SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        {
            audit_with(
                &crate::plugin_host::builtin_registry(),
                &self.selection,
                &self.origins,
                name,
                include_all,
            )
        }
        #[cfg(not(feature = "plugins"))]
        {
            let _ = include_all;
            if let Some(name) = name {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "no plugin named `{name}`: {NO_PLUGINS}"
                )));
            }
            let warnings = if self.selection.is_empty() {
                Vec::new()
            } else {
                vec![format!("enabled plugins cannot run: {NO_PLUGINS}")]
            };
            Ok(PluginAuditReport {
                plugins: Vec::new(),
                warnings,
            })
        }
    }

    /// Writes this plugin selection onto `settings`.
    pub fn apply_to_settings(&self, settings: &mut Settings) {
        settings.plugins = self.selection.clone();
    }

    /// Applies this plugin selection onto `config`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when plugins are disabled in this build, or
    /// [`ErrorKind::Plugin`] when a plugin rejects the configuration.
    pub fn apply_to_config(
        &self,
        config: BrowserConfig,
    ) -> Result<BrowserConfig, SeleniumBaseError> {
        apply_to_config(config, &self.selection)
    }
}

/// Gives `config` the plugins `selection` names. The same as
/// `BrowserConfigBuilder::plugin_selection`, except that a build without the feature
/// `plugins` refuses a selection that is not empty instead of leaving it out of the
/// program, whichever features the caller has.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] when this build cannot run plugins, and
/// [`ErrorKind::Plugin`] for an unknown name or options a plugin refuses.
pub fn apply_to_config(
    config: BrowserConfig,
    selection: &PluginSelection,
) -> Result<BrowserConfig, SeleniumBaseError> {
    #[cfg(feature = "plugins")]
    {
        config.into_builder().plugin_selection(selection).build()
    }
    #[cfg(not(feature = "plugins"))]
    {
        selection.ensure_supported()?;
        Ok(config)
    }
}

/// Capability entry in a [`PluginAuditRow`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct PluginAuditCapability {
    /// Capability identifier (such as `launch.proxy`, `net.intercept`, `host.fs.read`).
    pub name: String,
    /// Risk tier (`low`, `medium`, `high`, `critical`).
    pub risk: String,
    /// Whether the host enforces this capability rather than relying on declaration alone.
    pub enforced: bool,
    /// Whether a project settings file cannot grant this capability without operator opt-in.
    pub requires_operator: bool,
    /// Whether the capability is optional rather than required.
    pub optional: bool,
}

/// Audit summary for one built-in plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct PluginAuditRow {
    /// Plugin name.
    pub name: String,
    /// Plugin category label.
    pub category: String,
    /// Whether the plugin is currently enabled in this selection.
    pub enabled: bool,
    /// Origin that turned the plugin on (`"not enabled"` when disabled).
    pub origin: String,
    /// Whether the enabling origin is trusted (`true` for CLI, env, user config, or disabled).
    pub trusted: bool,
    /// Highest capability risk tier (`none`, `low`, `medium`, `high`, `critical`).
    pub highest_risk: String,
    /// Declared required and optional capabilities.
    pub capabilities: Vec<PluginAuditCapability>,
    /// Operator-only capabilities requested by this plugin.
    pub operator_powers: Vec<String>,
    /// Launch seals declared by this plugin.
    pub seals: Vec<String>,
}

/// Capability and trust audit report returned by [`PluginChoice::audit`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct PluginAuditReport {
    /// Audited built-in plugins.
    pub plugins: Vec<PluginAuditRow>,
    /// Trust or availability warnings discovered during the audit.
    pub warnings: Vec<String>,
}

/// Audits `selection` and `origins` against `registry`.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] when `target` is given and absent from `registry`.
#[cfg(feature = "plugins")]
pub fn audit_with(
    registry: &Registry,
    selection: &PluginSelection,
    origins: &[PluginOrigin],
    target: Option<&str>,
    include_all: bool,
) -> Result<PluginAuditReport, SeleniumBaseError> {
    let descriptors: Vec<&Descriptor> = if let Some(name) = target {
        let descriptor = registry.get(name).ok_or_else(|| unknown(name, registry))?;
        vec![descriptor]
    } else {
        let all_names = registry.names();
        let show_all = include_all || selection.is_empty();
        all_names
            .into_iter()
            .filter(|name| show_all || selection.enabled().iter().any(|enabled| enabled == name))
            .filter_map(|name| registry.get(name))
            .collect()
    };

    let mut plugins = Vec::with_capacity(descriptors.len());
    let mut warnings = Vec::new();

    for descriptor in descriptors {
        let meta = descriptor.metadata();
        let name = descriptor.name();
        let origin_entry = origins.iter().find(|entry| entry.name == name);
        let enabled = selection.enabled().iter().any(|enabled| enabled == name);
        let (origin, trusted) = match origin_entry {
            Some(entry) => (
                entry.source.describe().to_owned(),
                entry.source.is_trusted(),
            ),
            None if enabled => ("enabled".to_owned(), true),
            None => ("not enabled".to_owned(), true),
        };

        let mut capabilities = Vec::new();
        let mut max_risk: Option<seleniumbase_rs_plugin::Risk> = None;
        for (set, optional) in [(&meta.capabilities, false), (&meta.optional, true)] {
            for capability in set.iter() {
                let risk = capability.risk();
                max_risk = Some(match max_risk {
                    Some(prev) => prev.max(risk),
                    None => risk,
                });
                let cap_name = capability.to_string();
                let requires_operator = needs_the_operator(&cap_name);
                capabilities.push(PluginAuditCapability {
                    name: cap_name,
                    risk: format!("{risk:?}").to_lowercase(),
                    enforced: capability.enforcement(false) == Enforcement::Enforced,
                    requires_operator,
                    optional,
                });
            }
        }

        let powers = operator_powers(registry, descriptor, selection);
        if enabled && !trusted && !powers.is_empty() {
            warnings.push(format!(
                "plugin `{name}` requests operator-only capabilities ({}) from untrusted origin ({origin})",
                powers.join(", ")
            ));
        }

        let seals: Vec<String> = [
            (Seals::PROXY, "proxy"),
            (Seals::CONTEXT_PROXY, "context-proxy"),
            (Seals::WEBRTC, "webrtc"),
            (Seals::HEADLESS, "headless"),
            (Seals::FULFILL, "fulfill"),
        ]
        .into_iter()
        .filter(|(seal, _)| meta.seals.contains(*seal))
        .map(|(_, label)| label.to_owned())
        .collect();

        let highest_risk = max_risk.map_or_else(
            || "none".to_owned(),
            |risk| format!("{risk:?}").to_lowercase(),
        );

        plugins.push(PluginAuditRow {
            name: name.to_owned(),
            category: category_of(meta),
            enabled,
            origin,
            trusted,
            highest_risk,
            capabilities,
            operator_powers: powers,
            seals,
        });
    }

    if target.is_none() {
        for name in selection.enabled() {
            if registry.get(name).is_none() {
                warnings.push(format!("enabled plugin `{name}` is not in this build"));
            }
        }
    }

    Ok(PluginAuditReport { plugins, warnings })
}

/// Formats a [`PluginAuditReport`] as a human-readable capability and trust table.
#[must_use]
pub fn format_audit(report: &PluginAuditReport) -> String {
    format_audit_for(report, TerminalCaps::PLAIN)
}

fn risk_style(risk: &str) -> Style {
    match risk {
        "high" | "critical" => palette::ERROR,
        "medium" => palette::WARNING,
        "low" => palette::DIM,
        _ => Style::PLAIN,
    }
}

/// Formats a [`PluginAuditReport`] adapted to `caps`.
#[must_use]
pub fn format_audit_for(report: &PluginAuditReport, caps: TerminalCaps) -> String {
    if report.plugins.is_empty() && report.warnings.is_empty() {
        return format!("No plugins: {NO_PLUGINS}.\n");
    }
    let mut out = String::new();
    if !report.plugins.is_empty() {
        let name_w = report
            .plugins
            .iter()
            .map(|row| row.name.len())
            .max()
            .unwrap_or(4)
            .max(4);
        let risk_w = 8;
        let hdr_name = Style::keyword().paint_for(format!("{:<name_w$}", "NAME"), caps);
        let hdr_enabled = Style::keyword().paint_for(format!("{:<7}", "ENABLED"), caps);
        let hdr_risk = Style::keyword().paint_for(format!("{:<risk_w$}", "MAX_RISK"), caps);
        let hdr_trust = Style::keyword().paint_for(format!("{:<10}", "TRUST"), caps);
        let hdr_caps = Style::keyword().paint_for("CAPABILITIES", caps);
        out.push_str(&format!(
            "{hdr_name}  {hdr_enabled}  {hdr_risk}  {hdr_trust}  {hdr_caps}\n"
        ));
        for row in &report.plugins {
            let enabled_raw = if row.enabled { "yes" } else { "no" };
            let trust_raw = if !row.enabled {
                "-"
            } else if row.trusted {
                "trusted"
            } else {
                "untrusted"
            };
            let caps_cell = if row.capabilities.is_empty() {
                palette::DIM.paint_for("-", caps)
            } else {
                row.capabilities
                    .iter()
                    .map(|cap| {
                        let mode_raw = if cap.enforced { "enforced" } else { "declared" };
                        let mode_styled = if cap.enforced {
                            palette::SUCCESS.paint_for(mode_raw, caps)
                        } else {
                            Style::reassigned().paint_for(mode_raw, caps)
                        };
                        let risk_styled = risk_style(&cap.risk).paint_for(&cap.risk, caps);
                        format!("{} ({risk_styled}, {mode_styled})", cap.name)
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let name_cell = Style::singleton().paint_for(format!("{:<name_w$}", row.name), caps);
            let enabled_cell = if row.enabled {
                palette::SUCCESS.paint_for(format!("{enabled_raw:<7}"), caps)
            } else {
                palette::DIM.paint_for(format!("{enabled_raw:<7}"), caps)
            };
            let risk_cell = risk_style(&row.highest_risk)
                .paint_for(format!("{:<risk_w$}", row.highest_risk), caps);
            let trust_cell = match trust_raw {
                "trusted" => palette::SUCCESS.paint_for(format!("{trust_raw:<10}"), caps),
                "untrusted" => palette::ERROR.paint_for(format!("{trust_raw:<10}"), caps),
                _ => palette::DIM.paint_for(format!("{trust_raw:<10}"), caps),
            };
            out.push_str(&format!(
                "{name_cell}  {enabled_cell}  {risk_cell}  {trust_cell}  {caps_cell}\n"
            ));
        }
    }
    if !report.warnings.is_empty() {
        out.push('\n');
        out.push_str(&palette::WARNING.paint_for("Warnings:", caps));
        out.push('\n');
        for warning in &report.warnings {
            out.push_str("  - ");
            push_env_highlighted_with(&mut out, warning, Style::PLAIN, caps);
            out.push('\n');
        }
    }
    out
}

mod ops;
#[cfg(all(test, feature = "plugins"))]
use ops::read_task_input_from;
#[cfg(feature = "plugins")]
pub use ops::{
    JsonlSink, TerminalPrompt, check_origins_with, check_selection_with, info_with, list_with,
    read_task_input, task_launch_options, task_launch_options_with, task_names_with,
};
#[cfg(feature = "plugins")]
use ops::{
    category_of, info_with_caps, list_with_caps, needs_the_operator, operator_powers, unknown,
};
pub use ops::{info, list};

#[cfg(test)]
mod tests;

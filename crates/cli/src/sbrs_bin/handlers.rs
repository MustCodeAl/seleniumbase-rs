use super::*;

/// Which importer `import_script` runs.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ScriptTool {
    Playwright,
    Puppeteer,
}

/// `sbrs import-playwright` and `sbrs import-puppeteer`: the Rust goes to
/// `output` or standard output, one diagnostic line per placeholder comment to standard
/// error. As with `import-python`, a gap is a warning and the exit status is
/// 0; a statement the importer could not read at all is an error (status 1);
/// a file it cannot read fails with the I/O status, and a source it refuses
/// (too large, the wrong tool) with status 2.
pub(crate) async fn import_script(
    tool: ScriptTool,
    file: &str,
    output: Option<&str>,
    language: Option<ScriptLanguage>,
    test_name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let source = tokio::fs::read_to_string(file)
        .await
        .map_err(|error| failure::wrap_io_error(error, format!("failed to read {file}")))?;
    let path = Path::new(file);
    let default_name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("imported_test");
    let options = ScriptImportOptions {
        language: language.or_else(|| ScriptLanguage::from_path(path)),
        test_name: test_name.unwrap_or(default_name).to_owned(),
    };
    let (result, name) = match tool {
        ScriptTool::Playwright => (import_playwright(&source, &options)?, "Playwright"),
        ScriptTool::Puppeteer => (import_puppeteer(&source, &options)?, "Puppeteer"),
    };
    if let Some(path) = output {
        tokio::fs::write(path, &result.rust).await?;
    } else {
        output::write_code_stdout(
            &result.rust,
            seleniumbase_rs::common::color::SyntaxLanguage::Rust,
            None,
        )?;
    }
    let diag_caps = seleniumbase_rs::common::color::TerminalCaps::detect_stderr();
    for diagnostic in &result.diagnostics {
        let sev_style = match diagnostic.severity {
            ImportSeverity::Error => seleniumbase_rs::common::color::palette::ERROR,
            ImportSeverity::Warning => seleniumbase_rs::common::color::palette::WARNING,
        };
        let label = sev_style.paint_for(format!("{:?}", diagnostic.severity), diag_caps);
        let loc = seleniumbase_rs::common::color::palette::PATH
            .paint_for(format!("line {}", diagnostic.line), diag_caps);
        let msg = seleniumbase_rs::common::color::sanitize(&diagnostic.message);
        anstream::eprintln!("{label} at {loc}: {msg}");
    }
    if result
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == ImportSeverity::Error)
    {
        return Err(format!("{name} import completed with errors; review generated TODOs.").into());
    }
    Ok(())
}

/// What `sbrs completions` writes: a shell script, IDE-style completion spec (`usage-ide-completions`),
/// MCP tool catalog or server codegen (`usage-mcp-bridge`), the usage KDL spec, or the man page.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum CompletionFormat {
    Bash,
    Zsh,
    Fish,
    Elvish,
    Powershell,
    /// Warp Terminal TypeScript completion spec (`withfig/autocomplete` `Fig.Spec`).
    Warp,
    /// Microsoft Inshellisense TypeScript completion spec (`withfig/autocomplete` `Fig.Spec`).
    Inshellisense,
    /// Microsoft Inshellisense JSON completion spec (`withfig/autocomplete` `Fig.Spec`).
    #[usage(name = "inshellisense-json")]
    InshellisenseJson,
    /// Carapace multi-shell YAML completion spec (`carapace-spec`).
    Carapace,
    /// Nushell typed `export extern` completion module.
    #[usage(visible_alias = "nu")]
    Nushell,
    /// Warp Terminal Workflows YAML (`~/.warp/workflows/sbrs.yaml`).
    #[usage(name = "warp-workflows")]
    WarpWorkflows,
    /// Open-source `withfig/autocomplete` (`Fig.Spec`) TypeScript completion module
    /// (consumed by Warp Terminal and Microsoft Inshellisense).
    Fig,
    /// JSON MCP tool descriptor catalog generated via `usage-mcp-bridge`.
    #[usage(name = "mcp-schema")]
    McpSchema,
    /// Generated `rmcp` MCP server Rust module via `usage-mcp-bridge`.
    #[usage(name = "mcp-rmcp")]
    McpRmcp,
    /// Generated `rust-mcp-sdk` MCP server Rust module via `usage-mcp-bridge`.
    #[usage(name = "mcp-rust-sdk")]
    McpRustSdk,
    /// A usage spec (KDL) for jdx/usage and mise, which turn it into completions,
    /// Markdown and man pages.
    Usage,
    /// The man page of `sbrs` (roff), the same page as `man/man1/sbrs.1` of the repository:
    /// write it to a `man1` folder of `MANPATH` and `man sbrs` reads it.
    Man,
}

/// The usage spec, generated from the declarations above by a test in this file.
pub(crate) const USAGE_SPEC: &str = include_str!("../../assets/sbrs.usage.kdl");

/// The man page of `sbrs`, which usage writes from the usage spec: a test keeps the file current.
pub(crate) const MAN_PAGE: &str = include_str!("../../assets/sbrs.1");

impl CompletionFormat {
    /// The shell this format is for, or `None` for IDE-style, usage, and man outputs.
    pub(crate) fn shell(self) -> Option<usage::complete::Shell> {
        use usage::complete::Shell;
        match self {
            Self::Bash => Some(Shell::Bash),
            Self::Zsh => Some(Shell::Zsh),
            Self::Fish => Some(Shell::Fish),
            Self::Elvish => Some(Shell::Elvish),
            Self::Powershell => Some(Shell::PowerShell),
            Self::Warp
            | Self::Inshellisense
            | Self::InshellisenseJson
            | Self::Carapace
            | Self::Nushell
            | Self::WarpWorkflows
            | Self::Fig
            | Self::McpSchema
            | Self::McpRmcp
            | Self::McpRustSdk
            | Self::Usage
            | Self::Man => None,
        }
    }

    /// Resolves the standard user install destination for `sbrs completions <target> --install`.
    pub(crate) fn install_path_in(
        self,
        home: &Path,
        xdg_config: Option<&Path>,
        xdg_data: Option<&Path>,
        homebrew_zsh_dir: Option<&Path>,
    ) -> Result<PathBuf, seleniumbase_rs::SeleniumBaseError> {
        let config_dir = xdg_config
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".config"));
        let data_dir = xdg_data
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let path = match self {
            Self::Zsh => {
                if let Some(brew_dir) = homebrew_zsh_dir {
                    brew_dir.join("_sbrs")
                } else {
                    data_dir.join("zsh").join("site-functions").join("_sbrs")
                }
            }
            Self::Bash => data_dir
                .join("bash-completion")
                .join("completions")
                .join("sbrs"),
            Self::Fish => config_dir
                .join("fish")
                .join("completions")
                .join("sbrs.fish"),
            Self::Elvish => config_dir.join("elvish").join("lib").join("sbrs.elv"),
            Self::Powershell => config_dir
                .join("powershell")
                .join("completions")
                .join("sbrs.ps1"),
            Self::Warp | Self::Fig => home
                .join(".fig")
                .join("autocomplete")
                .join("src")
                .join("sbrs.ts"),
            Self::WarpWorkflows => home.join(".warp").join("workflows").join("sbrs.yaml"),
            Self::Inshellisense => home.join(".inshellisense").join("specs").join("sbrs.ts"),
            Self::InshellisenseJson => home.join(".inshellisense").join("specs").join("sbrs.json"),
            Self::Carapace => config_dir.join("carapace").join("specs").join("sbrs.yaml"),
            Self::Nushell => config_dir
                .join("nushell")
                .join("completions")
                .join("sbrs.nu"),
            Self::Usage => config_dir
                .join("usage")
                .join("specs")
                .join("sbrs.usage.kdl"),
            Self::Man => data_dir.join("man").join("man1").join("sbrs.1"),
            Self::McpSchema | Self::McpRmcp | Self::McpRustSdk => {
                return Err(seleniumbase_rs::SeleniumBaseError::invalid_config(
                    "`--install` is not supported for MCP schema/codegen targets; redirect stdout to a file instead",
                ));
            }
        };
        Ok(path)
    }

    /// Resolves the install path using the current user's home and XDG environment.
    pub(crate) fn install_path(self) -> Result<PathBuf, seleniumbase_rs::SeleniumBaseError> {
        let home = dirs::home_dir().ok_or_else(|| {
            seleniumbase_rs::SeleniumBaseError::invalid_config(
                "could not locate the user home directory for completion install",
            )
        })?;
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let xdg_data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let homebrew_zsh = [
            Path::new("/opt/homebrew/share/zsh/site-functions"),
            Path::new("/usr/local/share/zsh/site-functions"),
        ]
        .into_iter()
        .find(|dir| dir.is_dir() && tempfile::NamedTempFile::new_in(dir).is_ok());
        self.install_path_in(
            &home,
            xdg_config.as_deref(),
            xdg_data.as_deref(),
            homebrew_zsh,
        )
    }

    /// Maps IDE-style terminal targets to [`usage_ide_completions::IdeTarget`].
    pub(crate) fn ide_target(self) -> Option<usage_ide_completions::IdeTarget> {
        use usage_ide_completions::IdeTarget;
        match self {
            Self::Warp => Some(IdeTarget::Warp),
            Self::Inshellisense => Some(IdeTarget::Inshellisense),
            Self::InshellisenseJson => Some(IdeTarget::InshellisenseJson),
            Self::Carapace => Some(IdeTarget::Carapace),
            Self::Nushell => Some(IdeTarget::Nushell),
            Self::WarpWorkflows => Some(IdeTarget::WarpWorkflows),
            Self::Bash
            | Self::Zsh
            | Self::Fish
            | Self::Elvish
            | Self::Powershell
            | Self::Fig
            | Self::McpSchema
            | Self::McpRmcp
            | Self::McpRustSdk
            | Self::Usage
            | Self::Man => None,
        }
    }
}

/// The plugins a command line asks for: the `[plugins]` table of the settings file and
/// `SB_PLUGINS` (nothing else of the settings is read), with `--plugin` and `--plugin-opt`
/// on top, and where each name came from.
pub(crate) fn plugin_choice(
    args: &Cli,
) -> Result<PluginChoice, seleniumbase_rs::SeleniumBaseError> {
    PluginChoice::load_with_flags(
        args.config.as_deref(),
        &args.plugin_flags.plugin,
        &args.plugin_opt,
        args.plugin_flags.no_plugins,
    )
}

/// `sbrs plugin` lifecycle & runtime commands (`list`, `info`, `install`, `uninstall`,
/// `enable`, `disable`, `upgrade`, `search`, `directory`, `run`).
pub(crate) fn format_plugin_upgrade(
    store_dir: &Path,
    name: Option<&str>,
    caps: seleniumbase_rs::common::color::TerminalCaps,
) -> Result<String, Box<dyn std::error::Error>> {
    use seleniumbase_rs::common::color::{Style, palette};

    let outcomes = seleniumbase_rs::cli::plugin_manager::upgrade_plugins(store_dir, name)?;
    if outcomes.is_empty() {
        return Ok("No user-installed plugins to upgrade.\n".to_owned());
    }
    let mut buf = String::new();
    for outcome in outcomes {
        let name_cell = Style::singleton().paint_for(format!("{:<20}", outcome.name), caps);
        let ver_cell = palette::DIM.paint_for(format!("v{:<10}", outcome.version), caps);
        buf.push_str(&format!("{name_cell}  {ver_cell}  {}\n", outcome.detail));
    }
    Ok(buf)
}

pub(crate) fn format_plugin_search(
    store_dir: &Path,
    query: Option<&str>,
    caps: seleniumbase_rs::common::color::TerminalCaps,
) -> Result<String, Box<dyn std::error::Error>> {
    use seleniumbase_rs::common::color::{Style, palette};

    let hits = seleniumbase_rs::cli::plugin_manager::search_plugins(store_dir, query)?;
    if hits.is_empty() {
        return Ok("No matching plugins found.\n".to_owned());
    }
    let header = format!(
        "{}  {}  {}  {}\n",
        Style::keyword().paint_for(format!("{:<20}", "NAME"), caps),
        Style::keyword().paint_for(format!("{:<22}", "SOURCE"), caps),
        Style::keyword().paint_for(format!("{:<9}", "INSTALLED"), caps),
        Style::keyword().paint_for("SUMMARY", caps),
    );
    let mut buf = header;
    for hit in hits {
        let inst_raw = if hit.installed { "yes" } else { "no" };
        let name_cell = Style::singleton().paint_for(format!("{:<20}", hit.name), caps);
        let source_cell = palette::DIM.paint_for(format!("{:<22}", hit.source_label), caps);
        let inst_cell = if hit.installed {
            palette::SUCCESS.paint_for(format!("{inst_raw:<9}"), caps)
        } else {
            palette::DIM.paint_for(format!("{inst_raw:<9}"), caps)
        };
        buf.push_str(&format!(
            "{name_cell}  {source_cell}  {inst_cell}  {}\n",
            hit.summary
        ));
    }
    Ok(buf)
}

pub(crate) async fn run_plugin(
    command: &PluginCommand,
    args: &Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    use seleniumbase_rs::common::color::{Style, TerminalCaps, palette};

    let caps = TerminalCaps::detect_stdout();
    let choice = plugin_choice(args)?;
    let store_dir = seleniumbase_rs::cli::plugin_manager::resolve_plugins_dir(
        args.plugin_flags.plugins_dir.as_deref(),
    );
    let text = match command {
        PluginCommand::List => {
            let mut out = choice.list_for(caps);
            if let Ok(Some(extra)) =
                seleniumbase_rs::cli::plugin_manager::format_installed_section_for(&store_dir, caps)
            {
                out.push_str(&extra);
            }
            out
        }
        PluginCommand::Info(info) => choice.info_for(&info.name, caps)?,
        PluginCommand::Run(run) => return run_plugin_task(run, args).await,
        PluginCommand::Install(install) => {
            let outcome = seleniumbase_rs::cli::plugin_manager::install_plugin(
                &store_dir,
                &install.source,
                install.name.as_deref(),
                seleniumbase_rs::cli::plugin_manager::InstallPolicy::from_force(install.force),
            )?;
            format!("{}\n", outcome.message)
        }
        PluginCommand::Uninstall(target) => {
            let removed =
                seleniumbase_rs::cli::plugin_manager::uninstall_plugin(&store_dir, &target.name)?;
            format!(
                "Removed plugin `{}` ({})\n",
                Style::singleton().paint_for(&target.name, caps),
                palette::PATH.paint_for(removed.display(), caps),
            )
        }
        PluginCommand::Upgrade(upgrade) => {
            format_plugin_upgrade(&store_dir, upgrade.name.as_deref(), caps)?
        }
        PluginCommand::Search(search) => {
            format_plugin_search(&store_dir, search.query.as_deref(), caps)?
        }
        PluginCommand::Enable(target) | PluginCommand::Disable(target) => {
            let state = if matches!(command, PluginCommand::Enable(_)) {
                seleniumbase_rs::cli::plugin_manager::PluginState::Enabled
            } else {
                seleniumbase_rs::cli::plugin_manager::PluginState::Disabled
            };
            let msg = seleniumbase_rs::cli::plugin_manager::set_plugin_enabled(
                &store_dir,
                &target.name,
                state,
            )?;
            format!("{msg}\n")
        }
        PluginCommand::Directory(dir) => {
            let info = seleniumbase_rs::cli::plugin_manager::directory_info(
                &store_dir,
                seleniumbase_rs::cli::plugin_manager::DirectoryPolicy::from_ensure(dir.ensure),
            )?;
            let exists_styled = if info.exists {
                palette::SUCCESS.paint_for("yes", caps)
            } else {
                palette::DIM.paint_for("no", caps)
            };
            format!(
                "{} {}\n{} {}\n{} {}\n{} {}\n{} {}\n",
                palette::DIM.paint_for("Plugins directory:", caps),
                palette::PATH.paint_for(info.root.display(), caps),
                palette::DIM.paint_for("Installed folder: ", caps),
                palette::PATH.paint_for(info.installed_dir.display(), caps),
                palette::DIM.paint_for("Registry file:    ", caps),
                palette::PATH.paint_for(info.registry_path.display(), caps),
                palette::DIM.paint_for("Exists:           ", caps),
                exists_styled,
                palette::DIM.paint_for("Installed plugins:", caps),
                info.installed_count
            )
        }
        PluginCommand::Verify(verify) => {
            return run_plugin_verify(&choice, &store_dir, verify, caps);
        }
        PluginCommand::Sync(sync) => {
            return run_plugin_sync(&store_dir, sync, caps);
        }
        PluginCommand::Audit(audit) => {
            return run_plugin_audit(&choice, &store_dir, audit, caps);
        }
        // `parse_command_line` has turned these words into `plugin run` or refused them.
        PluginCommand::External(words) => {
            let name = words
                .first()
                .map(|word| word.to_string_lossy().into_owned());
            return Err(ArgumentError::new(
                plugin_catalog::PARENT,
                format!("unrecognized subcommand '{}'", name.unwrap_or_default()),
            )
            .into());
        }
    };
    output::write_stdout_for(caps, &text)?;
    Ok(())
}

fn run_plugin_verify(
    choice: &PluginChoice,
    store_dir: &Path,
    args: &PluginVerifyArgs,
    caps: seleniumbase_rs::common::color::TerminalCaps,
) -> Result<(), Box<dyn std::error::Error>> {
    use seleniumbase_rs::common::color::{Style, palette};

    let config_error = if args.name.is_none() {
        choice.check().err().map(|err| err.to_string())
    } else {
        None
    };

    let registry = seleniumbase_rs::cli::plugin_manager::load_registry(store_dir)?;
    let builtin_only = args.name.as_deref().is_some_and(|name| {
        let normalized = seleniumbase_rs::cli::plugin_manager::validate_name(name)
            .unwrap_or_else(|_| name.to_owned());
        !registry.plugins.contains_key(&normalized) && choice.info(name).is_ok()
    });

    if builtin_only {
        let name = args.name.as_deref().unwrap_or_default();
        if args.json {
            output::write_json_stdout(&json!({
                "ok": true,
                "builtin": name,
                "store_dir": store_dir.display().to_string(),
                "plugins": [],
                "untracked_dirs": [],
            }))?;
        } else {
            let ok_tag = palette::SUCCESS.paint_for("ok", caps);
            let name_styled = Style::singleton().paint_for(name, caps);
            let note = Style::inferred().paint_for("(built-in plugin verified)", caps);
            output::write_stdout_for(caps, &format!("{ok_tag}    {name_styled} {note}\n"))?;
        }
        return Ok(());
    }

    let report =
        seleniumbase_rs::cli::plugin_manager::verify_plugins(store_dir, args.name.as_deref())?;
    let all_ok = report.is_clean() && config_error.is_none();

    if args.json {
        output::write_json_stdout(&json!({
            "ok": all_ok,
            "store_dir": store_dir.display().to_string(),
            "config_error": config_error,
            "plugins": report.plugins,
            "untracked_dirs": report.untracked_dirs,
        }))?;
    } else {
        let mut rendered = String::new();
        if let Some(err) = &config_error {
            rendered.push_str(&format!(
                "{}  {}  {err}\n",
                palette::ERROR.paint_for("FAIL", caps),
                Style::keyword().paint_for("config", caps),
            ));
        }
        if report.plugins.is_empty() && report.untracked_dirs.is_empty() && config_error.is_none() {
            rendered.push_str(&format!(
                "{}    plugin store at {} is clean (0 user plugins installed)\n",
                palette::SUCCESS.paint_for("ok", caps),
                palette::PATH.paint_for(store_dir.display(), caps),
            ));
        }
        for plugin in &report.plugins {
            let name_cell = Style::singleton().paint_for(format!("{:<20}", plugin.name), caps);
            let ver_cell = palette::DIM.paint_for(format!("v{}", plugin.version), caps);
            if plugin.ok {
                rendered.push_str(&format!(
                    "{}    {name_cell}  {ver_cell}\n",
                    palette::SUCCESS.paint_for("ok", caps),
                ));
            } else {
                rendered.push_str(&format!(
                    "{}  {name_cell}  {ver_cell}  {}\n",
                    palette::ERROR.paint_for("FAIL", caps),
                    Style::invalid_expr().paint_for(plugin.issues.join("; "), caps),
                ));
            }
        }
        for untracked in &report.untracked_dirs {
            rendered.push_str(&format!(
                "{}  {:<20}  untracked directory in installed/ (run `sbrs plugin sync`)\n",
                palette::WARNING.paint_for("WARN", caps),
                Style::singleton().paint_for(untracked, caps),
            ));
        }
        output::write_stdout_for(caps, &rendered)?;
    }

    if !all_ok {
        return Err("plugin verification failed".into());
    }
    Ok(())
}

fn run_plugin_sync(
    store_dir: &Path,
    args: &PluginSyncArgs,
    caps: seleniumbase_rs::common::color::TerminalCaps,
) -> Result<(), Box<dyn std::error::Error>> {
    use seleniumbase_rs::common::color::{Style, palette};

    let report = seleniumbase_rs::cli::plugin_manager::sync_plugins(
        store_dir,
        args.name.as_deref(),
        args.prune,
    )?;
    if args.json {
        output::write_json_stdout(&json!({
            "store_dir": store_dir.display().to_string(),
            "entries": report.entries,
        }))?;
    } else if report.entries.is_empty() {
        let rendered = format!(
            "Plugin store at {} is already synchronized (0 entries).\n",
            palette::PATH.paint_for(store_dir.display(), caps),
        );
        output::write_stdout_for(caps, &rendered)?;
    } else {
        let mut rendered = String::new();
        for entry in &report.entries {
            let action_style = match entry.action.as_str() {
                "missing" => palette::ERROR,
                "pruned" => palette::WARNING,
                "synced" | "reinstalled" | "registered" => palette::SUCCESS,
                _ => Style::keyword(),
            };
            let action_cell = action_style.paint_for(format!("{:<12}", entry.action), caps);
            let name_cell = Style::singleton().paint_for(format!("{:<20}", entry.name), caps);
            rendered.push_str(&format!("{action_cell}  {name_cell}  {}\n", entry.detail));
        }
        output::write_stdout_for(caps, &rendered)?;
    }
    Ok(())
}

fn run_plugin_audit(
    choice: &PluginChoice,
    store_dir: &Path,
    args: &PluginAuditArgs,
    caps: seleniumbase_rs::common::color::TerminalCaps,
) -> Result<(), Box<dyn std::error::Error>> {
    let report = choice.audit(args.name.as_deref(), args.all)?;
    let registry = seleniumbase_rs::cli::plugin_manager::load_registry(store_dir)?;
    if args.json {
        let installed: Vec<Value> = registry
            .plugins
            .values()
            .filter(|plugin| args.name.as_deref().is_none_or(|name| plugin.name == name))
            .map(|plugin| {
                json!({
                    "name": plugin.name,
                    "version": plugin.version,
                    "enabled": plugin.enabled,
                    "origin": plugin.origin,
                    "installed_path": plugin.installed_path.display().to_string(),
                    "present": plugin.installed_path.is_dir(),
                })
            })
            .collect();
        output::write_json_stdout(&json!({
            "store_dir": store_dir.display().to_string(),
            "builtin": report.plugins,
            "installed": installed,
            "warnings": report.warnings,
        }))?;
        return Ok(());
    }

    let mut out = plugin_cmd::format_audit_for(&report, caps);
    if args.name.is_none()
        && let Ok(Some(extra)) =
            seleniumbase_rs::cli::plugin_manager::format_installed_section_for(store_dir, caps)
    {
        out.push_str(&extra);
    }
    output::write_stdout_for(caps, &out)?;
    Ok(())
}

/// Adds the option `variable` with the text `value` to `options` when the flag was given.
pub(crate) fn give(
    options: &mut Vec<(&'static str, String)>,
    variable: &'static str,
    value: Option<String>,
) {
    if let Some(value) = value {
        options.push((variable, value));
    }
}

/// Adds the option `variable` as `true` or `false` to `options` when the flag was given.
pub(crate) fn give_switch(
    options: &mut Vec<(&'static str, String)>,
    variable: &'static str,
    on: Option<bool>,
) {
    give(options, variable, on.map(|on| on.to_string()));
}

/// `sbrs plugin run NAME`: launches a browser with the plugins the command line names and the
/// plugin `NAME`, runs the task of `NAME` on it, and closes it. The results go to `--out` (or
/// standard output) as JSON lines; the summary of the task goes to standard error.
pub(crate) fn load_settings(
    config_path: Option<&str>,
) -> Result<Settings, Box<dyn std::error::Error>> {
    Ok(match config_path {
        Some(path) => Settings::load_from(path)?,
        None => Settings::load()?,
    })
}

pub(crate) fn push_common_browser_options(
    options: &mut Vec<(&'static str, String)>,
    args: &Cli,
    proxy: Option<String>,
    start_page: Option<String>,
) {
    give(
        options,
        "SB_BROWSER",
        args.browser.map(|browser| browser.name().to_owned()),
    );
    give_switch(
        options,
        "SB_HEADLESS",
        args.headless
            .then_some(true)
            .or_else(|| args.headed.then_some(false)),
    );
    give(
        options,
        "SB_USER_AGENT",
        args.user_agent.clone().or_else(|| args.agent.clone()),
    );
    give(options, "SB_LOCALE", args.locale.clone());
    give_switch(options, "SB_AD_BLOCK", args.ad_block.then_some(true));
    give(options, "SB_PROXY", proxy);
    give(options, "SB_USER_DATA_DIR", args.user_data_dir.clone());
    give(options, "SB_EXTENSION_DIR", args.extension_dir.clone());
    give(
        options,
        FINGERPRINT_ENV,
        args.fingerprint
            .as_ref()
            .map(|file| file.display().to_string()),
    );
    give(options, START_PAGE_ENV, start_page);
}

#[cfg(feature = "plugins")]
pub(crate) async fn run_plugin_task(
    run: &PluginRunArgs,
    args: &Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    use seleniumbase_rs::plugin_host;

    // The task's plugin is named by the command line, whatever else turned it on.
    let mut names = args.plugin_flags.plugin.clone();
    if !names.contains(&run.name) {
        names.push(run.name.clone());
    }
    let choice = PluginChoice::load_with_flags(
        args.config.as_deref(),
        &names,
        &args.plugin_opt,
        args.plugin_flags.no_plugins,
    )?;

    let mut settings = load_settings(args.config.as_deref())?;
    let mut options: Vec<(&'static str, String)> = Vec::new();
    let proxy = resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?;
    let start_page = args.start_page.as_deref().map(start_page_url).transpose()?;
    push_common_browser_options(&mut options, args, proxy, start_page);
    SettingsOverrides { options }.try_apply(&mut settings)?;
    settings.check_fingerprint()?;
    choice.apply_to_settings(&mut settings);

    // Every mistake in the name, the options and the input is reported before a browser starts.
    let options = plugin_cmd::task_launch_options(settings, &run.name)?;
    // After the options, so that a name with no task is told with the names that have one.
    choice.check()?;
    choice.log();

    let input = plugin_cmd::read_task_input(run.input.as_deref())?;
    let sink = plugin_cmd::JsonlSink::open(run.out.as_deref())?;

    match plugin_host::run_task(
        options,
        &run.name,
        &input,
        &sink,
        &plugin_cmd::TerminalPrompt,
    )
    .await?
    {
        Outcome::Completed(summary) => {
            output::write_json_stderr(&summary)?;
            Ok(())
        }
        Outcome::Interrupted(signal) => {
            eprintln!("{signal}: the task `{}` was stopped", run.name);
            std::process::exit(signal.exit_code());
        }
    }
}

/// `sbrs plugin run NAME` in a build without plugins: there is none to run.
#[cfg(not(feature = "plugins"))]
pub(crate) async fn run_plugin_task(
    run: &PluginRunArgs,
    _args: &Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    plugin_cmd::info(&run.name, &PluginSelection::new())?;
    Ok(())
}

pub(crate) async fn run_import_python(
    file: &str,
    output: Option<&str>,
    source: ImportSourceArg,
    test_name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let python = tokio::fs::read_to_string(file)
        .await
        .map_err(|error| failure::wrap_io_error(error, format!("failed to read {file}")))?;
    let default_name = std::path::Path::new(file)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("imported_python_test");
    let result = import_python(
        &python,
        &ImportOptions {
            source: match source {
                ImportSourceArg::Auto => PythonSource::Auto,
                ImportSourceArg::SeleniumBase => PythonSource::SeleniumBase,
                ImportSourceArg::Selenium => PythonSource::Selenium,
            },
            test_name: test_name.unwrap_or(default_name).to_owned(),
        },
    );
    if let Some(path) = output {
        tokio::fs::write(path, &result.rust).await?;
    } else {
        output::write_code_stdout(
            &result.rust,
            seleniumbase_rs::common::color::SyntaxLanguage::Rust,
            None,
        )?;
    }
    let diag_caps = seleniumbase_rs::common::color::TerminalCaps::detect_stderr();
    for diagnostic in &result.diagnostics {
        let sev_style = match diagnostic.severity {
            ImportSeverity::Error => seleniumbase_rs::common::color::palette::ERROR,
            ImportSeverity::Warning => seleniumbase_rs::common::color::palette::WARNING,
        };
        let label = sev_style.paint_for(format!("{:?}", diagnostic.severity), diag_caps);
        let loc = seleniumbase_rs::common::color::palette::PATH
            .paint_for(format!("line {}", diagnostic.line), diag_caps);
        let msg = seleniumbase_rs::common::color::sanitize(&diagnostic.message);
        anstream::eprintln!("{label} at {loc}: {msg}");
    }
    if result
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == ImportSeverity::Error)
    {
        return Err("Python import completed with errors; review generated TODOs.".into());
    }
    Ok(())
}

pub(crate) async fn try_run_scaffold_or_import(
    args: &Cli,
) -> Result<bool, Box<dyn std::error::Error>> {
    match &args.command {
        Commands::ImportPython {
            file,
            output,
            source,
            test_name,
        } => {
            run_import_python(file, output.as_deref(), *source, test_name.as_deref()).await?;
        }
        Commands::ImportPlaywright {
            file,
            output,
            language,
            test_name,
        } => {
            import_script(
                ScriptTool::Playwright,
                file,
                output.as_deref(),
                language.map(ScriptLanguage::from),
                test_name.as_deref(),
            )
            .await?;
        }
        Commands::ImportPuppeteer {
            file,
            output,
            language,
            test_name,
        } => {
            import_script(
                ScriptTool::Puppeteer,
                file,
                output.as_deref(),
                language.map(ScriptLanguage::from),
                test_name.as_deref(),
            )
            .await?;
        }
        Commands::Mkdir(mkdir) => report_created(
            mkdir
                .suite()
                .and_then(|suite| suite.create(&here(mkdir.force))),
        ),
        Commands::Mkfile(mkfile) => {
            mkfile.check()?;
            report_created(
                mkfile
                    .test_file()
                    .and_then(|test| test.create(&here(mkfile.force)))
                    .map(|path| vec![path]),
            );
        }
        Commands::Mkpres(mkpres) => report_created(
            mkpres
                .presentation_file()
                .and_then(|deck| deck.create(&here(mkpres.force)))
                .map(|path| vec![path]),
        ),
        Commands::Mkchart(mkchart) => report_created(
            mkchart
                .chart_file()
                .and_then(|chart| chart.create(&here(mkchart.force)))
                .map(|path| vec![path]),
        ),
        Commands::Translate(translate) => translate.run()?,
        Commands::Print(print) => print.run()?,
        Commands::Convert(convert) => convert.run()?,
        Commands::ExtractObjects(objects) => objects.run()?,
        Commands::InjectObjects(objects) => objects.inject()?,
        Commands::Objectify(objects) => objects.objectify()?,
        Commands::RevertObjects(objects) => objects.run()?,
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_offline_command(
    args: &Cli,
) -> Result<bool, Box<dyn std::error::Error>> {
    if try_run_scaffold_or_import(args).await? {
        return Ok(true);
    }
    match &args.command {
        Commands::Completions { shell, install } => {
            let completion = if let Some(shell_target) = shell.shell() {
                Cli::completion_script(shell_target)
            } else if let Some(ide_target) = shell.ide_target() {
                fig::render_target(Cli::spec(), ide_target)
            } else {
                match shell {
                    CompletionFormat::McpSchema => fig::render_mcp_schema(Cli::spec())?,
                    CompletionFormat::McpRmcp => fig::render_mcp_rmcp(Cli::spec())?,
                    CompletionFormat::McpRustSdk => fig::render_mcp_rust_sdk(Cli::spec())?,
                    CompletionFormat::Usage => USAGE_SPEC.to_owned(),
                    CompletionFormat::Man => MAN_PAGE.to_owned(),
                    _ => fig::spec(Cli::spec()),
                }
            };
            if *install {
                let dest = shell.install_path()?;
                if let Some(parent) = dest.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                tokio::fs::write(&dest, completion.as_bytes()).await?;
                let style = DoctorPalette::stdout();
                println!(
                    "{} {}",
                    style.ok("Installed completions to"),
                    style.path(dest.display())
                );
            } else {
                std::io::stdout().write_all(completion.as_bytes())?;
            }
        }
        Commands::Upgrade(upgrade) => {
            let opts = crate::upgrade::SelfUpgradeOptions {
                check: upgrade.check,
                dry_run: upgrade.dry_run,
                version: upgrade.version.clone(),
                method: upgrade.method.into_method(),
                force: upgrade.force,
                json: upgrade.json,
                ..crate::upgrade::SelfUpgradeOptions::default()
            };
            let mut out = std::io::stdout();
            let mut err = std::io::stderr();
            match crate::upgrade::run_self_upgrade(&opts, &mut out, &mut err).await {
                0 => {}
                status => std::process::exit(status),
            }
        }
        Commands::GridHub(grid) => run_grid(GridRole::Hub, grid).await?,
        Commands::GridNode(grid) => run_grid(GridRole::Node, grid).await?,
        Commands::Proxy(proxy) => proxy::run(proxy).await?,
        Commands::Download(download) => run_download(&download.command).await?,
        Commands::Report(report) => report::run(report).await?,
        Commands::Encrypt { text: None } if crypto::prompts() => {
            crypto::interactive(crypto::Kind::Encrypt).await?;
        }
        Commands::Decrypt { token: None } if crypto::prompts() => {
            crypto::interactive(crypto::Kind::Decrypt).await?;
        }
        Commands::Devtools { .. } => run_devtools(args).await?,
        Commands::Session(session) => crate::session::run(session, args).await?,
        #[cfg(feature = "tui")]
        Commands::Recorder => run_recorder_app(args)?,
        #[cfg(not(feature = "tui"))]
        Commands::Recorder => no_terminal_ui(),
        Commands::Options(options) => print!("{}", browser_flags::options_listing(options)),
        Commands::BddOptions => print!("{}", behave_options::render()),
        Commands::Methods => print!("{}", info::methods_listing()),
        Commands::Prompt(options) => run_prompt(options, args).await?,
        Commands::Drivers(drivers) => crate::drivers::run_drivers(drivers, args).await?,
        Commands::Plugin(plugin) => run_plugin(&plugin.command, args).await?,
        Commands::Trace(TraceArgs {
            command: TraceCommand::Show(show),
        }) => match trace::show(&show.folder, show.print) {
            0 => {}
            status => std::process::exit(status),
        },
        Commands::Har(HarArgs {
            command: HarCommand::Convert(convert),
        }) => {
            har::convert(
                &convert.from,
                convert.format.into(),
                convert.out.as_deref(),
                convert.name.as_deref(),
            )?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) struct PreparedRun {
    pub(crate) config: BrowserConfig,
    pub(crate) settings: Settings,
    pub(crate) overrides: SettingsOverrides,
    pub(crate) after: PageEnd,
    pub(crate) selection: PluginSelection,
    pub(crate) start_page_set: bool,
    pub(crate) forward_plugins: bool,
    pub(crate) plugins_dir: Option<PathBuf>,
}

pub(crate) fn collect_browser_overrides(
    args: &Cli,
    proxy: Option<String>,
    start_page_flag: Option<String>,
) -> Result<Vec<(&'static str, String)>, Box<dyn std::error::Error>> {
    let mut browser_options = args
        .browser_flags
        .options()
        .map_err(|message| ArgumentError::new(&command_name(&args.command), message))?;
    browser_options.extend(args.recorder.options());
    let has_shorthand = browser_options
        .iter()
        .any(|(name, _)| *name == "SB_BROWSER");
    if (args.browser.is_some() || args.vivaldi) && has_shorthand
        || (args.browser.is_some() && args.vivaldi)
    {
        return Err(ArgumentError::new(
            &command_name(&args.command),
            "choose --browser or a browser flag such as --firefox, not both",
        )
        .into());
    }
    if args.vivaldi {
        browser_options.push(("SB_BROWSER", "vivaldi".to_owned()));
    }
    let gives = |variable: &str| browser_options.iter().any(|(name, _)| *name == variable);
    if args.webdriver.is_some() && gives("SB_SERVER") {
        return Err(ArgumentError::new(
            &command_name(&args.command),
            "choose --webdriver or --server, not both",
        )
        .into());
    }

    let mut options: Vec<(&'static str, String)> = Vec::new();
    push_common_browser_options(&mut options, args, proxy, start_page_flag);
    give(
        &mut options,
        "SB_MODE",
        args.cdp
            .then(|| "cdp".to_owned())
            .or_else(|| args.uc.then(|| "uc".to_owned())),
    );
    give(&mut options, "SB_PROXY_PAC_URL", args.proxy_pac_url.clone());
    give_switch(
        &mut options,
        "SB_REUSE_SESSION",
        args.reuse_session.then_some(true),
    );
    give_switch(
        &mut options,
        "SB_REUSE_CLASS_SESSION",
        args.reuse_class_session.then_some(true),
    );
    give_switch(&mut options, "SB_MOBILE", args.mobile.then_some(true));
    give_switch(&mut options, "SB_ESC_END", args.esc_end.then_some(true));
    give_switch(
        &mut options,
        "SB_REC_SB_CDP",
        args.rec_sb_cdp.then_some(true),
    );
    options.extend(browser_options);
    Ok(options)
}

pub(crate) fn resolve_plugin_selection(
    args: &Cli,
    config: &mut BrowserConfig,
) -> Result<PluginSelection, Box<dyn std::error::Error>> {
    let launches = args.command.launches_browser();
    let is_test = matches!(args.command, Commands::Test(_));
    let choice = if launches || is_test {
        Some(PluginChoice::load_with_flags(
            args.config.as_deref(),
            &args.plugin_flags.plugin,
            &args.plugin_opt,
            args.plugin_flags.no_plugins,
        )?)
    } else {
        None
    };
    if is_test && !args.plugin_opt.is_empty() {
        return Err(seleniumbase_rs::SeleniumBaseError::invalid_config(
            "`sbrs test` cannot pass --plugin-opt to the tests: SB_PLUGINS carries plugin names \
             only. Put the options in the [plugins.NAME] table of the settings file",
        )
        .into());
    }
    if let (true, Some(choice)) = (launches, &choice) {
        choice.check()?;
        choice.log();
        *config = choice.apply_to_config(std::mem::take(config))?;
    }
    Ok(choice.map_or_else(PluginSelection::new, PluginChoice::into_selection))
}

pub(crate) fn prepare_browser_run(args: &Cli) -> Result<PreparedRun, Box<dyn std::error::Error>> {
    if args.cdp && args.uc {
        return Err("Choose either --cdp or --uc, not both.".into());
    }

    let mut settings = load_settings(args.config.as_deref())?;
    let proxy = resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?;
    let start_page_flag = args.start_page.as_deref().map(start_page_url).transpose()?;
    let options = collect_browser_overrides(args, proxy, start_page_flag.clone())?;
    let overrides = SettingsOverrides { options };
    overrides.try_apply(&mut settings)?;
    settings.check_fingerprint()?;
    check_page_arguments(
        &args.command,
        start_page_flag.is_some(),
        settings.browser.url.as_deref(),
        settings
            .browser
            .user_data_dir
            .as_deref()
            .and_then(std::path::Path::to_str),
    )?;

    let mut config = settings.to_browser_config();
    let default_mode = if (args.command.needs_devtools() || settings.fingerprint.file.is_some())
        && config.browser.kind.is_chromium_based()
    {
        DriverMode::Cdp
    } else {
        DriverMode::WebDriver
    };
    let mode = settings.session.mode.unwrap_or(default_mode);
    if settings.fingerprint.file.is_some() && config.browser.kind == Browser::Firefox {
        config.session.bidi = true;
    }
    if let Some(url) = args.webdriver.as_deref() {
        config.session.webdriver_url = Some(url.to_owned());
    }
    config.session.mode = Some(mode);
    config.session.auto_start_driver = true;
    config.browser.url = if args.command.opens_own_url() {
        None
    } else {
        settings
            .browser
            .url
            .as_deref()
            .map(start_page_url)
            .transpose()?
    };
    let start_page_set = config.browser.url.is_some();
    let after = PageEnd {
        now_at: args.command.acts_on_page(),
        screenshot: args.save_screenshot || settings.report.save_screenshot,
    };

    let forward_plugins = !args.plugin_flags.plugin.is_empty() || args.plugin_flags.no_plugins;
    let selection = resolve_plugin_selection(args, &mut config)?;

    Ok(PreparedRun {
        config,
        settings,
        overrides,
        after,
        selection,
        start_page_set,
        forward_plugins,
        plugins_dir: args.plugin_flags.plugins_dir.clone(),
    })
}

pub(crate) fn run_patch_chromedriver_cmd(
    path: &str,
    inspect: bool,
    restore: bool,
    preset: Option<PatchPresetArg>,
) -> Result<(), Box<dyn std::error::Error>> {
    if inspect && restore {
        return Err(seleniumbase_rs::SeleniumBaseError::patcher(
            path,
            "cannot pass both --inspect and --restore",
        )
        .into());
    }
    let patcher = ChromedriverPatcher::new(path);
    if inspect {
        let report = patcher.inspect()?;
        println!("{report}");
        if report.needs_patch() {
            println!("Status: core automation markers found (run without --inspect to patch)");
        } else if report.has_any_markers() {
            println!("Status: extended markers present (use `--preset aggressive` to scrub all)");
        } else {
            println!("Status: clean (no known automation markers found)");
        }
    } else if restore {
        patcher.restore()?;
        println!("Restored chromedriver binary from backup at: {path}");
    } else {
        let chosen: PatchPreset = preset.map_or(PatchPreset::All, Into::into);
        patcher.patch(chosen.to_patch())?;
        println!("Successfully patched chromedriver binary at: {path} (preset: {chosen})");
    }
    Ok(())
}

pub(crate) fn run_patch_chrome_cmd(
    path: &str,
    cache_dir: Option<String>,
    inspect: bool,
    preset: Option<PatchPresetArg>,
    with_companions: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if inspect {
        let patcher = ChromeBinaryPatcher::new(path);
        let reports = if with_companions {
            patcher.inspect_bundle()?
        } else {
            vec![patcher.inspect()?]
        };
        for report in reports {
            println!("{report}");
        }
        return Ok(());
    }
    let cache = patch_cache_dir(
        cache_dir,
        seleniumbase_rs::config::env_vars::text("SB_PATCH_CACHE_DIR"),
    );
    let patcher = ChromeBinaryPatcher::new(path).cache_dir(cache);
    let chosen: PatchPreset = preset.map_or(PatchPreset::ChromeBinary, Into::into);
    if with_companions {
        let bundle = patcher.patch_bundle(chosen.to_patch())?;
        println!(
            "Patched Chrome binary available at: {} (preset: {chosen})",
            bundle.executable.display()
        );
        if let Some(companion) = bundle.companion {
            println!(
                "Patched companion library available at: {}",
                companion.display()
            );
        } else {
            println!("No companion framework/DLL found alongside {path}");
        }
    } else {
        let patched = patcher.patch(chosen.to_patch())?;
        println!(
            "Patched Chrome binary available at: {} (preset: {chosen})",
            patched.display()
        );
    }
    Ok(())
}

pub(crate) async fn run_mkrec_cmd(
    config: BrowserConfig,
    file: String,
    overwrite: bool,
    gherkin: bool,
    esc_end: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut options = sb_recorder::MkrecOptions::new(file);
    options.overwrite = overwrite;
    options.esc_end = esc_end;
    options.behave = gherkin;
    options.color = seleniumbase_rs::common::color::use_color(&std::io::stdout());
    let stderr_color = seleniumbase_rs::common::color::use_color(&std::io::stderr());

    if let Err(message) = options.check() {
        eprintln!(
            "{}",
            sb_recorder::error_banner(&message.to_string(), stderr_color)
        );
        std::process::exit(1);
    }
    let outcome = sb_recorder::run_mkrec(config, &options, &mut std::io::stdout()).await?;
    if outcome.copied_to.is_none() {
        eprintln!(
            "{}",
            sb_recorder::error_banner(
                &format!("nothing was recorded, so {} was not written", options.file),
                stderr_color,
            )
        );
        std::process::exit(1);
    }
    if outcome.interrupted {
        std::process::exit(0);
    }
    Ok(())
}

pub(crate) async fn run_scenario_cmd(
    config: BrowserConfig,
    after: PageEnd,
    file: String,
    dashboard: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let scenario_json = tokio::fs::read_to_string(&file).await?;
    let scenario: Scenario = serde_json::from_str(&scenario_json)?;
    let mut sb = BaseCase::new(config).await?;
    let summary = run_scenario(&mut sb, &scenario).await?;

    if let Some(dashboard_path) = dashboard.as_deref() {
        write_dashboard(&summary, dashboard_path)?;
        println!("Dashboard written: {dashboard_path}");
    } else {
        let logs_dir = ensure_latest_logs_dir()?;
        let dashboard_path = artifact_path(&logs_dir, "dashboard", "html");
        write_dashboard(&summary, &dashboard_path)?;
        println!("Dashboard written: {}", dashboard_path.display());
    }

    println!(
        "Scenario '{}' steps: total={}, passed={}, failed={}",
        summary.scenario_name, summary.total_steps, summary.passed_steps, summary.failed_steps
    );
    if !summary.errors.is_empty() {
        println!("Errors:");
        for error in &summary.errors {
            println!("- {error}");
        }
    }

    let saved = sb.save_recording_to_logs()?;
    println!("Recording json: {}", saved.json_path.display());
    println!("Recording script: {}", saved.rust_path.display());
    after.finish(&mut sb).await?;
    if summary.failed_steps > 0 {
        return Err(format!(
            "scenario '{}' failed: {} of {} steps failed",
            summary.scenario_name, summary.failed_steps, summary.total_steps
        )
        .into());
    }
    Ok(())
}

pub(crate) async fn run_download_file_cmd(
    config: BrowserConfig,
    after: PageEnd,
    url: String,
    output: Option<String>,
    timeout: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let dest = match output.as_deref() {
        Some(path) => PathBuf::from(path),
        None => std::env::current_dir()?.join(download_file_name(&url)),
    };
    let browser_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("download")
        .to_string();

    let mut sb = BaseCase::new(config).await?;
    let downloaded = match sb
        .download_file_in_browser(&url, &browser_name, std::time::Duration::from_secs(timeout))
        .await
    {
        Ok(path) => {
            if path != dest {
                ensure_parent_dir(&dest).await?;
                tokio::fs::copy(&path, &dest).await?;
            }
            true
        }
        Err(err) => {
            eprintln!("Browser download unavailable ({err}); falling back to HTTP.");
            false
        }
    };
    after.finish(&mut sb).await?;
    if !downloaded {
        http_download(&url, &dest).await?;
    }
    let size = file_len_or_zero(&dest).await;
    println!("Saved {} ({size} bytes)", dest.display());
    Ok(())
}

pub(crate) async fn run_deferred_cmd(
    config: BrowserConfig,
    after: PageEnd,
    asserts: Vec<String>,
    spec: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut specs = parse_deferred_specs(&asserts)?;
    if let Some(path) = spec.as_deref() {
        let raw = tokio::fs::read_to_string(path).await?;
        specs.extend(parse_deferred_spec_json(&raw)?);
    }
    if specs.is_empty() {
        return Err("no assertions provided: pass --assert or --spec".into());
    }

    let mut sb = BaseCase::new(config).await?;
    let mut results = Vec::with_capacity(specs.len());
    for entry in &specs {
        let outcome = match entry {
            DeferredSpec::Element(selector) => sb.assert_element(selector).await,
            DeferredSpec::Text(selector, expected) => sb.assert_text(expected, selector).await,
            DeferredSpec::Title(expected) => sb.assert_title_contains(expected).await,
            DeferredSpec::Url(expected) => sb.assert_url_contains(expected).await,
        };
        results.push(DeferredResult {
            description: entry.describe(),
            error: outcome.err().map(|err| err.to_string()),
        });
    }
    after.finish(&mut sb).await?;

    print!("{}", format_deferred_summary(&results));
    if results.iter().any(|result| !result.passed()) {
        std::process::exit(1);
    }
    Ok(())
}

pub(crate) async fn run_replay_cmd(
    config: BrowserConfig,
    after: PageEnd,
    file: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let actions: Vec<RecordedAction> = RecorderSession::load(Path::new(&file))?;
    if actions.is_empty() {
        return Err(format!("no actions found in '{file}'").into());
    }
    let mut sb = BaseCase::new(config).await?;
    let report = RecorderSession::replay(&mut sb, &actions).await?;
    after.finish(&mut sb).await?;

    for step in &report.steps {
        match &step.error {
            Some(err) => println!("FAIL  {} -> {err}", step.description),
            None => println!("ok    {}", step.description),
        }
    }
    println!(
        "Replayed {} step(s): {} passed, {} failed, {} skipped",
        report.steps.len(),
        report.passed(),
        report.failed(),
        report.skipped
    );
    if !report.skipped_names.is_empty() {
        println!("Skipped: {}", report.skipped_names.join(", "));
    }
    if !report.is_success() {
        std::process::exit(1);
    }
    Ok(())
}

pub(crate) async fn try_run_page_navigation_or_capture(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::Open { url } => {
            sb.open(url).await?;
            println!("Title: {}", sb.title().await?);
        }
        Commands::Smoke {
            url,
            title_contains,
        } => {
            sb.open(url).await?;
            if let Some(expected) = title_contains.as_deref() {
                sb.assert_title_contains(expected).await?;
                println!("Assertion passed: title contains '{expected}'");
            } else {
                println!("Loaded: {}", sb.title().await?);
            }
        }
        Commands::Cdp { cmd, params } => {
            let result = if let Some(raw_params) = params.as_deref() {
                let parsed: Value = serde_json::from_str(raw_params)?;
                sb.execute_cdp_with_params(cmd, parsed).await?
            } else {
                sb.execute_cdp(cmd).await?
            };
            output::write_json_compact_stdout(&result)?;
        }
        Commands::CacheClear => {
            sb.clear_browser_cache().await?;
            println!("CDP cache clear command sent.");
        }
        Commands::Screenshot { path } => {
            if let Some(target_path) = path.as_deref() {
                let png = sb.screenshot_as_png().await?;
                write_creating_parent(Path::new(target_path), &png).await?;
                println!("Saved screenshot: {target_path}");
            } else {
                let out = sb.save_screenshot_to_logs().await?;
                println!("Saved screenshot: {}", out.display());
            }
        }
        Commands::SaveSource { path } => {
            if let Some(target_path) = path.as_deref() {
                let source = sb.page_source().await?;
                write_creating_parent(Path::new(target_path), source.as_bytes()).await?;
                println!("Saved page source: {target_path}");
            } else {
                let out = sb.save_page_source_to_logs().await?;
                println!("Saved page source: {}", out.display());
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_element_action(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::Hover { css } => {
            sb.hover(css).await?;
            println!("Hovered over element '{css}'");
        }
        Commands::HoverAndClick {
            hover_css,
            click_css,
        } => {
            sb.hover_and_click(hover_css, click_css).await?;
            println!("Hovered '{hover_css}' and clicked '{click_css}'");
        }
        Commands::SelectOption { css, text, value } => match (text.as_deref(), value.as_deref()) {
            (Some(option_text), None) => {
                sb.select_option_by_text(css, option_text).await?;
                println!("Selected option by text '{option_text}' on '{css}'");
            }
            (None, Some(option_value)) => {
                sb.select_option_by_value(css, option_value).await?;
                println!("Selected option by value '{option_value}' on '{css}'");
            }
            (Some(_), Some(_)) => {
                return Err(ArgumentError::new(
                    "select-option",
                    "pass either --text or --value, not both",
                )
                .into());
            }
            (None, None) => {
                return Err(ArgumentError::new(
                    "select-option",
                    "pass either --text or --value to select an option",
                )
                .into());
            }
        },
        Commands::DragAndDrop {
            source_css,
            target_css,
        } => {
            sb.drag_and_drop(source_css, target_css).await?;
            println!("Dragged '{source_css}' and dropped on '{target_css}'");
        }
        Commands::CdpClickElement { css } => {
            sb.cdp_click(css).await?;
            println!("CDP clicked element '{css}'");
        }
        Commands::CdpTypeText { text } => {
            sb.cdp_insert_text(text).await?;
            println!("CDP typed text '{text}'");
        }
        Commands::HighlightClick { css } => {
            sb.highlight_click(css).await?;
            println!("Highlighted and clicked '{css}'");
        }
        Commands::CheckIfUnchecked { css } => {
            sb.check_if_unchecked(css).await?;
            println!("Checked '{css}'");
        }
        Commands::UncheckIfChecked { css } => {
            sb.uncheck_if_checked(css).await?;
            println!("Unchecked '{css}'");
        }
        Commands::AddText { css, text } => {
            sb.add_text(css, text).await?;
            println!("Added text to '{css}'");
        }
        Commands::SendKeys { css, text } => {
            sb.send_keys(css, text).await?;
            println!("Sent keys to '{css}'");
        }
        Commands::ClickVisibleElements { css } => {
            sb.click_visible_elements(css).await?;
            println!("Clicked visible elements matching '{css}'");
        }
        Commands::ClickPartialLinkText { text } => {
            sb.click_partial_link_text(text).await?;
            println!("Clicked partial link text '{text}'");
        }
        Commands::HumanType { css, text } => {
            sb.human_type(css, text).await?;
            println!("Human typed into '{css}'");
        }
        Commands::HumanClick { css } => {
            sb.human_click(css).await?;
            println!("Human clicked '{css}'");
        }
        Commands::SmoothScrollTo { css } => {
            sb.smooth_scroll_to(css).await?;
            println!("Smooth scrolled to '{css}'");
        }
        Commands::UcClick { css } => {
            sb.uc_click(css).await?;
            println!("UC clicked '{css}'");
        }
        Commands::UcType { css, text } => {
            sb.uc_type(css, text).await?;
            println!("UC typed into '{css}'");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_state_or_alert(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::ClearCookies => {
            sb.clear_browser_cookies().await?;
            println!("Cookies cleared");
        }
        Commands::Cookies => {
            let cookies = sb.cookies().await?;
            let value = serde_json::to_value(&cookies)?;
            let rendered = output::format_json_compact_for(
                &value,
                seleniumbase_rs::common::color::TerminalCaps::detect_stdout(),
            );
            anstream::println!("Cookies: {rendered}");
        }
        Commands::SaveCookies { file } => {
            sb.save_cookies_to_path(Path::new(file)).await?;
            println!("Saved cookies to '{file}'");
        }
        Commands::LoadCookies { file } => {
            sb.load_cookies_from_path(Path::new(file), seleniumbase_rs::CookieExpiry::Saved)
                .await?;
            println!("Loaded cookies from '{file}'");
        }
        Commands::AcceptAlert => {
            sb.accept_alert().await?;
            println!("Accepted alert");
        }
        Commands::DismissAlert => {
            sb.dismiss_alert().await?;
            println!("Dismissed alert");
        }
        Commands::AlertText => println!("Alert text: {}", sb.alert_text().await?),
        Commands::TypeAlertText { text } => {
            sb.type_alert_text(text).await?;
            println!("Typed alert text: {text}");
        }
        Commands::WaitForAndAcceptAlert { timeout } => {
            sb.wait_for_and_accept_alert(std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Waited for and accepted alert");
        }
        Commands::WaitForAndDismissAlert { timeout } => {
            sb.wait_for_and_dismiss_alert(std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Waited for and dismissed alert");
        }
        Commands::ClearLocalStorage => {
            sb.clear_local_storage().await?;
            println!("Cleared local storage");
        }
        Commands::LocalStorageGet { key } => {
            let val = sb.local_storage_item(key).await?;
            println!("Local storage item '{key}': {val}");
        }
        Commands::SetLocalStorageItem { key, value } => {
            sb.set_local_storage_item(key, value).await?;
            println!("Set local storage item '{key}' to '{value}'");
        }
        Commands::RemoveLocalStorageItem { key } => {
            sb.remove_local_storage_item(key).await?;
            println!("Removed local storage item '{key}'");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_query_or_assert(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::AssertElement { css } => {
            sb.assert_element(css).await?;
            println!("Assertion passed: element exists for selector '{css}'");
        }
        Commands::WaitForText { css, text, timeout } => {
            sb.wait_for_text(text, css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Text found for selector '{css}': {text}");
        }
        Commands::Text { css } => println!("Text for '{css}': {}", sb.text(css).await?),
        Commands::Attribute { css, attribute } => match sb.attribute(css, attribute).await? {
            Some(attr_val) => println!("Attribute '{attribute}' for '{css}': {attr_val}"),
            None => println!("Attribute '{attribute}' not found for '{css}'"),
        },
        Commands::Property { css, property } => match sb.property(css, property).await? {
            Some(prop_val) => println!("Property '{property}' for '{css}': {prop_val}"),
            None => println!("Property '{property}' not found for '{css}'"),
        },
        Commands::Title => println!("Title: {}", sb.title().await?),
        Commands::Url => println!("Current URL: {}", sb.current_url().await?),
        Commands::AssertTextVisible { css, text } => {
            sb.assert_text_visible(text, css).await?;
            println!("Text '{text}' is visible in '{css}'");
        }
        Commands::AssertTextNotVisible { css, text } => {
            sb.assert_text_not_visible(text, css).await?;
            println!("Text '{text}' is not visible in '{css}'");
        }
        Commands::AssertAttribute {
            css,
            attribute,
            value,
        } => {
            sb.assert_attribute(css, attribute, value).await?;
            println!("Attribute '{attribute}' of '{css}' is '{value}'");
        }
        Commands::AssertTitle { text } => {
            sb.assert_title(text).await?;
            println!("Title is '{text}'");
        }
        Commands::WaitForReadyStateComplete => {
            sb.wait_for_ready_state_complete().await?;
            println!("Ready state complete");
        }
        Commands::WindowPosition => {
            let pos = sb.window_position().await?;
            println!("Window position: x={}, y={}", pos.x, pos.y);
        }
        Commands::IsElementVisible { css } => {
            let visible = sb.is_element_visible(css).await?;
            println!("Element '{css}' is visible: {visible}");
        }
        Commands::IsTextVisible { css, text } => {
            let visible = sb.is_text_visible(text, css).await?;
            println!("Text '{text}' in '{css}' is visible: {visible}");
        }
        Commands::WaitForElementNotVisible { css, timeout } => {
            sb.wait_for_element_not_visible(css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Element '{css}' is not visible");
        }
        Commands::IsChecked { css } => {
            let checked = sb.is_checked(css).await?;
            println!("Element '{css}' is checked: {checked}");
        }
        Commands::WaitForElementPresent { css, timeout } => {
            sb.wait_for_element_present(css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Element '{css}' is present");
        }
        Commands::Value { css } => println!("Value of '{css}': {}", sb.value(css).await?),
        Commands::IsLinkTextVisible { text } => {
            let visible = sb.is_link_text_visible(text).await?;
            println!("Link text '{text}' is visible: {visible}");
        }
        Commands::IsPartialLinkTextVisible { text } => {
            let visible = sb.is_partial_link_text_visible(text).await?;
            println!("Partial link text '{text}' is visible: {visible}");
        }
        Commands::AssertLinkText { text } => {
            sb.assert_link_text(text).await?;
            println!("Link text '{text}' asserted");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn run_page_action(
    command: Commands,
    sb: &mut BaseCase,
) -> Result<(), Box<dyn std::error::Error>> {
    if try_run_page_navigation_or_capture(&command, sb).await?
        || try_run_page_element_action(&command, sb).await?
        || try_run_page_state_or_alert(&command, sb).await?
        || try_run_page_query_or_assert(&command, sb).await?
    {
        return Ok(());
    }
    Err("internal error: non-page command passed to run_page_action".into())
}

#[cfg(feature = "tui")]
pub(crate) fn run_tui_or_exit(
    label: &str,
    outcome: impl FnOnce() -> Result<(), Box<dyn std::error::Error>>,
) {
    if let Err(err) = outcome() {
        eprintln!("Failed to run {label}: {err}");
        std::process::exit(1);
    }
}

pub(crate) async fn run_test_cmd(
    config_path: Option<&str>,
    test: TestArgs,
    prepared: &PreparedRun,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut forwarded: Vec<(String, String)> = prepared
        .overrides
        .env()
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    if !prepared.config.is_default_webdriver_url() {
        forwarded.push((
            "SB_WEBDRIVER_URL".to_owned(),
            prepared.config.session.webdriver_url(),
        ));
    }
    if prepared.forward_plugins {
        forwarded.push(("SB_PLUGINS".to_owned(), prepared.selection.to_list()));
    }
    if let Some(plugins_dir) = &prepared.plugins_dir {
        forwarded.push((
            seleniumbase_rs::cli::plugin_manager::PLUGINS_DIR_ENV.to_owned(),
            plugins_dir.display().to_string(),
        ));
    }
    if test.watch {
        return run_watch_test_cmd(config_path, &test, prepared, forwarded).await;
    }
    let plan = test.plan(&prepared.settings, forwarded, config_path)?;
    let code = plan.execute().await?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

async fn run_watch_test_cmd(
    config_path: Option<&str>,
    test: &TestArgs,
    prepared: &PreparedRun,
    forwarded: Vec<(String, String)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cwd = std::env::current_dir()?;
    let roots = crate::watch::default_watch_roots(&cwd);
    let mut snapshot = crate::watch::snapshot_tree(&roots);

    let initial_plan = test.plan(&prepared.settings, forwarded.clone(), config_path)?;
    let initial_code = initial_plan.execute().await?;
    if initial_code != 0 {
        eprintln!("Initial test run exited with status {initial_code}.");
    }
    eprintln!(
        "Watching {} root(s) for changes (Ctrl-C to stop)...",
        roots.len()
    );

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                eprintln!("Watch stopped.");
                return Ok(());
            }
            _ = tokio::time::sleep(crate::watch::DEFAULT_POLL_INTERVAL) => {}
        }
        let next = crate::watch::snapshot_tree(&roots);
        let changed = crate::watch::diff_snapshots(&snapshot, &next);
        if changed.is_empty() {
            continue;
        }
        snapshot = next;
        const CHANGED_FILES_PREVIEW_LIMIT: usize = 3;
        let names: Vec<String> = changed
            .iter()
            .take(CHANGED_FILES_PREVIEW_LIMIT)
            .map(|path| path.display().to_string())
            .collect();
        eprintln!("Change detected ({}); re-running...", names.join(", "));
        if let Some(affected) = crate::watch::select_affected_test(&changed) {
            eprintln!("Selected affected test target: {affected}");
        }
        let plan = test.plan(&prepared.settings, forwarded.clone(), config_path)?;
        let code = plan.execute().await?;
        if code != 0 {
            eprintln!("Test run exited with status {code}.");
        }
        eprintln!("Waiting for changes (Ctrl-C to stop)...");
    }
}

pub(crate) async fn run_print_pdf_cmd(
    config: BrowserConfig,
    after: PageEnd,
    url: &str,
    output: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut sb = BaseCase::new(config).await?;
    sb.open(&navigable_url_async(url).await?).await?;
    ensure_parent_dir(Path::new(output)).await?;
    sb.print_to_pdf(output).await?;
    after.finish(&mut sb).await?;
    let size = file_len_or_zero(Path::new(output)).await;
    println!("Saved PDF: {output} ({size} bytes)");
    Ok(())
}

#[cfg(feature = "pdf")]
pub(crate) async fn run_pdf_text_cmd(
    config: BrowserConfig,
    after: PageEnd,
    url: &str,
    save_pdf: Option<&str>,
    expected_text: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut sb = BaseCase::new(config).await?;
    let (path, _scratch) = resolve_pdf(&mut sb, url, save_pdf).await?;
    let target = path.to_str().ok_or("PDF path is not valid UTF-8")?;
    match expected_text {
        Some(text) => {
            let outcome = sb.assert_pdf_text(target, text);
            after.finish(&mut sb).await?;
            outcome?;
            println!("Assertion passed: PDF contains '{text}'");
        }
        None => {
            let text = sb.pdf_text(target)?;
            after.finish(&mut sb).await?;
            println!("{text}");
        }
    }
    Ok(())
}

pub(crate) async fn run_choose_file_cmd(
    config: BrowserConfig,
    after: PageEnd,
    start_page_set: bool,
    selector: &str,
    file: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut sb = BaseCase::new(config).await?;
    if !start_page_set {
        sb.open(&html_data_url(&blank_file_input_page(selector)))
            .await?;
    }
    let outcome = sb.choose_file(selector, file).await;
    let value = match outcome {
        Ok(()) => sb.value(selector).await.unwrap_or_default(),
        Err(err) => {
            if let Err(quit_err) = sb.quit().await {
                eprintln!("warning: closing browser after choose_file error failed: {quit_err}");
            }
            return Err(err.into());
        }
    };
    after.finish(&mut sb).await?;
    println!("Uploaded '{file}' into '{selector}'");
    if !value.is_empty() {
        println!("Input value: {value}");
    }
    Ok(())
}

use super::super::*;
#[cfg(feature = "plugins")]
use super::{load_settings, push_common_browser_options};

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

/// `sbrs plugin run NAME`: launches a browser with the plugins the command line names and the
/// plugin `NAME`, runs the task of `NAME` on it, and closes it. The results go to `--out` (or
/// standard output) as JSON lines; the summary of the task goes to standard error.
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

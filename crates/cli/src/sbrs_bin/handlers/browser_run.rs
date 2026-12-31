use super::super::*;
use super::{give, give_switch, load_settings, push_common_browser_options};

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

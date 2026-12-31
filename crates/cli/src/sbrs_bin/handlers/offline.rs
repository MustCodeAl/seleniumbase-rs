use super::super::*;
use super::{CompletionFormat, MAN_PAGE, USAGE_SPEC, run_plugin};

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

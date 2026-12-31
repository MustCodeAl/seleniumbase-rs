use super::super::*;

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

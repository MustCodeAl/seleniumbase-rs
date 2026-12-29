use super::*;

struct InstallOptions {
    driver: DriverArg,
    version: Option<String>,
    path: bool,
    revision: Option<u64>,
    download_dir: Option<String>,
    install_dir: Option<String>,
}

async fn run_install_cmd(
    selected: Option<Browser>,
    opts: InstallOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let InstallOptions {
        driver,
        version,
        path,
        revision,
        download_dir,
        install_dir,
    } = opts;
    let dl_owned = download_dir.clone();
    let inst_owned = install_dir.clone();
    let (paths, _) = tokio::task::spawn_blocking(move || {
        drivers::DriverPaths::resolve(dl_owned.as_deref(), inst_owned.as_deref(), None)
    })
    .await
    .map_err(|e| {
        seleniumbase_rs::SeleniumBaseError::invalid_config("resolve driver paths task failed")
            .with_source(e)
    })??;
    let request = args_install::request(driver, version, path && install_dir.is_none(), revision)?;
    let effective_name = sb_install::resolve_driver_for_browser(request.name, selected)?;
    let installed = sb_install::install_for_browser(&request, selected).await?;
    let meta_dir = installed
        .path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let meta = drivers::ops::DriverMeta {
        driver: effective_name.to_string(),
        version: installed
            .version
            .clone()
            .unwrap_or_else(|| "unknown".to_owned()),
        channel: "stable".to_owned(),
        browser: selected.map(|b| b.as_str().to_owned()),
    };
    match tokio::task::spawn_blocking(move || drivers::ops::write_driver_meta(&meta_dir, &meta))
        .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::debug!(%error, "failed to write driver metadata");
        }
        Err(error) => {
            tracing::debug!(%error, "driver metadata task failed");
        }
    }
    if download_dir.is_some() && installed.path.parent().is_some() {
        let ver = installed.version.as_deref().unwrap_or("latest");
        let dest_dir = paths.download_dir.join(format!("{effective_name}-{ver}"));
        tokio::fs::create_dir_all(&dest_dir).await?;
        if let Some(name) = installed.path.file_name() {
            tokio::fs::copy(&installed.path, dest_dir.join(name)).await?;
        }
    }
    let installed_for_cache = installed.clone();
    let paths_for_cache = paths.clone();
    let cache_origin = if download_dir.is_some() {
        drivers::ops::DownloadDirOrigin::Custom
    } else {
        drivers::ops::DownloadDirOrigin::Default
    };
    if let Err(error) = tokio::task::spawn_blocking(move || {
        drivers::ops::mirror_driver_to_global_cache(
            &installed_for_cache,
            effective_name,
            "stable",
            selected,
            &paths_for_cache,
            cache_origin,
        );
    })
    .await
    {
        tracing::debug!(%error, "global driver cache mirror task failed");
    }
    if path && install_dir.is_some() {
        tokio::fs::create_dir_all(&paths.install_dir).await?;
        if let Some(name) = installed.path.file_name() {
            let dest = paths.install_dir.join(name);
            let is_symlink = match tokio::fs::symlink_metadata(&dest).await {
                Ok(meta) => crate::drivers::ops::metadata_is_symlink(&meta),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            if !is_symlink {
                tokio::fs::copy(&installed.path, &dest).await?;
            }
        }
    }
    println!("{}", args_install::report(effective_name, &installed));
    Ok(())
}

pub(super) async fn run(args: Cli) -> Result<(), Box<dyn std::error::Error>> {
    if try_run_offline_command(&args).await? {
        return Ok(());
    }
    let selected = selected_browser(&args)?;
    let prepared = prepare_browser_run(&args)?;
    if let Commands::Test(test) = args.command {
        return run_test_cmd(args.config.as_deref(), test, &prepared).await;
    }
    let PreparedRun {
        config,
        settings: _,
        overrides: _,
        after,
        selection: _,
        start_page_set,
        forward_plugins: _,
        plugins_dir: _,
    } = prepared;

    match args.command {
        Commands::PatchChromedriver {
            path,
            inspect,
            restore,
            preset,
        } => run_patch_chromedriver_cmd(&path, inspect, restore, preset)?,
        Commands::PatchChrome {
            path,
            cache_dir,
            inspect,
            preset,
            with_companions,
        } => run_patch_chrome_cmd(&path, cache_dir, inspect, preset, with_companions)?,
        Commands::Version => println!("sbrs {VERSION}"),
        Commands::Encrypt { text } => {
            use secrecy::ExposeSecret as _;
            let passphrase = encryption_passphrase()?;
            let text = secrecy::SecretString::from(text_or_stdin(text)?);
            println!(
                "{}",
                encrypt_with_passphrase(text.expose_secret(), passphrase.expose_secret())?
            );
        }
        Commands::Decrypt { token } => {
            use secrecy::ExposeSecret as _;
            let passphrase = encryption_passphrase()?;
            let token = text_or_stdin(token.map(|value| value.expose().to_owned()))?;
            let plain = decrypt_with_passphrase(&token, passphrase.expose_secret())
                .map_err(wrong_passphrase)?;
            println!("{plain}");
        }
        Commands::Doctor(options) => {
            run_doctor(&options, selected.unwrap_or(Browser::Chrome)).await?
        }
        Commands::SolveCaptcha {
            expect_text,
            expect_cookie,
            wait,
        } => {
            let mut sb = BaseCase::new(config).await?;
            let outcome = solve_captcha_and_expect(
                &sb,
                expect_text.as_deref(),
                expect_cookie.as_ref().map(Secret::expose),
                wait,
            )
            .await;
            after.finish(&mut sb).await?;
            outcome?;
        }
        Commands::Install {
            driver,
            version,
            path,
            revision,
            download_dir,
            install_dir,
        } => {
            run_install_cmd(
                selected,
                InstallOptions {
                    driver,
                    version,
                    path,
                    revision,
                    download_dir,
                    install_dir,
                },
            )
            .await?;
        }
        #[cfg(feature = "tui")]
        Commands::Commander { path, filter } => run_tui_or_exit("commander", || {
            sb_commander::run_commander(path.as_deref().map(Path::new), filter.as_deref())
                .map_err(Into::into)
        }),
        #[cfg(not(feature = "tui"))]
        Commands::Commander { .. } => no_terminal_ui(),
        Commands::Caseplans { starter: true, .. } => {
            let path =
                sb_caseplans::run_caseplans().map_err(|e| context("generate case plans", e))?;
            println!("Generated {}", path.display());
        }
        #[cfg(feature = "tui")]
        Commands::Caseplans { path, filter, .. } => {
            let target = PathBuf::from(path.as_deref().unwrap_or("."));
            run_tui_or_exit("the case plans generator", || {
                caseplans_tui::run(&target, filter.as_deref()).map_err(Into::into)
            });
        }
        #[cfg(not(feature = "tui"))]
        Commands::Caseplans { .. } => no_terminal_ui(),
        Commands::Bdd { new: true, .. } => {
            let path =
                sb_behave_gui::run_gui().map_err(|e| context("create the BDD feature file", e))?;
            println!("Created BDD feature file at {}", path.display());
        }
        #[cfg(feature = "tui")]
        Commands::Bdd { path, .. } => {
            let target = PathBuf::from(path.as_deref().unwrap_or(feature_files::DEFAULT_FOLDER));
            run_tui_or_exit("the BDD runner", || {
                behave_gui_tui::run(&target).map_err(Into::into)
            });
        }
        #[cfg(not(feature = "tui"))]
        Commands::Bdd { .. } => no_terminal_ui(),
        Commands::Mkrec {
            file,
            overwrite,
            gherkin,
        } => run_mkrec_cmd(config, file, overwrite, gherkin, args.esc_end).await?,
        Commands::RunScenario { file, dashboard } => {
            run_scenario_cmd(config, after, file, dashboard).await?
        }
        Commands::DownloadFile {
            url,
            output,
            timeout,
        } => run_download_file_cmd(config, after, url, output, timeout).await?,
        Commands::PrintPdf { url, output } => {
            run_print_pdf_cmd(config, after, &url, &output).await?
        }
        #[cfg(not(feature = "pdf"))]
        Commands::PdfText { .. } | Commands::AssertPdfText { .. } => no_pdf_support(),
        #[cfg(feature = "pdf")]
        Commands::PdfText { url, save_pdf } => {
            run_pdf_text_cmd(config, after, &url, save_pdf.as_deref(), None).await?
        }
        #[cfg(feature = "pdf")]
        Commands::AssertPdfText {
            url,
            text,
            save_pdf,
        } => run_pdf_text_cmd(config, after, &url, save_pdf.as_deref(), Some(&text)).await?,
        Commands::ChooseFile { selector, file } => {
            run_choose_file_cmd(config, after, start_page_set, &selector, &file).await?
        }
        Commands::Deferred { asserts, spec } => {
            run_deferred_cmd(config, after, asserts, spec).await?
        }
        Commands::Replay { file } => run_replay_cmd(config, after, file).await?,
        other => {
            let mut sb = BaseCase::new(config).await?;
            run_page_action(other, &mut sb).await?;
            after.finish(&mut sb).await?;
        }
    }

    Ok(())
}

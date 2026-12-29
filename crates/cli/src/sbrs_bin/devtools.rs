use super::*;

/// The proxy a command uses: `proxy` as given, or, with a proxy list, the
/// entry `proxy` names in it (a random entry when `proxy` is unset).
pub(crate) fn resolve_proxy(
    proxy: Option<&str>,
    proxy_list: Option<&str>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    // The flag, else its variable.
    let proxy_list = proxy_list
        .map(str::to_owned)
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_PROXY_LIST"));
    let Some(path) = proxy_list.as_deref() else {
        return Ok(proxy.map(str::to_owned));
    };
    // With a list, the proxy may be the name that SB_PROXY gives.
    let proxy = proxy
        .map(str::to_owned)
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_PROXY"));
    let proxy = proxy.as_deref();
    let list = ProxyList::from_file(path)?;
    Ok(Some(match proxy {
        Some(name_or_proxy) => list.resolve(name_or_proxy)?,
        None => {
            let entry = list
                .random()
                .ok_or_else(|| format!("the proxy list {path} is empty"))?;
            rich_helper::print_notice(&format!("Using proxy {entry}"));
            entry.spec().to_owned()
        }
    }))
}

/// The cache base folder `sbrs patch-chrome` passes to `ChromeBinaryPatcher`:
/// `--cache-dir`, else `SB_PATCH_CACHE_DIR`, else the platform cache directory
/// (matching `ChromeBinaryPatcher`'s default `seleniumbase-rs/chrome-patches` layout).
pub(crate) fn patch_cache_dir(flag: Option<String>, variable: Option<String>) -> PathBuf {
    flag.or(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::cache_dir().unwrap_or_default())
}

/// The browser `sbrs devtools` launches: its binary (`None` to search for
/// Chrome), whether to search for Chromium instead, and its name.
pub(crate) fn devtools_browser(
    browser: Option<Browser>,
    browser_path: Option<&str>,
) -> Result<(Option<PathBuf>, bool, String), Box<dyn std::error::Error>> {
    if let Some(path) = browser_path {
        return Ok((
            Some(PathBuf::from(path)),
            false,
            format!("The browser at {path}"),
        ));
    }
    match browser {
        None | Some(Browser::Chrome) => Ok((None, false, "Google Chrome".to_owned())),
        Some(Browser::Chromium) => Ok((None, true, "Chromium".to_owned())),
        Some(Browser::Safari | Browser::InternetExplorer | Browser::Remote) => Err(
            "sbrs devtools launches Chromium browsers (Chrome, Chromium, Edge, Brave, Opera, Vivaldi, Comet, cft, chs) or Firefox; Safari and IE are not supported"
                .into(),
        ),
        Some(other) => {
            let name = match other {
                Browser::Edge => "Microsoft Edge".to_owned(),
                _ => format!("{other:?}"),
            };
            let path = seleniumbase_rs::browser::binaries::locate(other).ok_or_else(|| {
                format!("{name} was not found on this machine; install it or pass --browser-path")
            })?;
            Ok((Some(path), false, name))
        }
    }
}

fn is_firefox_target(browser: Option<Browser>, browser_path: Option<&str>) -> bool {
    browser == Some(Browser::Firefox)
        || browser_path.is_some_and(|p| p.to_ascii_lowercase().contains("firefox"))
}

struct DevtoolsTlsFlags {
    proxy_preset: Option<seleniumbase_rs::ProxyPreset>,
    ca_cert: Option<PathBuf>,
    accept_insecure_certs: bool,
}

fn resolve_devtools_tls_flags(args: &Cli) -> Result<DevtoolsTlsFlags, Box<dyn std::error::Error>> {
    let browser_opts = args
        .browser_flags
        .options()
        .map_err(|message| ArgumentError::new("devtools", message))?;
    let proxy_preset = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_PROXY_PRESET")
        .map(|(_, value)| value.parse::<seleniumbase_rs::ProxyPreset>())
        .transpose()?
        .or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_PROXY_PRESET")
                .and_then(|value| value.parse::<seleniumbase_rs::ProxyPreset>().ok())
        });
    let ca_cert = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_CA_CERT")
        .map(|(_, value)| PathBuf::from(value))
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_CA_CERT").map(PathBuf::from));
    let accept_insecure_certs = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_ACCEPT_INSECURE_CERTS")
        .map(|(_, value)| value == "true")
        .unwrap_or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_ACCEPT_INSECURE_CERTS").is_some_and(
                |value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                },
            )
        });
    Ok(DevtoolsTlsFlags {
        proxy_preset,
        ca_cert,
        accept_insecure_certs,
    })
}

fn firefox_devtools_proxy_prefs(
    proxy: Option<&str>,
    proxy_preset: Option<seleniumbase_rs::ProxyPreset>,
) -> Result<serde_json::Map<String, serde_json::Value>, Box<dyn std::error::Error>> {
    let mut prefs = serde_json::Map::new();
    let effective_proxy = proxy
        .map(str::to_owned)
        .or_else(|| proxy_preset.map(|preset| preset.default_server().to_owned()));
    if let Some(raw_proxy) = effective_proxy {
        let parsed: seleniumbase_rs::browser::options::ProxyAddress = raw_proxy.parse()?;
        let bypass = proxy_preset
            .map(seleniumbase_rs::ProxyPreset::proxy_bypass_list)
            .unwrap_or_default();
        prefs.extend(parsed.firefox_preferences(&bypass));
        if proxy_preset.is_some() {
            prefs.insert(
                "network.proxy.allow_hijacking_localhost".to_owned(),
                json!(true),
            );
        }
    }
    Ok(prefs)
}

async fn write_firefox_user_js(
    profile_dir: &Path,
    prefs: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::AsyncWriteExt;

    if prefs.is_empty() {
        return Ok(());
    }
    tokio::fs::create_dir_all(profile_dir).await?;
    let user_js_path = profile_dir.join("user.js");
    let mut lines = String::new();
    for (key, value) in prefs {
        let key_json = serde_json::to_string(key)?;
        let val_json = serde_json::to_string(value)?;
        lines.push_str(&format!("user_pref({key_json}, {val_json});\n"));
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&user_js_path)
        .await?;
    file.write_all(lines.as_bytes()).await?;
    Ok(())
}

async fn run_firefox_devtools(
    args: &Cli,
    executable: Option<PathBuf>,
    name: &str,
    port: u16,
    json_mode: bool,
    page: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut shutdown = Shutdown::install()?;
    let bin = executable
        .or_else(|| seleniumbase_rs::browser::binaries::locate(Browser::Firefox))
        .ok_or("Firefox was not found on this machine; install it or pass --browser-path")?;
    let tls_flags = resolve_devtools_tls_flags(args)?;
    let proxy = resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?;
    let mut proxy_prefs = firefox_devtools_proxy_prefs(proxy.as_deref(), tls_flags.proxy_preset)?;
    if let Some(ua) = args.agent.as_deref() {
        proxy_prefs.insert("general.useragent.override".to_owned(), json!(ua));
    }
    if let Some(locale) = args.locale.as_deref() {
        proxy_prefs.insert("intl.accept_languages".to_owned(), json!(locale));
    }
    if args.ad_block {
        eprintln!(
            "note: Firefox CLI remote debugging does not install ad-block rules automatically; pass --ad-block via WebDriver BiDi or FirefoxBidiOptions."
        );
    }
    if args.extension_dir.is_some() {
        eprintln!(
            "note: Firefox CLI remote debugging does not load unpacked --extension-dir flags; install add-ons through FirefoxBidiBrowser or WebDriver."
        );
    }
    if let Some(cert) = &tls_flags.ca_cert {
        eprintln!(
            "note: Firefox CLI remote debugging does not accept a --ca-cert CLI flag; import {} into the Firefox profile or pass acceptInsecureCerts via WebDriver BiDi.",
            cert.display()
        );
    } else if tls_flags.accept_insecure_certs {
        eprintln!(
            "note: Firefox CLI remote debugging applies --accept-insecure-certs per WebDriver BiDi session capability (acceptInsecureCerts: true)."
        );
    }
    let actual_port = if port == 0 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.local_addr()?.port()
    } else {
        ensure_port_is_free(port)?;
        port
    };
    let mut ephemeral_profile: Option<tempfile::TempDir> = None;
    let profile_dir = if let Some(profile) = &args.user_data_dir {
        let path = PathBuf::from(profile);
        write_firefox_user_js(&path, &proxy_prefs).await?;
        Some(path)
    } else if !proxy_prefs.is_empty() {
        let dir = tempfile::tempdir()?;
        write_firefox_user_js(dir.path(), &proxy_prefs).await?;
        let path = dir.path().to_path_buf();
        ephemeral_profile = Some(dir);
        Some(path)
    } else {
        None
    };
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.arg(format!("--remote-debugging-port={actual_port}"));
    if args.headless {
        cmd.arg("--headless");
    }
    if let Some(profile) = &profile_dir {
        cmd.arg("--profile").arg(profile);
    }
    if let Some(start) = page {
        cmd.arg(start_page_url(start)?);
    }
    let mut child = cmd.spawn()?;
    let ws_url = format!("ws://127.0.0.1:{actual_port}/session");
    let http_url = format!("http://127.0.0.1:{actual_port}");
    if json_mode {
        output::write_json_compact_stdout(&json!({
            "browser": name,
            "protocol": "webdriver-bidi",
            "port": actual_port,
            "http_endpoint": http_url,
            "ws_endpoint": ws_url,
        }))?;
    } else {
        println!("{name} remote debugging / WebDriver BiDi listening:");
        println!("  HTTP endpoint: {http_url}");
        println!("  BiDi WebSocket: {ws_url}");
        println!("  sbrs-mcp (Firefox): SB_BROWSER=firefox sbrs-mcp --server sb");
    }
    tokio::select! {
        signal = shutdown.recv() => {
            eprintln!("{signal} received; closing Firefox.");
            if let Err(error) = child.kill().await {
                eprintln!("warning: could not stop Firefox: {error}");
            }
        }
        status = child.wait() => {
            let _ = status;
        }
    }
    drop(ephemeral_profile);
    Ok(())
}

/// `sbrs devtools`: launches a browser with an open DevTools endpoint, prints
/// how other tools attach to it, and keeps it running until Ctrl-C (or
/// SIGTERM), which closes it and exits with 0, or until its window is closed.
pub(crate) async fn run_devtools(args: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let Commands::Devtools {
        port,
        browser_path,
        json,
    } = &args.command
    else {
        return Err("run_devtools runs only for sbrs devtools".into());
    };
    let selected = selected_browser(args)?;
    let (executable, use_chromium, name) = devtools_browser(selected, browser_path.as_deref())?;
    let page = args.start_page.clone().or_else(|| {
        seleniumbase_rs::config::env_vars::text(seleniumbase_rs::config::settings::START_PAGE_ENV)
    });
    if is_firefox_target(selected, browser_path.as_deref()) {
        return run_firefox_devtools(args, executable, &name, *port, *json, page.as_deref()).await;
    }
    // Listen before the browser starts, so a Ctrl-C during the start is heard.
    let mut shutdown = Shutdown::install()?;
    let choice = plugin_choice(args)?;
    choice.check()?;
    choice.log();
    let tls_flags = resolve_devtools_tls_flags(args)?;
    let trusted_ca_spkis = seleniumbase_rs::config::env_vars::text("SB_TRUSTED_CA_SPKIS")
        .map_or_default(|raw| {
            raw.split(|ch: char| ch == ',' || ch.is_whitespace())
                .map(str::trim)
                .filter(|pin| !pin.is_empty())
                .map(str::to_owned)
                .collect()
        });
    let request = DevtoolsRequest {
        headless: if args.headless {
            Some(true)
        } else if args.headed {
            Some(false)
        } else {
            None
        },
        port: *port,
        user_data_dir: args.user_data_dir.as_deref().map(PathBuf::from),
        proxy: resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?,
        proxy_preset: tls_flags.proxy_preset,
        ca_cert: tls_flags.ca_cert,
        trusted_ca_spkis,
        accept_insecure_certs: tls_flags.accept_insecure_certs,
        executable,
        use_chromium,
        user_agent: args.user_agent.clone().or_else(|| args.agent.clone()),
        locale: args.locale.clone(),
        ad_block: args.ad_block,
        extension_dir: args.extension_dir.as_deref().map(PathBuf::from),
        url: page.as_deref().map(start_page_url).transpose()?,
        plugins: choice.into_selection(),
    };
    if args.uc || args.cdp {
        rich_helper::print_notice(
            "sbrs devtools always uses the Pure CDP engine, with no chromedriver; --uc and --cdp change nothing",
        );
    }
    ensure_port_is_free(request.port)?;
    let options = request.launch_options()?;
    let browser = seleniumbase_rs::sb_cdp::Browser::launch(options).await?;
    let endpoint = browser.devtools_endpoint();
    if *json {
        let mut answer = endpoint.to_json();
        answer["browser"] = json!(name);
        output::write_json_compact_stdout(&answer)?;
    } else {
        let mut out = std::io::stdout();
        write!(out, "{}", ready_message(&endpoint, &name))?;
        out.flush()?;
    }

    loop {
        tokio::select! {
            signal = shutdown.recv() => {
                eprintln!("{signal} received; closing the browser.");
                break;
            }
            () = tokio::time::sleep(Duration::from_millis(500)) => {
                if !browser.is_connected() {
                    eprintln!("The browser was closed; exiting.");
                    return Ok(());
                }
            }
        }
    }
    let closed = cleanup_within(timeout_from_env(), async {
        if let Err(error) = browser.close().await {
            eprintln!("warning: closing the browser failed: {error}");
        }
    })
    .await;
    if !closed {
        eprintln!("warning: the browser did not close in time; it is being ended.");
    }
    Ok(())
}

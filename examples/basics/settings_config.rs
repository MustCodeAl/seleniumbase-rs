//! Layered settings: built-in defaults, a config file, `SB_*` environment
//! variables, explicit overrides, and the conversion to a `BrowserConfig`.
//!
//! The layers are applied from lowest to highest priority. The example builds a
//! config file in a scratch folder (so it never reads or writes yours), then
//! shows each layer on top of the last and checks the result:
//!
//! 1. `Settings::default()`, the built-in values.
//! 2. `Settings::from_file(path)`, a TOML or JSON file you name.
//! 3. `Settings::load_global()`, which looks for `sbase_config.toml`,
//!    `.sbase_config.toml` or `.sbase_config` in the working directory.
//! 4. `Settings::load_from(path)`, the file plus any `SB_*` environment
//!    variables, which win over it.
//! 5. `SettingsOverrides::try_apply`, what a command line asked for explicitly,
//!    which wins over everything.
//!
//! Run it with:
//!
//! ```bash
//! cargo run --example settings_config
//! SB_HEADLESS=false SB_TIMEOUT=5 cargo run --example settings_config
//! ```
//!
//! The second command shows layer 4 changing the answer. The example needs no
//! browser and no network. It changes the working directory to the scratch
//! folder for layer 3, which is harmless in this single-threaded program.

use std::fs;

use seleniumbase_rs::browser::config::Browser;
use seleniumbase_rs::config::settings::{Settings, SettingsOverrides};
use seleniumbase_rs::{Result, SeleniumBaseError};

const CONFIG_FILE: &str = r#"
browser = "chromium"
headless = true
timeout_seconds = 12
locale = "de-DE"
mode = "cdp"
"#;

fn main() -> Result<()> {
    let defaults = Settings::default();
    show("defaults", &defaults);

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sbase_config.toml");
    fs::write(&path, CONFIG_FILE)?;

    let from_file = load_and_check_file_layer(&path, &defaults)?;
    verify_global_discovery(dir.path(), &from_file)?;
    let mut settings = load_file_and_env_layer(&path)?;
    apply_explicit_overrides(&mut settings)?;

    // Finally, the BrowserConfig that BaseCase::new takes.
    let config = settings.to_browser_config();
    println!(
        "BrowserConfig: browser {:?}, mode {:?}, headless {}",
        config.browser.kind,
        config.session.driver_mode(),
        config.browser.headless
    );
    Ok(())
}

fn load_and_check_file_layer(path: &std::path::Path, defaults: &Settings) -> Result<Settings> {
    let from_file = Settings::from_file(path)?;
    show("from_file", &from_file);
    if from_file.browser.kind != Browser::Chromium
        || from_file.browser.window_size != defaults.browser.window_size
    {
        return Err(SeleniumBaseError::invalid_config(
            "the file should override browser and leave window_width alone",
        ));
    }
    Ok(from_file)
}

fn verify_global_discovery(dir: &std::path::Path, expected: &Settings) -> Result<()> {
    std::env::set_current_dir(dir)?;
    let global = Settings::load_global()?;
    if global != *expected {
        return Err(SeleniumBaseError::invalid_config(
            "load_global should find sbase_config.toml",
        ));
    }
    Ok(())
}

fn load_file_and_env_layer(path: &std::path::Path) -> Result<Settings> {
    // Run with SB_HEADLESS or SB_TIMEOUT set to see environment variables win over the file.
    let overridden: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("SB_"))
        .collect();
    println!("SB_* variables in this environment: {overridden:?}");
    let settings = Settings::load_from(path)?;
    show("load (file + environment)", &settings);
    Ok(settings)
}

fn apply_explicit_overrides(settings: &mut Settings) -> Result<()> {
    let overrides = SettingsOverrides {
        options: vec![
            ("SB_HEADLESS", "false".to_owned()),
            ("SB_THREADS", "4".to_owned()),
        ],
    };
    overrides.try_apply(settings)?;
    show("after explicit overrides", settings);
    if settings.browser.headless || settings.test.threads != Some(4) {
        return Err(SeleniumBaseError::invalid_config(
            "explicit overrides should win",
        ));
    }

    // The same overrides can be handed to a child process as variables.
    println!("as environment variables: {:?}", overrides.env());
    Ok(())
}

fn show(layer: &str, settings: &Settings) {
    println!(
        "{layer}: browser={}, headless={}, timeout={}, locale={:?}, mode={:?}",
        settings.browser.kind,
        settings.browser.headless,
        settings
            .run
            .default_timeout()
            .map(|timeout| timeout.as_secs())
            .map_or_else(|| "unset".to_owned(), |seconds| format!("{seconds}s")),
        settings.browser.lang,
        settings.session.driver_mode()
    );
}

//! Starting and closing the browser, and what is known about the session.

use std::path::Path;

use serde_json::json;

use super::Cdp;
use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{nonempty, parse_plugins_subset};
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, Started, ToolDef};
use crate::sb_cdp::{Browser, LaunchOptions, LaunchOptionsBuilder};

/// Whether `start_browser` requested Chromium explicitly or left the default browser selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChromiumPreference {
    Default,
    UseChromium,
}

fn configure_cdp_launch(
    browser_binary: Option<&Path>,
    plugins: &PluginSelection,
    requested_plugins: Option<&PluginSelection>,
    mut options: LaunchOptionsBuilder,
    chromium: ChromiumPreference,
    browser: Option<crate::base::kind::Browser>,
) -> Result<LaunchOptions, ToolError> {
    if let Some(path) = browser_binary {
        if chromium == ChromiumPreference::UseChromium {
            return Err(ToolError::invalid(
                "use_chromium",
                "the operator set the browser executable (SB_CHROME_BIN), so use_chromium \
                 cannot change it",
            ));
        }
        if browser.is_some() {
            return Err(ToolError::invalid(
                "browser",
                "the operator set the browser executable (SB_CHROME_BIN), so browser \
                 cannot change it",
            ));
        }
        options = options.executable_path(path);
    }
    plugins.ensure_supported()?;
    #[cfg(feature = "plugins")]
    let options = options.plugin_selection(plugins);
    let options = options.build()?;
    if let Some(subset) = requested_plugins {
        subset.ensure_supported()?;
    }
    #[cfg(feature = "plugins")]
    let options = if let Some(subset) = requested_plugins {
        let mut options = options;
        options.plugins = crate::plugin_host::build(subset)?;
        options
    } else {
        options
    };
    Ok(options)
}

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "start_browser",
            "Start Browser",
            "Launch the Chrome session the other tools use. Does nothing if one is already \
             running. Headless by default on Linux, headed elsewhere.",
            Effect::Set,
            Schema::new()
                .optional("url", Prop::string("Page to open as the browser starts"))
                .optional(
                    "headless",
                    Prop::boolean("Force headless (true) or headed (false)"),
                )
                .optional(
                    "browser",
                    Prop::string(
                        "Chromium browser to launch: chrome, chromium, edge, brave, opera, vivaldi, comet, cft, or chs",
                    ),
                )
                .optional(
                    "use_chromium",
                    Prop::boolean("Use Chromium instead of Google Chrome").default(false),
                )
                .optional(
                    "incognito",
                    Prop::boolean("Incognito window").default(false),
                )
                .optional(
                    "guest",
                    Prop::boolean("Guest profile; cannot be combined with incognito")
                        .default(false),
                )
                .optional(
                    "ad_block",
                    Prop::boolean("Block common ad requests").default(false),
                )
                .optional(
                    "proxy",
                    Prop::string("SERVER:PORT or USER:PASS@SERVER:PORT"),
                )
                .optional(
                    "plugins",
                    Prop::string_array(
                        "Subset of operator-enabled plugins to activate for this session; omit \
                         for all enabled plugins, pass [] for none",
                    ),
                ),
            start_browser,
        ),
        ToolDef::new(
            "close_browser",
            "Close Browser",
            "Close the browser session (or detach without terminating an externally attached \
             browser). Safe to call when nothing is running.",
            Effect::Set,
            Schema::new().optional(
                "detach",
                Prop::boolean(
                    "Disconnect without terminating an externally attached browser (defaults to true for attached sessions)",
                ),
            ),
            close_browser,
        ),
        ToolDef::new(
            "get_page_info",
            "Get Page Info",
            "Report whether a browser is running and, if so, the active tab's URL, title, \
             origin and user agent.",
            Effect::Observe,
            Schema::new(),
            get_page_info,
        ),
        ToolDef::new(
            "get_devtools_endpoint",
            "Get DevTools Endpoint",
            "Report the DevTools endpoint of the running browser (HTTP address and browser \
             WebSocket URL) and ready-made MCP client configs that attach Google's \
             chrome-devtools-mcp (--browserUrl) or Microsoft's Playwright MCP \
             (--cdp-endpoint) to the same browser. Reports running=false when no browser runs.",
            Effect::Observe,
            Schema::new(),
            |ctx, _| get_devtools_endpoint(ctx),
        ),
    ]
}

fn parse_cdp_browser(
    args: &Args,
    chromium: ChromiumPreference,
) -> Result<Option<crate::base::kind::Browser>, ToolError> {
    let Some(raw) = nonempty(args, "browser")? else {
        return Ok(None);
    };
    let kind: crate::base::kind::Browser = raw.parse()?;
    if !kind.is_chromium_based() {
        return Err(ToolError::invalid(
            "browser",
            format!("Pure CDP drives Chromium browsers only; '{kind}' is not supported"),
        ));
    }
    if chromium == ChromiumPreference::UseChromium && kind != crate::base::kind::Browser::Chromium {
        return Err(ToolError::invalid(
            "use_chromium",
            format!("cannot combine use_chromium=true with browser='{kind}'"),
        ));
    }
    Ok(Some(kind))
}

#[expect(
    clippy::large_futures,
    reason = "Browser::launch and attach in async block"
)]
async fn start_browser(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let headless = args
        .opt_bool("headless")?
        .unwrap_or(cfg!(target_os = "linux"));
    let use_chromium = args.bool_or("use_chromium", /* default = */ false)?;
    let chromium = if use_chromium {
        ChromiumPreference::UseChromium
    } else {
        ChromiumPreference::Default
    };
    let browser = parse_cdp_browser(&args, chromium)?;
    let url = nonempty(&args, "url")?.map(str::to_owned);

    let mut options = LaunchOptions::builder()
        .headless(headless)
        .incognito(args.bool_or("incognito", /* default = */ false)?)
        .guest(args.bool_or("guest", /* default = */ false)?)
        .ad_block(args.bool_or("ad_block", /* default = */ false)?);
    if let Some(kind) = browser {
        options = options.browser(kind);
    } else {
        options = options.use_chromium(use_chromium);
    }
    if let Some(url) = &url {
        options = options.url(url.as_str());
    }
    // The executable is the operator's choice (`SB_CHROME_BIN`), never a tool
    // argument: a client that could name a path could run any program.
    if args.value("browser_executable_path").is_some() {
        return Err(ToolError::invalid(
            "browser_executable_path",
            "not a tool argument: the operator sets the browser with SB_CHROME_BIN for the server",
        ));
    }
    if let Some(proxy) = nonempty(&args, "proxy")? {
        options = options.proxy(proxy);
    }
    let requested_plugins = parse_plugins_subset(&args, ctx.plugin_selection())?;
    let options = configure_cdp_launch(
        ctx.browser_binary(),
        ctx.plugin_selection(),
        requested_plugins.as_ref(),
        options,
        chromium,
        browser,
    )?;

    let browser_label = browser.map_or(
        if use_chromium { "chromium" } else { "chrome" },
        crate::base::kind::Browser::as_str,
    );
    let started = ctx
        .start(async move {
            let browser = Browser::launch(options).await?;
            Ok::<_, ToolError>(Cdp::attach(browser).await?)
        })
        .await?;
    Ok(match started {
        Started::Created => format!(
            "Started Pure CDP Mode browser (browser={browser_label}, url={}, headless={headless}, use_chromium={use_chromium}).",
            url.as_deref().unwrap_or("none"),
        ),
        Started::AlreadyRunning => "A browser session is already running.".to_owned(),
    }
    .into())
}

async fn close_browser(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let detach_arg = args.opt_bool("detach")?;
    let Some(cdp) = ctx.take().await else {
        return Ok("No browser session is currently running.".into());
    };
    let detach = detach_arg.unwrap_or(cdp.attached);
    if detach {
        cdp.browser.detach().await?;
        Ok("Detached from the browser session (browser kept running).".into())
    } else {
        cdp.browser.close_force().await?;
        Ok("The browser session was closed.".into())
    }
}

async fn get_devtools_endpoint(ctx: Ctx<Cdp>) -> Result<Output, ToolError> {
    let Some(session) = ctx.try_session().await else {
        return Ok(json!({
            "running": false,
            "hint": "Call start_browser first; the endpoint exists only while a browser runs.",
        })
        .into());
    };
    let mut answer = session.inner().browser.devtools_endpoint().to_json();
    answer["running"] = json!(true);
    Ok(answer.into())
}

async fn get_page_info(ctx: Ctx<Cdp>, _args: Args) -> Result<Output, ToolError> {
    let Some(session) = ctx.try_session().await else {
        return Ok(json!({ "running": false }).into());
    };
    let page = &session.inner().page;
    let info = async {
        Ok::<_, SeleniumBaseError>(json!({
            "running": true,
            "url": page.url().await?,
            "title": page.title().await?,
            "origin": page.evaluate_as::<String>("location.origin").await?,
            "user_agent": page.user_agent().await?,
        }))
    }
    .await;
    Ok(info
        .unwrap_or_else(|error| json!({ "running": false, "error": error.to_string() }))
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::Settings;

    #[test]
    fn start_browser_schema_declares_optional_plugins_string_array() {
        let start = tools()
            .into_iter()
            .find(|tool| tool.name() == "start_browser")
            .expect("start_browser tool");
        let schema = serde_json::Value::Object(start.describe().input_schema.as_ref().clone());
        assert_eq!(schema["properties"]["plugins"]["type"], "array");
        assert_eq!(schema["properties"]["plugins"]["items"]["type"], "string");
    }

    #[tokio::test]
    async fn start_browser_refuses_unenabled_and_malformed_plugins_before_launch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let settings = Settings::builder()
            .output_dir(dir.path())
            .plugin_selection(PluginSelection::new().enable("shield"))
            .build();
        let host = super::super::host(settings);

        let unenabled = host
            .call(
                "start_browser",
                serde_json::from_value(json!({ "plugins": ["tor"] })).expect("object args"),
            )
            .await
            .expect_err("invalid JSON value should fail");
        assert!(
            matches!(&unenabled, ToolError::InvalidArgument { name, .. } if name == "plugins"),
            "{unenabled:?}"
        );
        assert!(unenabled.to_string().contains("`tor` is not enabled"));

        let wrong_type = host
            .call(
                "start_browser",
                serde_json::from_value(json!({ "plugins": "shield" })).expect("object args"),
            )
            .await
            .expect_err("invalid JSON value should fail");
        assert!(
            matches!(&wrong_type, ToolError::InvalidArgument { name, .. } if name == "plugins"),
            "{wrong_type:?}"
        );
        assert!(host.ctx().try_session().await.is_none());
    }

    #[tokio::test]
    async fn start_browser_validates_browser_selector_before_launch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let settings = Settings::builder().output_dir(dir.path()).build();
        let host = super::super::host(settings);

        let start = tools()
            .into_iter()
            .find(|tool| tool.name() == "start_browser")
            .expect("start_browser tool");
        let schema = serde_json::Value::Object(start.describe().input_schema.as_ref().clone());
        assert_eq!(schema["properties"]["browser"]["type"], "string");

        let firefox = host
            .call(
                "start_browser",
                serde_json::from_value(json!({ "browser": "firefox" })).expect("object args"),
            )
            .await
            .expect_err("invalid JSON value should fail");
        assert!(
            matches!(&firefox, ToolError::InvalidArgument { name, .. } if name == "browser"),
            "{firefox:?}"
        );

        let conflict = host
            .call(
                "start_browser",
                serde_json::from_value(json!({ "browser": "edge", "use_chromium": true }))
                    .expect("object args"),
            )
            .await
            .expect_err("invalid JSON value should fail");
        assert!(
            matches!(&conflict, ToolError::InvalidArgument { name, .. } if name == "use_chromium"),
            "{conflict:?}"
        );
        assert!(host.ctx().try_session().await.is_none());
    }

    #[tokio::test]
    async fn close_browser_detach_skips_browser_close_while_force_close_sends_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let host = super::super::host(Settings::new(dir.path()));

        let (browser_detach, ctrl_detach) = Browser::new_mocked();
        let cdp_detach = Cdp::attach(browser_detach)
            .await
            .expect("attach mocked cdp for detach");
        host.ctx()
            .start(async move { Ok::<_, ToolError>(cdp_detach) })
            .await
            .expect("seed detach session");
        host.call(
            "close_browser",
            serde_json::from_value(json!({ "detach": true })).expect("object args"),
        )
        .await
        .expect("detach close_browser");
        assert!(
            ctrl_detach.calls_to("Browser.close").is_empty(),
            "close_browser(detach=true) must not send Browser.close"
        );

        let (browser_close, ctrl_close) = Browser::new_mocked();
        let cdp_close = Cdp::attach(browser_close)
            .await
            .expect("attach mocked cdp for close");
        host.ctx()
            .start(async move { Ok::<_, ToolError>(cdp_close) })
            .await
            .expect("seed close session");
        host.call(
            "close_browser",
            serde_json::from_value(json!({ "detach": false })).expect("object args"),
        )
        .await
        .expect("force close_browser");
        assert!(
            !ctrl_close.calls_to("Browser.close").is_empty(),
            "close_browser(detach=false) must send Browser.close"
        );
    }
}

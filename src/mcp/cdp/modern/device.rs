//! Lazy `device`, `extensions`, and `attach` tool groups for the Pure CDP MCP server.

use serde_json::json;

use super::super::Cdp;
use crate::base::options::DeviceMetrics;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, Started, ToolDef};
use crate::sb_cdp::{Browser, DeviceEmulation, DeviceFormFactor, TouchSupport};

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    let mut defs = device_tools();
    defs.extend(extension_tools());
    defs.extend(attach_tools());
    defs
}

fn device_tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "emulate_device",
            "Emulate Device",
            "Emulate a phone, tablet, or desktop viewport (preset name such as \"iPhone 15\" or \
             \"Pixel 7\", custom width/height/pixel_ratio, \"reset\" to restore defaults, or omit \
             arguments to list presets).",
            Effect::Set,
            Schema::new()
                .optional(
                    "device",
                    Prop::string("Device preset name, or \"reset\" to restore defaults"),
                )
                .optional("width", Prop::integer("Custom viewport width in CSS pixels").min(100.0))
                .optional("height", Prop::integer("Custom viewport height in CSS pixels").min(100.0))
                .optional("pixel_ratio", Prop::number("Device pixel ratio").min(0.5))
                .optional("mobile", Prop::boolean("Enable mobile layout emulation"))
                .optional("touch", Prop::boolean("Enable touch input emulation"))
                .optional("user_agent", Prop::string("Optional User-Agent override")),
            emulate_device,
        )
        .in_group("device"),
        ToolDef::new(
            "throttle_cpu",
            "Throttle CPU",
            "Throttle the active tab's CPU by a slowdown factor (1.0 disables throttling, 4.0 is 4x slower).",
            Effect::Set,
            Schema::new().required(
                "rate",
                Prop::number("CPU slowdown multiplier (>= 1.0)").min(1.0),
            ),
            throttle_cpu,
        )
        .in_group("device"),
        ToolDef::new(
            "set_geolocation",
            "Set Geolocation",
            "Override the active tab's reported latitude, longitude, and optional accuracy in meters.",
            Effect::Set,
            Schema::new()
                .required("latitude", Prop::number("Latitude in degrees (-90 to 90)"))
                .required(
                    "longitude",
                    Prop::number("Longitude in degrees (-180 to 180)"),
                )
                .optional(
                    "accuracy",
                    Prop::number("Accuracy in meters").min(0.0).default(10.0),
                ),
            set_geolocation,
        )
        .in_group("device"),
    ]
}

fn extension_tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "install_extension",
            "Install Extension",
            "Load an unpacked browser extension directory into the running browser over CDP.",
            Effect::Set,
            Schema::new().required(
                "path",
                Prop::string("Path to the unpacked extension directory"),
            ),
            install_extension,
        )
        .in_group("extensions"),
        ToolDef::new(
            "uninstall_extension",
            "Uninstall Extension",
            "Uninstall a loaded browser extension by its Chrome extension ID.",
            Effect::Set,
            Schema::new().required("extension_id", Prop::string("Extension ID to uninstall")),
            uninstall_extension,
        )
        .in_group("extensions"),
    ]
}

fn attach_tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "attach_browser",
            "Attach Browser",
            "Attach to an already-running Chromium browser with remote debugging enabled \
             instead of launching a new browser.",
            Effect::Set,
            Schema::new()
                .optional("host", Prop::string("DevTools host").default("127.0.0.1"))
                .optional(
                    "port",
                    Prop::integer("DevTools debugging port")
                        .min(1.0)
                        .default(9222),
                ),
            attach_browser,
        )
        .in_group("attach"),
    ]
}

async fn emulate_device(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let device_name = nonempty(&args, "device")?.map(str::to_owned);
    let width = args.opt_i64("width")?;
    let height = args.opt_i64("height")?;

    if device_name.is_none() && width.is_none() && height.is_none() {
        return Ok(json!({ "presets": DeviceEmulation::PRESET_NAMES }).into());
    }
    if device_name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("reset"))
    {
        let mut session = ctx.session().await?;
        if let Some(guard) = session.inner_mut().emulation_guard.take() {
            guard.restore().await?;
        } else {
            session
                .inner()
                .page
                .emulation()
                .clear_device_metrics()
                .await?;
            session.inner().page.emulation().touch(false).await?;
        }
        return Ok(json!({ "reset": true }).into());
    }

    let profile = build_device_profile(device_name.as_deref(), &args)?;
    let mut session = ctx.session().await?;
    if let Some(previous) = session.inner_mut().emulation_guard.take() {
        previous.restore().await?;
    }
    let guard = session
        .inner()
        .page
        .emulation()
        .emulate_device(&profile)
        .await?;
    session.inner_mut().emulation_guard = Some(guard);
    Ok(json!({
        "width": profile.metrics().width,
        "height": profile.metrics().height,
        "pixel_ratio": profile.metrics().pixel_ratio,
        "mobile": profile.is_mobile(),
        "touch": profile.has_touch(),
    })
    .into())
}

fn build_device_profile(
    device_name: Option<&str>,
    args: &Args,
) -> Result<DeviceEmulation, ToolError> {
    let opt_dim = |key: &str| -> Result<Option<u32>, ToolError> {
        match args.opt_i64(key)? {
            Some(v) => u32::try_from(v)
                .ok()
                .filter(|&n| n >= 100)
                .map(Some)
                .ok_or_else(|| ToolError::invalid(key, "must be an integer >= 100")),
            None => Ok(None),
        }
    };
    let width_override = opt_dim("width")?;
    let height_override = opt_dim("height")?;
    let dpr_override = match args.opt_f64("pixel_ratio")? {
        Some(dpr) if dpr.is_finite() && dpr >= 0.5 => Some(dpr),
        Some(_) => {
            return Err(ToolError::invalid(
                "pixel_ratio",
                "must be finite and >= 0.5",
            ));
        }
        None => None,
    };
    let mut profile = if let Some(name) = device_name {
        let mut preset = DeviceEmulation::preset(name).ok_or_else(|| {
            ToolError::invalid(
                "device",
                format!(
                    "unknown preset '{name}'; available: {}",
                    DeviceEmulation::PRESET_NAMES.join(", ")
                ),
            )
        })?;
        if width_override.is_some() || height_override.is_some() || dpr_override.is_some() {
            let base = preset.metrics();
            preset = preset.metrics_override(DeviceMetrics::new(
                width_override.unwrap_or(base.width),
                height_override.unwrap_or(base.height),
                dpr_override.unwrap_or(base.pixel_ratio),
            ));
        }
        preset
    } else {
        let w = width_override
            .ok_or_else(|| ToolError::invalid("width", "must be an integer >= 100"))?;
        let h = height_override
            .ok_or_else(|| ToolError::invalid("height", "must be an integer >= 100"))?;
        let dpr = dpr_override.unwrap_or(2.0);
        DeviceEmulation::new(DeviceMetrics::new(w, h, dpr))
    };
    if let Some(mobile) = args.opt_bool("mobile")? {
        profile = profile.mobile(DeviceFormFactor::from(mobile));
    }
    if let Some(touch) = args.opt_bool("touch")? {
        profile = profile.touch(TouchSupport::from(touch));
    }
    if let Some(ua) = nonempty(args, "user_agent")? {
        profile = profile.user_agent(ua);
    }
    Ok(profile)
}

async fn throttle_cpu(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let rate = args
        .opt_f64("rate")?
        .ok_or_else(|| ToolError::invalid("rate", "expected a finite number >= 1.0"))?;
    if !rate.is_finite() || rate < 1.0 {
        return Err(ToolError::invalid("rate", "must be a finite number >= 1.0"));
    }
    ctx.session()
        .await?
        .inner()
        .page
        .emulation()
        .throttle_cpu(rate)
        .await?;
    Ok(json!({ "rate": rate }).into())
}

async fn set_geolocation(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let latitude = args.opt_f64("latitude")?.ok_or_else(|| {
        ToolError::invalid("latitude", "expected a latitude in degrees (-90..=90)")
    })?;
    let longitude = args.opt_f64("longitude")?.ok_or_else(|| {
        ToolError::invalid("longitude", "expected a longitude in degrees (-180..=180)")
    })?;
    let accuracy = args.opt_f64("accuracy")?.unwrap_or(10.0);
    if !latitude.is_finite() || !(-90.0..=90.0).contains(&latitude) {
        return Err(ToolError::invalid("latitude", "must be within -90..=90"));
    }
    if !longitude.is_finite() || !(-180.0..=180.0).contains(&longitude) {
        return Err(ToolError::invalid("longitude", "must be within -180..=180"));
    }
    if !accuracy.is_finite() || accuracy < 0.0 {
        return Err(ToolError::invalid("accuracy", "must be finite and >= 0"));
    }
    ctx.session()
        .await?
        .inner()
        .page
        .emulation()
        .geolocation(latitude, longitude, accuracy)
        .await?;
    Ok(json!({ "latitude": latitude, "longitude": longitude, "accuracy": accuracy }).into())
}

async fn install_extension(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let path = args.str("path")?.to_owned();
    let session = ctx.session().await?;
    let id = session.inner().browser.install_extension(&path).await?;
    let extension_ids = session.inner().browser.extension_ids();
    Ok(json!({ "id": id, "extension_ids": extension_ids }).into())
}

async fn uninstall_extension(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let extension_id = args.str("extension_id")?.to_owned();
    let session = ctx.session().await?;
    session
        .inner()
        .browser
        .uninstall_extension(&extension_id)
        .await?;
    let extension_ids = session.inner().browser.extension_ids();
    Ok(json!({ "uninstalled": extension_id, "extension_ids": extension_ids }).into())
}

async fn attach_browser(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let host = nonempty(&args, "host")?.unwrap_or("127.0.0.1").to_owned();
    let raw_port = args.opt_i64("port")?.unwrap_or(9222);
    let port = u16::try_from(raw_port)
        .ok()
        .filter(|&p| p > 0)
        .ok_or_else(|| ToolError::invalid("port", "must be an integer between 1 and 65535"))?;

    let host_for_connect = host.clone();
    let started = ctx
        .start(Box::pin(async move {
            let browser = Browser::connect(&host_for_connect, port).await?;
            Ok::<_, ToolError>(Cdp::attach_external(browser).await?)
        }))
        .await?;
    Ok(match started {
        Started::Created => json!({ "attached": true, "host": host, "port": port }).into(),
        Started::AlreadyRunning => {
            json!({ "attached": false, "message": "A browser session is already running." }).into()
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use crate::mcp::Settings;
    use crate::mcp::cdp::{Cdp, host};
    use crate::sb_cdp::Browser;

    fn json_map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("expected a json object, got {other}"),
        }
    }

    #[tokio::test]
    async fn emulate_device_restores_previous_guard_before_applying_new_device() {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = host(Settings::new(dir.path()));
        let (browser, ctrl) = Browser::new_mocked();
        let cdp = Cdp::attach(browser).await.expect("attach mocked cdp");
        server
            .ctx()
            .start(async move { Ok::<_, crate::mcp::ToolError>(cdp) })
            .await
            .expect("seed cdp session");

        server
            .call("enable_tools", json_map(json!({ "groups": ["device"] })))
            .await
            .expect("enable device group");

        server
            .call("emulate_device", json_map(json!({ "device": "iPhone 15" })))
            .await
            .expect("emulate first device");
        server
            .call("emulate_device", json_map(json!({ "device": "iPad Pro" })))
            .await
            .expect("emulate second device");
        // Yield so any stray Drop task from an unrestored guard would have run.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }

        let metric_methods: Vec<String> = ctrl
            .calls()
            .into_iter()
            .map(|c| c.method)
            .filter(|m| {
                m == "Emulation.setDeviceMetricsOverride"
                    || m == "Emulation.clearDeviceMetricsOverride"
            })
            .collect();
        assert_eq!(
            metric_methods,
            vec![
                "Emulation.setDeviceMetricsOverride",
                "Emulation.clearDeviceMetricsOverride",
                "Emulation.setDeviceMetricsOverride",
            ],
            "previous emulation guard must restore synchronously before applying the next device"
        );
    }
}

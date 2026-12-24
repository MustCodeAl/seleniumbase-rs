//! Modern v0.18.0 diagnostic, emulation, permission, and HAR tools for the `sb` server.

use serde_json::{Map, Value, json};

use super::ctx::{Ctx, ToolDef};
use super::modern::{
    OriginScope, evaluate_security_headers, har_start_schema, har_stop_schema, media_schema,
    network_state_schema, parse_media_options, parse_permissions, permissions_schema,
    security_headers_schema,
};
use super::network_watch::{
    HarWatchSource, ensure_no_active_har, export_har_to_path, start_session_har, stop_session_har,
};
use super::schema::Schema;
use super::support::{json_output, nonempty};
use super::tool::{Args, Effect, Output, ToolError};
use crate::api::base_case::BaseCase;
use crate::api::traits::NetworkState;
use crate::sb_cdp::{HarExportFormat, HarOptions, MediaOptions};

/// Tools added to the `sb` WebDriver server for v0.18.0 parity.
pub(super) fn sb_tools() -> Vec<ToolDef<BaseCase>> {
    vec![
        ToolDef::new(
            "web_vitals",
            "Web Vitals",
            "Capture Core Web Vitals (LCP, CLS, INP, FCP, TTFB) from the active page's \
             PerformanceObserver and PerformanceNavigationTiming entries.",
            Effect::Observe,
            Schema::new(),
            |ctx, _| sb_web_vitals(ctx),
        ),
        ToolDef::new(
            "security_headers",
            "Security Headers",
            "Fetch HTTP response headers for the active URL and evaluate them against the \
             baseline or strict security header policy.",
            Effect::Observe,
            security_headers_schema(),
            sb_security_headers,
        ),
        ToolDef::new(
            "emulate_media",
            "Emulate Media",
            "Override CSS media type (screen/print), prefers-color-scheme, or \
             prefers-reduced-motion on the active session.",
            Effect::Set,
            media_schema(),
            sb_emulate_media,
        ),
        ToolDef::new(
            "set_network_state",
            "Set Network State",
            "Switch the active browser session between online and offline network emulation.",
            Effect::Set,
            network_state_schema(),
            sb_set_network_state,
        ),
        ToolDef::new(
            "grant_permissions",
            "Grant Permissions",
            "Grant browser permissions (such as geolocation, notifications, microphone, camera, \
             or \"all\") without prompting.",
            Effect::Set,
            permissions_schema(OriginScope::WithOrigin),
            sb_grant_permissions,
        ),
        ToolDef::new(
            "reset_permissions",
            "Reset Permissions",
            "Reset granted browser permissions back to their defaults.",
            Effect::Set,
            Schema::new(),
            |ctx, _| sb_reset_permissions(ctx),
        ),
        ToolDef::new(
            "start_har",
            "Start HAR Capture",
            "Start recording the active tab's HTTP network traffic (HAR 1.2) on Pure CDP or \
             Chromium DevTools sessions until stop_har is called.",
            Effect::Set,
            har_start_schema(),
            sb_start_har,
        ),
        ToolDef::new(
            "stop_har",
            "Stop HAR Capture",
            "Stop the active HAR recording and export the captured traffic as HAR 1.2 JSON, \
             Burp Suite XML, Postman Collection v2.1 JSON, or POSIX cURL commands.",
            Effect::Overwrite,
            har_stop_schema(),
            sb_stop_har,
        ),
    ]
}

async fn sb_web_vitals(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    let vitals = ctx.session().await?.inner().web_vitals().await?;
    json_output(vitals)
}

async fn sb_security_headers(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let policy = args.choice("policy", &["baseline", "strict"], "baseline")?;
    let guard = ctx.session().await?;
    let url = guard.inner().current_url().await?;
    let headers = guard.inner().security_headers().await?;
    drop(guard);
    Ok(evaluate_security_headers(&url, &headers, policy).into())
}

async fn sb_emulate_media(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let opts = parse_media_options(&args)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    if let Some(page) = case.pure_cdp_page() {
        page.emulation().media(&opts).await?;
        return json_output(opts);
    }
    if opts.media.is_none()
        && opts.reduced_motion.is_none()
        && let Some(scheme) = opts.color_scheme
    {
        case.emulate_color_scheme(scheme).await?;
        return json_output(opts);
    }
    let params = media_options_to_cdp_params(opts);
    case.execute_cdp_with_params("Emulation.setEmulatedMedia", params)
        .await?;
    json_output(opts)
}

fn media_options_to_cdp_params(opts: MediaOptions) -> Value {
    let mut params = Map::new();
    if let Some(media) = opts.media {
        params.insert("media".to_owned(), json!(media.as_str()));
    }
    let mut features = Vec::new();
    if let Some(scheme) = opts.color_scheme {
        features.push(json!({
            "name": "prefers-color-scheme",
            "value": scheme.media_value(),
        }));
    }
    if let Some(motion) = opts.reduced_motion {
        features.push(json!({
            "name": "prefers-reduced-motion",
            "value": motion.media_value(),
        }));
    }
    if !features.is_empty() {
        params.insert("features".to_owned(), Value::Array(features));
    }
    if params.is_empty() {
        params.insert("media".to_owned(), json!(""));
        params.insert("features".to_owned(), json!([]));
    }
    Value::Object(params)
}

async fn sb_set_network_state(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let state_str = args.choice("state", &["online", "offline"], "online")?;
    let state = if state_str == "offline" {
        NetworkState::Offline
    } else {
        NetworkState::Online
    };
    ctx.session()
        .await?
        .inner()
        .set_network_state(state)
        .await?;
    Ok(json!({ "state": state_str }).into())
}

async fn sb_grant_permissions(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let perms = parse_permissions(&args)?;
    let origin = nonempty(&args, "origin")?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    if let Some(origin) = origin {
        if let Some(page) = case.pure_cdp_page() {
            page.browser().grant_permissions_for(origin, &perms).await?;
        } else {
            let names: Vec<_> = perms.iter().map(|perm| perm.name()).collect();
            case.execute_cdp_with_params(
                "Browser.grantPermissions",
                json!({ "origin": origin, "permissions": names }),
            )
            .await?;
        }
    } else {
        case.grant_permissions(&perms).await?;
    }
    Ok(json!({
        "granted": perms.iter().map(|p| p.name()).collect::<Vec<_>>(),
        "origin": origin,
    })
    .into())
}

async fn sb_reset_permissions(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    ctx.session().await?.inner().reset_permissions().await?;
    Ok("Permissions reset to defaults.".into())
}

async fn sb_start_har(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let include_content = args.bool_or("include_content", /* default = */ false)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    let key = std::ptr::from_ref(case) as usize;
    ensure_no_active_har(key)?;
    let source = if let Some(page) = case.pure_cdp_page() {
        HarWatchSource::PureCdp(page)
    } else if let Ok(endpoint) = case.devtools_endpoint().await {
        let current_url = match case.current_url().await {
            Ok(url) => Some(url),
            Err(error) => {
                tracing::debug!(%error, "could not read active URL for CDP target matching");
                None
            }
        };
        HarWatchSource::DevTools {
            endpoint,
            current_url,
        }
    } else {
        return Err(crate::error::SeleniumBaseError::unsupported(
            "HAR recording requires Pure CDP or a Chromium DevTools session".to_owned(),
        )
        .into());
    };
    let options = HarOptions::new().content(include_content);
    start_session_har(key, source, options).await?;
    Ok(json!({
        "recording": true,
        "include_content": include_content,
    })
    .into())
}

async fn sb_stop_har(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let format_str = args.choice("format", &["har", "burp-xml", "postman", "curl"], "har")?;
    let format: HarExportFormat = format_str.parse()?;
    let filename = nonempty(&args, "filename")?.unwrap_or(format.default_filename());
    let path = ctx.output_path(nonempty(&args, "folder")?, filename)?;
    let guard = ctx.session().await?;
    let har = stop_session_har(std::ptr::from_ref(guard.inner()) as usize).await?;
    drop(guard);
    export_har_to_path(har, format, &path).await
}

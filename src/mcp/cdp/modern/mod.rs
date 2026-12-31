//! Modern diagnostic, emulation, batch, lazy-group, permission, header, load-state, and semantic locator tools for `cdp`.

mod batch;
mod device;
mod mocks;

use serde_json::{Value, json};

use super::{Cdp, NO_WAIT, timeout_prop};
use crate::mcp::modern::{
    evaluate_security_headers, media_schema, network_state_schema, parse_media_options,
    parse_permissions, permissions_schema, security_headers_schema,
};
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{is_missing, json_output, nonempty};
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, ToolDef};
use crate::sb_cdp::{LoadState, Locator, Page, RoleOptions, State, TextMatch};
use crate::utils::selectors::Selector;

const LOCATOR_STRATEGIES: [&str; 7] = [
    "css",
    "xpath",
    "role",
    "text",
    "label",
    "placeholder",
    "test_id",
];

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    let mut defs = vec![
        ToolDef::new(
            "web_vitals",
            "Web Vitals",
            "Capture Core Web Vitals (LCP, CLS, INP, FCP, TTFB) from the active tab's \
             PerformanceObserver and PerformanceNavigationTiming entries.",
            Effect::Observe,
            Schema::new(),
            web_vitals,
        ),
        ToolDef::new(
            "security_headers",
            "Security Headers",
            "Fetch HTTP response headers for the active tab URL and evaluate them against the \
             baseline or strict security header policy.",
            Effect::Observe,
            security_headers_schema(),
            security_headers,
        ),
        ToolDef::new(
            "grant_permissions",
            "Grant Permissions",
            "Grant browser permissions (such as geolocation, notifications, microphone, camera, \
             or \"all\") without prompting, optionally scoped to one origin.",
            Effect::Set,
            permissions_schema(),
            grant_permissions,
        ),
        ToolDef::new(
            "reset_permissions",
            "Reset Permissions",
            "Reset granted browser permissions back to their defaults.",
            Effect::Set,
            Schema::new(),
            reset_permissions,
        ),
        ToolDef::new(
            "wait_for_load_state",
            "Wait For Load State",
            "Wait until the active tab reaches domcontentloaded, load, or networkidle.",
            Effect::Inspect,
            Schema::new()
                .optional(
                    "state",
                    Prop::choice(
                        &["domcontentloaded", "load", "networkidle"],
                        "Page lifecycle state to wait for",
                    )
                    .default("load"),
                )
                .optional(
                    "timeout",
                    Prop::number("Most seconds to wait (defaults to the page timeout)").min(0.0),
                ),
            wait_for_load_state,
        ),
        ToolDef::new(
            "locate_element",
            "Locate Element",
            "Find or act on elements by semantic locator (role, text, label, placeholder, \
             test_id) or css/xpath, with optional inspect, exists, click, fill, text, role, label, or stable action.",
            Effect::Mixed,
            locate_element_schema(),
            locate_element,
        )
        .untrusted(),
    ];
    defs.extend(emulation_tools());
    defs.extend(batch::tools());
    defs.extend(device::tools());
    defs.extend(mocks::tools());
    defs
}

fn emulation_tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "emulate_media",
            "Emulate Media",
            "Override CSS media type (screen/print), prefers-color-scheme, or \
             prefers-reduced-motion on the active tab (omit all fields to clear overrides).",
            Effect::Set,
            media_schema(),
            emulate_media,
        ),
        ToolDef::new(
            "set_network_state",
            "Set Network State",
            "Switch the active tab between online and offline network emulation.",
            Effect::Set,
            network_state_schema(),
            set_network_state,
        ),
        ToolDef::new(
            "set_extra_http_headers",
            "Set Extra HTTP Headers",
            "Set extra HTTP headers sent with every request on the active tab.",
            Effect::Set,
            Schema::new().required(
                "headers",
                Prop::object("Map of HTTP header names to string values"),
            ),
            set_extra_http_headers,
        ),
    ]
}

fn locate_element_schema() -> Schema {
    Schema::new()
        .optional(
            "by",
            Prop::choice(&LOCATOR_STRATEGIES, "Locator strategy").default("role"),
        )
        .required(
            "value",
            Prop::string("Role name, text, label, placeholder, data-testid, CSS, or XPath"),
        )
        .optional(
            "name",
            Prop::string("Accessible name filter when by=\"role\""),
        )
        .optional(
            "exact",
            Prop::boolean("Require exact text/name match instead of substring").default(false),
        )
        .optional(
            "checked",
            Prop::boolean("Filter checked state when by=\"role\""),
        )
        .optional(
            "disabled",
            Prop::boolean("Filter disabled state when by=\"role\""),
        )
        .optional(
            "action",
            Prop::choice(
                &[
                    "inspect", "exists", "click", "fill", "text", "role", "label", "stable",
                ],
                "What to do with the located element(s)",
            )
            .default("inspect"),
        )
        .optional("text", Prop::string("Text to type when action=\"fill\""))
        .optional("timeout", timeout_prop(5.0))
}

async fn web_vitals(ctx: Ctx<Cdp>, _args: Args) -> Result<Output, ToolError> {
    let vitals = ctx.session().await?.inner().page.web_vitals().await?;
    json_output(vitals)
}

async fn security_headers(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let policy = args.choice("policy", &["baseline", "strict"], "baseline")?;
    let session = ctx.session().await?;
    let page = &session.inner().page;
    let url = page.url().await?;
    let headers = page.security_headers().await?;
    drop(session);
    Ok(evaluate_security_headers(&url, &headers, policy).into())
}

async fn emulate_media(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let opts = parse_media_options(&args)?;
    ctx.session()
        .await?
        .inner()
        .page
        .emulation()
        .media(&opts)
        .await?;
    json_output(opts)
}

async fn set_network_state(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let state = args.choice("state", &["online", "offline"], "online")?;
    let network_state = if state == "offline" {
        crate::NetworkState::Offline
    } else {
        crate::NetworkState::Online
    };
    ctx.session()
        .await?
        .inner()
        .page
        .emulation()
        .set_network_state(network_state)
        .await?;
    Ok(json!({ "state": state }).into())
}

async fn set_extra_http_headers(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let Some(obj) = args.value("headers").and_then(Value::as_object) else {
        return Err(ToolError::invalid(
            "headers",
            "expected a JSON object mapping header names to string values",
        ));
    };
    let mut pairs = Vec::with_capacity(obj.len());
    for (name, val) in obj {
        if name.trim().is_empty() {
            return Err(ToolError::invalid(
                "headers",
                "header names must be non-empty",
            ));
        }
        let Some(text) = val.as_str() else {
            return Err(ToolError::invalid(
                "headers",
                format!("header {name:?} value must be a string"),
            ));
        };
        pairs.push((name.as_str(), text));
    }
    let names: Vec<&str> = pairs.iter().map(|(name, _)| *name).collect();
    ctx.session()
        .await?
        .inner()
        .page
        .set_extra_http_headers(pairs)
        .await?;
    Ok(json!({ "set": names }).into())
}

async fn grant_permissions(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let perms = parse_permissions(&args)?;
    let origin = nonempty(&args, "origin")?;
    let session = ctx.session().await?;
    let browser = session.inner().page.browser();
    if let Some(origin) = origin {
        browser.grant_permissions_for(origin, &perms).await?;
    } else {
        browser.grant_permissions(&perms).await?;
    }
    Ok(json!({
        "granted": perms.iter().map(|p| p.name()).collect::<Vec<_>>(),
        "origin": origin,
    })
    .into())
}

async fn reset_permissions(ctx: Ctx<Cdp>, _args: Args) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner()
        .page
        .browser()
        .reset_permissions()
        .await?;
    Ok("Permissions reset to defaults.".into())
}

async fn wait_for_load_state(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let state_str = args.choice(
        "state",
        &["domcontentloaded", "load", "networkidle"],
        "load",
    )?;
    let state = match state_str {
        "domcontentloaded" => LoadState::DomContentLoaded,
        "networkidle" => LoadState::NetworkIdle,
        _ => LoadState::Load,
    };
    let timeout = if args.value("timeout").is_some() {
        Some(args.seconds_or("timeout", 5.0)?)
    } else {
        None
    };
    let session = ctx.session().await?;
    let page = &session.inner().page;
    match timeout {
        Some(duration) => {
            page.with_timeout(duration)
                .wait_for_load_state(state)
                .await?;
        }
        None => page.wait_for_load_state(state).await?,
    }
    Ok(json!({ "state": state_str }).into())
}

fn build_locator(page: &Page, args: &Args) -> Result<(Locator, &'static str), ToolError> {
    let by = args.choice("by", &LOCATOR_STRATEGIES, "role")?;
    let value = args.str("value")?;
    if value.trim().is_empty() {
        return Err(ToolError::invalid("value", "must be non-empty"));
    }
    let match_mode = if args.bool_or("exact", /* default = */ false)? {
        TextMatch::Exact
    } else {
        TextMatch::Substring
    };
    let locator = match by {
        "css" => page.locator(Selector::css(value)),
        "xpath" => page.locator(Selector::xpath(value)),
        "text" => page.by_text(value, match_mode),
        "label" => page.by_label(value, match_mode),
        "placeholder" => page.by_placeholder(value, match_mode),
        "test_id" => page.by_test_id(value),
        _ => {
            let mut opts = RoleOptions::new().match_mode(match_mode);
            if let Some(name) = nonempty(args, "name")? {
                opts = opts.name(name);
            }
            match args.opt_bool("checked")? {
                Some(true) => opts = opts.checked(),
                Some(false) => opts = opts.unchecked(),
                None => {}
            }
            match args.opt_bool("disabled")? {
                Some(true) => opts = opts.disabled(),
                Some(false) => opts = opts.enabled(),
                None => {}
            }
            page.by_role(value, opts)
        }
    };
    Ok((locator, by))
}

async fn locate_element(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let action = args.choice(
        "action",
        &[
            "inspect", "exists", "click", "fill", "text", "role", "label", "stable",
        ],
        "inspect",
    )?;
    let timeout = args.seconds_or("timeout", 5.0)?;
    let fill_text = if action == "fill" {
        Some(args.str("text")?.to_owned())
    } else {
        None
    };

    let session = ctx.session().await?;
    let (locator, by) = build_locator(&session.inner().page, &args)?;
    let locator = locator.with_timeout(timeout);
    match action {
        "exists" => Ok(json!({ "exists": locator.with_timeout(NO_WAIT).exists().await? }).into()),
        "click" => {
            locator.click().await?;
            Ok(format!("Clicked element located by {by}.").into())
        }
        "fill" => {
            let text = fill_text.as_deref().unwrap_or_default();
            locator.fill(text).await?;
            Ok(format!("Filled element located by {by}.").into())
        }
        "text" => Ok(locator.text().await?.into()),
        "role" => Ok(json!({ "role": locator.computed_role().await? }).into()),
        "label" => Ok(json!({ "label": locator.computed_label().await? }).into()),
        "stable" => Ok(json!({ "stable": locator.is_stable().await? }).into()),
        _ => match locator.wait_for(State::Present).await {
            Ok(()) => {
                let matches: Vec<Value> = locator
                    .infos()
                    .await?
                    .into_iter()
                    .map(|info| json!({ "tag_name": info.tag, "text": info.text }))
                    .collect();
                Ok(json!({ "count": matches.len(), "matches": matches }).into())
            }
            Err(error) if is_missing(&error) => Ok(json!({ "count": 0, "matches": [] }).into()),
            Err(error) => Err(error.into()),
        },
    }
}

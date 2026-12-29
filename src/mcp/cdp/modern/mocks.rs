//! Lazy `mocks` tool group (`mock_network`, `get_mock_calls`, `manage_mock`) for Pure CDP MCP.

use serde_json::{Value, json};

use super::super::Cdp;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, ToolDef};
use crate::sb_cdp::Response;

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "mock_network",
            "Mock Network",
            "Attach or update a stateful per-URL network mock on the active tab. Omit behavior \
             to observe matching requests without modifying them.",
            Effect::Set,
            Schema::new()
                .required("url", Prop::string("URL glob pattern such as */api/todos*"))
                .optional(
                    "method",
                    Prop::string("Optional HTTP method filter (e.g. GET)"),
                )
                .optional(
                    "behavior",
                    Prop::choice(
                        &[
                            "respond",
                            "respondOnce",
                            "abort",
                            "abortOnce",
                            "redirect",
                            "redirectOnce",
                        ],
                        "Response behavior (omit to observe only)",
                    ),
                )
                .optional(
                    "value",
                    Prop::string("Response body for respond*, or target URL for redirect*"),
                )
                .optional(
                    "status_code",
                    Prop::integer("HTTP status code for respond* (default 200)").min(100.0),
                )
                .optional(
                    "headers",
                    Prop::object("Optional response headers for respond*"),
                ),
            mock_network,
        )
        .in_group("mocks"),
        ToolDef::new(
            "get_mock_calls",
            "Get Mock Calls",
            "Read all recorded matching requests for an existing network mock.",
            Effect::Observe,
            Schema::new()
                .required(
                    "url",
                    Prop::string("URL glob pattern registered with mock_network"),
                )
                .optional(
                    "method",
                    Prop::string("Optional HTTP method filter used when creating the mock"),
                ),
            get_mock_calls,
        )
        .in_group("mocks")
        .untrusted(),
        ToolDef::new(
            "manage_mock",
            "Manage Mock",
            "Clear recorded call history (\"clear\"), reset behavior to observe-only (\"reset\"), \
             or detach and remove (\"restore\") an existing network mock.",
            Effect::Set,
            Schema::new()
                .required(
                    "url",
                    Prop::string("URL glob pattern registered with mock_network"),
                )
                .optional("method", Prop::string("Optional HTTP method filter"))
                .required(
                    "action",
                    Prop::choice(&["clear", "reset", "restore"], "Lifecycle action to apply"),
                ),
            manage_mock,
        )
        .in_group("mocks"),
    ]
}

fn mock_key(url: &str, method: Option<&str>) -> String {
    match method {
        Some(m) => format!("{} {url}", m.to_ascii_uppercase()),
        None => url.to_owned(),
    }
}

enum RequestedBehavior {
    Observe,
    Respond(Response),
    RespondOnce(Response),
    Abort,
    AbortOnce,
    Redirect(String),
    RedirectOnce(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManageAction {
    Clear,
    Reset,
    Restore,
}

impl ManageAction {
    fn parse(raw: &str) -> Result<Self, ToolError> {
        match raw.trim() {
            "clear" => Ok(Self::Clear),
            "reset" => Ok(Self::Reset),
            "restore" => Ok(Self::Restore),
            other => Err(ToolError::invalid(
                "action",
                format!("unsupported action '{other}'; expected clear, reset, or restore"),
            )),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Reset => "reset",
            Self::Restore => "restore",
        }
    }
}

fn parse_behavior(behavior: Option<&str>, args: &Args) -> Result<RequestedBehavior, ToolError> {
    match behavior {
        None => Ok(RequestedBehavior::Observe),
        Some("respond") => Ok(RequestedBehavior::Respond(parse_response(args)?)),
        Some("respondOnce") => Ok(RequestedBehavior::RespondOnce(parse_response(args)?)),
        Some("abort") => Ok(RequestedBehavior::Abort),
        Some("abortOnce") => Ok(RequestedBehavior::AbortOnce),
        Some("redirect") => Ok(RequestedBehavior::Redirect(parse_redirect_target(args)?)),
        Some("redirectOnce") => Ok(RequestedBehavior::RedirectOnce(parse_redirect_target(
            args,
        )?)),
        Some(other) => Err(ToolError::invalid(
            "behavior",
            format!("unsupported behavior '{other}'"),
        )),
    }
}

fn parse_redirect_target(args: &Args) -> Result<String, ToolError> {
    let target = args.str("value")?.trim();
    if target.is_empty() {
        return Err(ToolError::invalid(
            "value",
            "redirect behaviors require non-empty string 'value'",
        ));
    }
    Ok(target.to_owned())
}

fn parse_response(args: &Args) -> Result<Response, ToolError> {
    let body = args
        .value("value")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("value", "respond behaviors require string 'value'"))?;
    let status = match args.opt_i64("status_code")? {
        None => 200_u16,
        Some(code) => u16::try_from(code)
            .ok()
            .filter(|c| (100..=599).contains(c))
            .ok_or_else(|| ToolError::invalid("status_code", "must be an HTTP status 100..=599"))?,
    };
    let mut response = Response::new(status, body.as_bytes().to_vec());
    if let Some(headers) = args.value("headers") {
        let map = headers.as_object().ok_or_else(|| {
            ToolError::invalid("headers", "expected a JSON object of string values")
        })?;
        for (name, val) in map {
            let text = val.as_str().ok_or_else(|| {
                ToolError::invalid("headers", format!("header '{name}' must be a string"))
            })?;
            response = response.header(name, text);
        }
    }
    Ok(response)
}

async fn mock_network(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("url")?.to_owned();
    if url.trim().is_empty() {
        return Err(ToolError::invalid("url", "must not be empty"));
    }
    let method = nonempty(&args, "method")?.map(str::to_owned);
    let behavior = nonempty(&args, "behavior")?.map(str::to_owned);
    let requested = parse_behavior(behavior.as_deref(), &args)?;
    let key = mock_key(&url, method.as_deref());

    let mut session = ctx.session().await?;
    if !session.inner().mocks.contains_key(&key) {
        let mock = session
            .inner()
            .page
            .mock_network_with_method(&url, method.as_deref())
            .await?;
        session.inner_mut().mocks.insert(key.clone(), mock);
    }
    let Some(mock) = session.inner().mocks.get(&key) else {
        return Err(ToolError::invalid("url", "could not register network mock"));
    };
    match requested {
        RequestedBehavior::Observe => {}
        RequestedBehavior::Respond(response) => mock.respond(response),
        RequestedBehavior::RespondOnce(response) => mock.respond_once(response),
        RequestedBehavior::Abort => mock.abort(),
        RequestedBehavior::AbortOnce => mock.abort_once(),
        RequestedBehavior::Redirect(target) => mock.redirect(target),
        RequestedBehavior::RedirectOnce(target) => mock.redirect_once(target),
    }
    Ok(json!({
        "url": url,
        "method": method,
        "behavior": behavior.unwrap_or_else(|| "observe".to_owned()),
        "call_count": mock.call_count(),
    })
    .into())
}

async fn get_mock_calls(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("url")?;
    let method = nonempty(&args, "method")?;
    let key = mock_key(url, method);
    let session = ctx.session().await?;
    let mock = session.inner().mocks.get(&key).ok_or_else(|| {
        ToolError::invalid("url", format!("no active mock registered for '{key}'"))
    })?;
    let calls: Vec<Value> = mock
        .calls()
        .into_iter()
        .map(|req| {
            json!({
                "url": req.url,
                "method": req.method,
                "resource_type": format!("{:?}", req.resource_type),
                "headers": req.headers,
            })
        })
        .collect();
    Ok(json!({ "url": url, "call_count": calls.len(), "calls": calls }).into())
}

async fn manage_mock(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("url")?.to_owned();
    let method = nonempty(&args, "method")?.map(str::to_owned);
    let action = ManageAction::parse(args.str("action")?)?;
    let key = mock_key(&url, method.as_deref());
    let mut session = ctx.session().await?;
    match action {
        ManageAction::Restore => {
            let mock = session.inner_mut().mocks.remove(&key).ok_or_else(|| {
                ToolError::invalid("url", format!("no active mock registered for '{key}'"))
            })?;
            mock.restore().await?;
            Ok(json!({ "url": url, "action": action.as_str(), "removed": true }).into())
        }
        ManageAction::Clear => {
            let mock = session.inner().mocks.get(&key).ok_or_else(|| {
                ToolError::invalid("url", format!("no active mock registered for '{key}'"))
            })?;
            mock.clear();
            Ok(
                json!({ "url": url, "action": action.as_str(), "call_count": mock.call_count() })
                    .into(),
            )
        }
        ManageAction::Reset => {
            let mock = session.inner().mocks.get(&key).ok_or_else(|| {
                ToolError::invalid("url", format!("no active mock registered for '{key}'"))
            })?;
            mock.reset();
            Ok(
                json!({ "url": url, "action": action.as_str(), "call_count": mock.call_count() })
                    .into(),
            )
        }
    }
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
    async fn mock_network_validates_inputs_before_enabling_fetch_and_manage_mock_requires_action() {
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
            .call("enable_tools", json_map(json!({ "groups": ["mocks"] })))
            .await
            .expect("enable mocks group");

        for bad_args in [
            json!({ "url": "*/api/a*", "behavior": "bogus" }),
            json!({ "url": "*/api/b*", "behavior": "respond" }),
            json!({ "url": "*/api/c*", "behavior": "respond", "value": "ok", "status_code": 999 }),
            json!({ "url": "*/api/d*", "behavior": "redirect" }),
            json!({ "url": "*/api/e*", "behavior": "redirectOnce", "value": "   " }),
        ] {
            let err = server
                .call("mock_network", json_map(bad_args))
                .await
                .expect_err("invalid mock_network args must fail");
            assert!(!err.to_string().is_empty(), "{err}");
        }
        assert!(
            ctrl.calls_to("Fetch.enable").is_empty(),
            "failed validation must not enable CDP Fetch interception"
        );

        server
            .call(
                "mock_network",
                json_map(json!({ "url": "*/api/valid*", "method": "GET", "behavior": "abort" })),
            )
            .await
            .expect("register valid mock");
        assert_eq!(ctrl.calls_to("Fetch.enable").len(), 1);

        let missing_action = server
            .call(
                "manage_mock",
                json_map(json!({ "url": "*/api/valid*", "method": "GET" })),
            )
            .await
            .expect_err("manage_mock must require action instead of defaulting to clear");
        assert!(
            missing_action.to_string().contains("required"),
            "{missing_action}"
        );
    }
}

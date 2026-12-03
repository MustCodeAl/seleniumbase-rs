---
title: "MCP Server & Client API (mcp)"
sidebarTitle: "MCP server & client"
description: "API reference for seleniumbase_rs::mcp (features mcp-server and mcp-client): Profile, serve, Host, Session<S>, HttpOptions, HttpServer, serve_http, FailureReport, ToolDef, ResourceDef, PromptDef, and McpClient."
---

<Badge color="blue">Feature: mcp-server</Badge> <Badge color="purple">Feature: mcp-client</Badge> <Badge color="green">Feature: mcp-tokensave</Badge>

`seleniumbase_rs::mcp` provides both the Model Context Protocol servers (`cdp`, `driver`, `sb`, `dev`) and a typed MCP client (`mcp::client`, enabled by `mcp-client`). The optional `mcp-tokensave` feature adds the read-only `tokensave_query` tool to `mcp::dev`.

```toml Cargo.toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", features = ["mcp-server"] }
```

## Server profiles & stdio entrypoint

| Item | Signature | Role |
|---|---|---|
| `Profile` | `Cdp` \| `Driver` \| `Sb` \| `Dev` *(non-exhaustive)* | Server preset: pure CDP, WebDriver (`Driver()`), `BaseCase` (`SB()` + stealth), or browserless `dev` diagnostics. `Profile::ALL`, `Profile::name(self) -> &'static str`, `FromStr`. |
| `serve` | `pub async fn serve(profile: Profile) -> Result<(), SeleniumBaseError>` | Serves `profile` over stdio with `Settings::from_env()` until client disconnect or `SIGINT`/`SIGTERM`, then shuts down the browser within `timeout_from_env()`. |
| `serve_with` | `pub async fn serve_with(profile: Profile, settings: Settings) -> Result<(), SeleniumBaseError>` | Same as `serve`, using explicit `Settings` (e.g., custom `plugin_selection` or `output_dir`). |

Submodules exposing each server's `host(settings)` constructor: `mcp::cdp`, `mcp::driver`, `mcp::sb`, `mcp::dev`.

### Developer diagnostics server (`mcp::dev`)

`Profile::Dev` (`sbrs-mcp --server dev`) runs without launching a browser and exposes 13 read-only/diagnostic tools by default (14 with `mcp-tokensave`):

| Group | Tools | Notes |
|---|---|---|
| API & parity lookup | `find_api`, `parity_lookup` | Queries the embedded `api_index.json` and `parity/api.toml` tables. |
| Authoring & scaffolding | `python_to_rust`, `scaffold`, `scaffold_plugin` | Converts Python SeleniumBase/Selenium code and generates Rust test or plugin crates. |
| CLI & plugins | `cli_help`, `list_plugins`, `plugin_info`, `install_driver` | Inspects `sbrs` commands and built-in plugins (`install_driver` is the only tool that writes to disk). |
| Diagnostics & quality | `explain_error`, `check_config`, `diagnose_environment`, `deslopfy_check` | Explains `SeleniumBaseError` text, validates settings, inspects Chrome/driver installs, and runs workspace-confined `cargo deslopfy --format json` (accepting optional `project` and `changed_since`). |
| Code intelligence *(feature `mcp-tokensave`)* | `tokensave_query` | Runs read-only `tokensave tool <command> --json` queries (`status`, `search`, `context`, `callers`, `callees`, `impact`, `read`, `files`, `health`, `affected`, `diff`) via the local `tokensave` CLI. |

---

## Streamable HTTP server (`mcp::http`)

Uses minimal `axum` (`tokio`, `http1`) with bearer-token authentication (`Authorization: Bearer ...` checked against SHA-256 hash) and Origin/Host validation.

| Item | Type / Signature | Role |
|---|---|---|
| Defaults | `DEFAULT_LISTEN` (`127.0.0.1:8931`), `DEFAULT_PATH` (`"/mcp"`), `DEFAULT_MAX_SESSIONS` (`4`), `DEFAULT_IDLE` (`15 min`), `TOKEN_VAR` (`"SB_MCP_TOKEN"`) | Default listener and environment token variable. |
| `HttpOptions` | `HttpOptions::builder()` -> `listen`, `path`, `token`, `allow_origin`, `allow_host`, `max_sessions`, `idle`, `no_token`, `build() -> Result<HttpOptions>`; `into_builder()`, `validate()`, `exposure_warning()` | HTTP server configuration. Uses `SecretString` (`ExposeSecret`) for bearer tokens. |
| `generate_token` | `pub fn generate_token() -> Result<SecretString, SeleniumBaseError>` | Generates a cryptographically random bearer token. |
| `HttpServer` | `bind(profile, settings, options)`, `bind_with(build_host, options)`, `local_addr()`, `url()`, `name()`, `warning()`, `grace(Duration)`, `serve(shutdown_future)` | Bound streamable HTTP server handle. |
| `serve_http` | `pub async fn serve_http(profile: Profile, settings: Settings, options: HttpOptions) -> Result<(), SeleniumBaseError>` | Binds and serves `profile` over HTTP until shutdown signal. |

---

## Server host, session & tools (`mcp::host`)

| Item | Key methods / fields | Role |
|---|---|---|
| `Settings` / `SettingsBuilder` | `new(output_dir)`, `from_env()`, `builder()`, `into_builder()`, `output_dir()`, `output_path(folder, file)`, `plugin_selection()`, `browser_binary()` | Server settings (`OUTPUT_DIR_VAR = "SB_MCP_OUTPUT_DIR"`). |
| `Closeable` | `pub trait Closeable: Send + 'static` | Trait implemented by browser sessions managed inside `Host<S>`. |
| `Host<S>` | `new(...)`, `resources(Vec<ResourceDef<S>>)`, `prompts(Vec<PromptDef>)`, `missing_prompt_tools()` | Stateful MCP server pairing a list of `ToolDef`s with one shared session slot `S`. |
| `Ctx<S>` | `new(settings)`, `settings()`, `progress()`, `session() -> Result<Session<S>, ToolError>`, `try_session() -> Option<Session<S>>`, `start(create) -> Result<Started, ToolError>`, `take() -> Option<S>` | Per-call handler context guarding the shared browser lock so concurrent calls never interleave. |
| `Session<S>` | `inner(&self) -> &S`, `inner_mut(&mut self) -> &mut S`, `AsRef<S>`, `AsMut<S>` | Locked view of the active session with explicit `inner` / `inner_mut` and `AsRef` / `AsMut` accessors. |
| `Started` | `Created` \| `AlreadyRunning` | Result of `Ctx::start`. |
| Untrusted content metadata | `UNTRUSTED_NOTICE`, `UNTRUSTED_META_KEY` (`"sbrs/untrusted_content"`) | Prompt-injection notice attached to page-derived tool outputs. |
| Tool / resource / prompt types | `Args`, `Effect`, `Output`, `ToolDef`, `ToolError`, `ToolFuture`, `FailureReport`, `ResourceDef`, `ResourceBody`, `ResourceError`, `ResourceFuture`, `PromptDef`, `PromptArg`, `Render`, `Prop`, `Schema`, `Progress`, `ProgressSink`, `ProgressUpdate` | Strongly typed schema, tool result, progress streaming, and error-recovery report types. |

---

## MCP Client (`mcp::client`, feature `mcp-client`)

Connect to any stdio child process or streamable HTTP MCP server using `McpClient`:

| Item | Role |
|---|---|
| `Target` | Target server transport (`Target::label(&self) -> String`), supporting stdio process launch and HTTP endpoints (`bearer: Option<SecretString>`). |
| `McpClient::connect(target, timeout)` | Connects to `target` within `timeout` (`connect_with` accepts custom transport). |
| `server_info() -> ServerSummary` | Server name, version, and advertised capabilities. |
| `list_tools()`, `call(name, args)` | Lists `ToolSummary` entries and invokes tools returning `CallOutcome`. |
| `list_resources()`, `read_resource(uri)` | Lists `ResourceSummary` items and fetches `ResourceContent`. |
| `list_prompts()`, `prompt(name, args)` | Lists `PromptSummary` items and renders `PromptOutcome`. |
| `close(self)` | Shuts down the MCP client session cleanly. |

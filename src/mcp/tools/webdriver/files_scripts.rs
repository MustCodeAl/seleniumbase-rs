//! Output-directory artifacts (screenshots, HTML, PDF, downloads), JS execution, and visual cues.

use serde_json::{Value, json};

use super::on_element;
use crate::api::base_case::BaseCase;
use crate::common::{DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_READ_TIMEOUT};
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::Ctx;
use crate::mcp::modern::{parse_pdf_options, pdf_options_to_cdp_params};
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Output, ToolError};

/// The largest download the server will write to disk, in bytes.
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// The most loops one `highlight` call may play (each takes about 0.2 s).
const MAX_HIGHLIGHT_LOOPS: usize = 100;
const DEFAULT_HIGHLIGHT_LOOPS: usize = 4;

/// Captures a viewport or full-page screenshot.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ScreenshotScope {
    Viewport,
    FullPage,
}

/// Saves a screenshot as `name` in `folder` under the output directory.
async fn save_screenshot_as(
    ctx: &Ctx<BaseCase>,
    folder: Option<&str>,
    name: &str,
    scope: ScreenshotScope,
) -> Result<Output, ToolError> {
    let path = ctx.output_path(folder, name)?;
    let guard = ctx.session().await?;
    let bytes = match scope {
        ScreenshotScope::FullPage => guard.inner().full_page_screenshot_as_png().await?,
        ScreenshotScope::Viewport => guard.inner().screenshot_as_png().await?,
    };
    drop(guard);
    ctx.write_output_file(&path, &bytes).await?;
    Ok(format!("Screenshot saved as {name}").into())
}

pub(in crate::mcp) async fn save_screenshot(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let name = nonempty(&args, "name")?.unwrap_or("screenshot.png");
    let scope = if args.bool_or("full_page", /* default = */ false)? {
        ScreenshotScope::FullPage
    } else {
        ScreenshotScope::Viewport
    };
    save_screenshot_as(&ctx, nonempty(&args, "folder")?, name, scope).await
}

/// The `driver` server's form, which names the file `filename`.
pub(in crate::mcp) async fn save_screenshot_file(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let name = nonempty(&args, "filename")?.unwrap_or("screenshot.png");
    let scope = if args.bool_or("full_page", /* default = */ false)? {
        ScreenshotScope::FullPage
    } else {
        ScreenshotScope::Viewport
    };
    save_screenshot_as(&ctx, None, name, scope).await
}

pub(in crate::mcp) async fn save_page_source(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let name = nonempty(&args, "name")?.unwrap_or("page_source.html");
    let path = ctx.output_path(nonempty(&args, "folder")?, name)?;
    let source = ctx.session().await?.inner().page_source().await?;
    ctx.write_output_file(&path, source.as_bytes()).await?;
    Ok(format!("Page source saved as {name}").into())
}

pub(in crate::mcp) async fn print_to_pdf(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    use base64::Engine as _;

    let name = nonempty(&args, "name")?.unwrap_or("page.pdf");
    let path = ctx.output_path(nonempty(&args, "folder")?, name)?;
    let pdf_options = parse_pdf_options(&args)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    if let Some(opts) = pdf_options {
        let bytes = if let Some(page) = case.pure_cdp_page() {
            page.pdf_with(&opts).await?
        } else {
            let params = pdf_options_to_cdp_params(&opts);
            let response = case
                .execute_cdp_with_params("Page.printToPDF", params)
                .await?;
            let encoded = response
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    SeleniumBaseError::unsupported("PDF data missing from CDP response".to_owned())
                })?;
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|error| {
                    SeleniumBaseError::unsupported(format!("Failed to decode PDF: {error:#}"))
                        .with_source(error)
                })?
        };
        drop(guard);
        ctx.write_output_file(&path, &bytes).await?;
    } else {
        let safe_path = ctx.ensure_confined_write_path(&path).await?;
        case.print_to_pdf(&safe_path).await?;
    }
    Ok(format!("Page saved as PDF: {name}").into())
}

pub(in crate::mcp) async fn download_file(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let url = args.str("file_url")?;
    let Ok(parsed) = url::Url::parse(url) else {
        return Err(ToolError::invalid("file_url", "not a valid URL"));
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ToolError::invalid(
            "file_url",
            "only http and https are supported",
        ));
    }
    let name = crate::artifacts::download_file_name(url);
    let folder = nonempty(&args, "destination_folder")?.unwrap_or("downloaded_files");
    let path = ctx.output_path(Some(folder), &name)?;

    crate::install_tls_provider();
    let mut response = reqwest::Client::builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?
        .get(parsed.clone())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?
    {
        if body.len() as u64 + chunk.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err(SeleniumBaseError::download(url, "larger than the download limit").into());
        }
        body.extend_from_slice(&chunk);
    }
    ctx.write_output_file(&path, &body).await?;
    Ok(format!("Downloaded {url}").into())
}

/// Evaluates an expression with the DevTools `Runtime.evaluate`, awaiting a
/// returned promise.
pub(in crate::mcp) async fn evaluate(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let expression = args.str("expression")?;
    let response = ctx
        .session()
        .await?
        .inner()
        .execute_cdp_with_params(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
        )
        .await?;
    if let Some(details) = response.get("exceptionDetails") {
        let reason = details["exception"]["description"]
            .as_str()
            .or_else(|| details["text"].as_str())
            .unwrap_or("the expression threw");
        return Err(SeleniumBaseError::assertion_failed(reason.to_owned()).into());
    }
    Ok(Output::Json(response["result"]["value"].clone()))
}

pub(in crate::mcp) async fn execute_script(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let script = args.str("script")?;
    Ok(Output::Json(
        ctx.session().await?.inner().execute_script(script).await?,
    ))
}

pub(in crate::mcp) async fn highlight(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    // Cap loops so a high argument cannot stall the browser session.
    let loops = args
        .opt_usize("loops")?
        .unwrap_or(DEFAULT_HIGHLIGHT_LOOPS)
        .min(MAX_HIGHLIGHT_LOOPS);
    let loops = u32::try_from(loops).unwrap_or(1);
    on_element(ctx, args, async |case, selector, _| {
        case.highlight(selector).loops(loops).await?;
        Ok(format!("Highlighted {selector}"))
    })
    .await
}

pub(in crate::mcp) async fn flash(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let duration = args.seconds_or("duration", 1.0)?;
    ctx.session()
        .await?
        .inner_mut()
        .flash(selector)
        .duration(duration)
        .await?;
    Ok(format!("Flashed {selector}").into())
}

pub(in crate::mcp) async fn sleep(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let seconds = args.seconds_or("seconds", 0.0)?;
    ctx.session()
        .await?
        .inner()
        .sleep(seconds.as_secs_f64())
        .await;
    Ok(format!("Slept {}s", seconds.as_secs_f64()).into())
}

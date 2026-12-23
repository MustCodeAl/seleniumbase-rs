//! Saving the page and recording/exporting HAR traffic into the server's output directory.

use serde_json::json;

use super::Cdp;
use crate::mcp::ctx::{Ctx, ToolDef};
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{nonempty, write_file};
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::sb_cdp::{HarExportFormat, HarOptions};

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    vec![
        ToolDef::new(
            "save_page",
            "Save Page",
            "Save the active tab as a PNG screenshot, an HTML file or a PDF in the server's \
             output directory. Replaces a file of the same name.",
            Effect::Overwrite,
            Schema::new()
                .optional(
                    "format",
                    Prop::choice(&["screenshot", "html", "pdf"], "What to save")
                        .default("screenshot"),
                )
                .optional(
                    "filename",
                    Prop::string("Defaults to screenshot.png, page_source.html or page.pdf"),
                )
                .optional("folder", Prop::string("Sub-folder of the output directory")),
            save_page,
        ),
        ToolDef::new(
            "start_har",
            "Start HAR Capture",
            "Start recording the active tab's HTTP network traffic (HAR 1.2) until stop_har \
             is called. Calling start_har while a recording is already active fails.",
            Effect::Set,
            Schema::new().optional(
                "include_content",
                Prop::boolean("Capture response bodies in the HAR recording").default(false),
            ),
            start_har,
        ),
        ToolDef::new(
            "stop_har",
            "Stop HAR Capture",
            "Stop the active HAR recording and export the captured traffic as HAR 1.2 JSON, \
             Burp Suite XML, Postman Collection v2.1 JSON, or POSIX cURL commands in the \
             server's output directory.",
            Effect::Overwrite,
            Schema::new()
                .optional(
                    "format",
                    Prop::choice(
                        &["har", "burp-xml", "postman", "curl"],
                        "Export format for the captured traffic",
                    )
                    .default("har"),
                )
                .optional(
                    "filename",
                    Prop::string(
                        "Output file name; defaults to capture.har, capture.burp.xml, \
                         capture.postman_collection.json, or capture.curl.sh",
                    ),
                )
                .optional("folder", Prop::string("Sub-folder of the output directory")),
            stop_har,
        ),
    ]
}

async fn save_page(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let format = args.choice("format", &["screenshot", "html", "pdf"], "screenshot")?;
    let default_name = match format {
        "screenshot" => "screenshot.png",
        "html" => "page_source.html",
        _ => "page.pdf",
    };
    let name = nonempty(&args, "filename")?.unwrap_or(default_name);
    let path = ctx.output_path(nonempty(&args, "folder")?, name)?;
    let session = ctx.session().await?;
    let page = &session.inner().page;

    let bytes = match format {
        "screenshot" => page.screenshot().await?,
        "html" => page.content().await?.into_bytes(),
        _ => page.pdf().await?,
    };
    write_file(&path, &bytes).await?;
    Ok(format!("Saved {format} as {}", path.display()).into())
}

async fn start_har(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let include_content = args.bool_or("include_content", /* default = */ false)?;
    let mut session = ctx.session().await?;
    if session.inner().har.is_some() {
        return Err(ToolError::Refused(
            "a HAR recording is already active; call stop_har before starting another".to_owned(),
        ));
    }
    let options = HarOptions::new().content(include_content);
    let recorder = session.inner().page.start_har_with(options).await?;
    session.inner_mut().har = Some(recorder);
    Ok(json!({
        "recording": true,
        "include_content": include_content,
    })
    .into())
}

async fn stop_har(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let format_str = args.choice("format", &["har", "burp-xml", "postman", "curl"], "har")?;
    let format: HarExportFormat = format_str
        .parse()
        .map_err(|error| ToolError::invalid("format", format!("{error}")))?;
    let filename = nonempty(&args, "filename")?.unwrap_or(format.default_filename());
    let path = ctx.output_path(nonempty(&args, "folder")?, filename)?;

    let mut session = ctx.session().await?;
    let Some(recorder) = session.inner_mut().har.take() else {
        return Err(ToolError::Refused(
            "no HAR recording is active; call start_har first".to_owned(),
        ));
    };
    let har = recorder.finish().await?;
    let entries = har.log.entries.len();
    let exported = har.export(format)?;
    write_file(&path, exported.as_bytes()).await?;
    Ok(json!({
        "format": format.as_str(),
        "entries": entries,
        "path": path.display().to_string(),
    })
    .into())
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::mcp::Settings;
    use crate::sb_cdp::Browser;

    fn object(value: Value) -> Map<String, Value> {
        serde_json::from_value(value).expect("JSON object args")
    }

    async fn mocked_cdp_host() -> (tempfile::TempDir, crate::mcp::Host<Cdp>, crate::sb_cdp::MockCtrl)
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let (browser, ctrl) = Browser::new_mocked();
        ctrl.on("Target.getTargets", |_| {
            json!({ "targetInfos": [{ "targetId": "T1", "type": "page", "url": "https://example.test/" }] })
        });
        ctrl.on("Target.attachToTarget", |_| json!({ "sessionId": "S1" }));
        ctrl.on("Browser.getVersion", |_| {
            json!({ "product": "Chrome/136.0.0.0" })
        });
        let cdp = Cdp::attach(browser).await.expect("attach mocked browser");
        let host = super::super::host(Settings::new(dir.path())).with_session(cdp);
        (dir, host, ctrl)
    }

    #[tokio::test]
    async fn start_har_and_stop_har_export_all_supported_formats() {
        let (_dir, host, _ctrl) = mocked_cdp_host().await;

        let err = host
            .call("stop_har", object(json!({})))
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::Refused(_)), "{err:?}");

        for (format, filename, needle) in [
            ("har", "out.har", "\"version\": \"1.2\""),
            ("burp-xml", "out.xml", "<items burpVersion="),
            ("postman", "out.postman.json", "collection/v2.1.0"),
            ("curl", "out.sh", ""),
        ] {
            let started = host
                .call("start_har", object(json!({ "include_content": true })))
                .await
                .expect("start_har succeeds");
            assert!(started.to_text().contains("\"recording\":true"));

            let dup = host
                .call("start_har", object(json!({})))
                .await
                .unwrap_err();
            assert!(matches!(dup, ToolError::Refused(_)), "{dup:?}");

            let stopped = host
                .call(
                    "stop_har",
                    object(json!({ "format": format, "filename": filename })),
                )
                .await
                .expect("stop_har succeeds");
            let payload: Value = serde_json::from_str(&stopped.to_text()).expect("json reply");
            assert_eq!(payload["format"], format);
            let written_path = payload["path"].as_str().expect("output path");
            let body = std::fs::read_to_string(written_path).expect("read exported file");
            assert!(
                body.contains(needle),
                "format={format} missing {needle:?} in {body:?}"
            );
        }
    }
}

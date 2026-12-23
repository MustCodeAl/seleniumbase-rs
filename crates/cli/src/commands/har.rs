//! `sbrs har`: convert recorded HAR 1.2 files into security and API testing formats.
//!
//! Supports exporting HAR 1.2 archives to Burp Suite XML (`burp-xml`), Postman Collection
//! v2.1 (`postman`), POSIX cURL commands (`curl`), Netscape HTTP Cookie Files (`cookies`),
//! or pretty-printed HAR 1.2 JSON (`har`).

use std::io::Write as _;
use std::path::Path;

use seleniumbase_rs::sb_cdp::{Har, HarExportFormat};

/// Export targets accepted by `sbrs har convert --format`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HarConvertFormat {
    Har,
    BurpXml,
    Postman,
    Curl,
    Cookies,
}

impl HarConvertFormat {
    /// Parses a format token (`har`, `burp-xml`, `postman`, `curl`, `cookies`).
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "har" => Ok(Self::Har),
            "burp-xml" | "burp_xml" | "burp" => Ok(Self::BurpXml),
            "postman" | "postman-v2.1" | "postman_v2_1" => Ok(Self::Postman),
            "curl" => Ok(Self::Curl),
            "cookies" | "netscape" | "netscape-cookies" => Ok(Self::Cookies),
            other => Err(format!(
                "unsupported HAR export format {other:?}; expected har, burp-xml, postman, curl, or cookies"
            )),
        }
    }
}

/// Converts the HAR file at `from` into `format`, writing to `out` (or stdout when `None`).
pub(crate) fn convert(
    from: &Path,
    format: HarConvertFormat,
    out: Option<&Path>,
    collection_name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let har = Har::load(from)?;
    let rendered = render_har(&har, format, collection_name)?;
    if let Some(dest) = out {
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(dest, rendered)?;
    } else {
        let mut stdout = std::io::stdout();
        stdout.write_all(rendered.as_bytes())?;
        if !rendered.ends_with('\n') {
            stdout.write_all(b"\n")?;
        }
        stdout.flush()?;
    }
    Ok(())
}

/// Pure renderer for unit tests and CLI execution.
pub(crate) fn render_har(
    har: &Har,
    format: HarConvertFormat,
    collection_name: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    let rendered = match format {
        HarConvertFormat::Har => har.export(HarExportFormat::Har)?,
        HarConvertFormat::BurpXml => har.export(HarExportFormat::BurpXml)?,
        HarConvertFormat::Postman => {
            har.to_postman_collection_v2_1(collection_name.unwrap_or("seleniumbase-rs capture"))?
        }
        HarConvertFormat::Curl => har.export(HarExportFormat::Curl)?,
        HarConvertFormat::Cookies => har.to_netscape_cookies(),
    };
    Ok(rendered)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_HAR: &str = r#"{
  "log": {
    "version": "1.2",
    "creator": { "name": "test", "version": "1.0" },
    "entries": [
      {
        "startedDateTime": "2026-12-23T12:00:00.000Z",
        "time": 12.0,
        "request": {
          "method": "GET",
          "url": "https://example.test/hello?a=1",
          "httpVersion": "HTTP/1.1",
          "cookies": [{ "name": "tok", "value": "val", "domain": "example.test", "path": "/", "secure": true }],
          "headers": [{ "name": "Accept", "value": "text/plain" }],
          "queryString": [{ "name": "a", "value": "1" }],
          "headersSize": -1,
          "bodySize": 0
        },
        "response": {
          "status": 200,
          "statusText": "OK",
          "httpVersion": "HTTP/1.1",
          "cookies": [],
          "headers": [{ "name": "Content-Type", "value": "text/plain" }],
          "content": { "size": 2, "mimeType": "text/plain", "text": "hi" },
          "redirectURL": "",
          "headersSize": -1,
          "bodySize": 2
        },
        "cache": {},
        "timings": { "blocked": 0, "dns": -1, "connect": -1, "send": 1, "wait": 5, "receive": 6, "ssl": -1 }
      }
    ]
  }
}"#;

    #[test]
    fn convert_writes_burp_xml_postman_curl_and_cookies_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("sample.har");
        std::fs::write(&src, MINIMAL_HAR).expect("write har");

        let xml_out = dir.path().join("out.xml");
        convert(&src, HarConvertFormat::BurpXml, Some(&xml_out), None).expect("burp xml");
        let xml = std::fs::read_to_string(&xml_out).expect("read xml");
        assert!(xml.contains("<items burpVersion="));
        assert!(xml.contains("https://example.test/hello?a=1"));

        let postman_out = dir.path().join("out.postman.json");
        convert(
            &src,
            HarConvertFormat::Postman,
            Some(&postman_out),
            Some("CLI Export"),
        )
        .expect("postman");
        let postman = std::fs::read_to_string(&postman_out).expect("read postman");
        assert!(postman.contains("\"name\": \"CLI Export\""));
        assert!(postman.contains("collection/v2.1.0"));

        let curl_out = dir.path().join("out.sh");
        convert(&src, HarConvertFormat::Curl, Some(&curl_out), None).expect("curl");
        let curl = std::fs::read_to_string(&curl_out).expect("read curl");
        assert!(curl.contains("curl -X 'GET' 'https://example.test/hello?a=1'"));

        let cookies_out = dir.path().join("cookies.txt");
        convert(&src, HarConvertFormat::Cookies, Some(&cookies_out), None).expect("cookies");
        let cookies = std::fs::read_to_string(&cookies_out).expect("read cookies");
        assert!(cookies.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(cookies.contains("example.test\tFALSE\t/\tTRUE\t0\ttok\tval"));
    }

    #[test]
    fn parse_rejects_unknown_format() {
        assert!(HarConvertFormat::parse("burp-xml").is_ok());
        assert!(HarConvertFormat::parse("postman").is_ok());
        assert!(HarConvertFormat::parse("curl").is_ok());
        assert!(HarConvertFormat::parse("cookies").is_ok());
        assert!(HarConvertFormat::parse("har").is_ok());
        assert!(HarConvertFormat::parse("invalid").is_err());
    }
}

//! Confined file reading for `sbrs://output/{+path}` resources.

use std::path::{Path, PathBuf};

use super::{ResourceBody, ResourceError};
#[cfg(test)]
use crate::mcp::Settings;
use crate::mcp::ctx::Ctx;

#[derive(Clone, Copy, Eq, PartialEq)]
enum FallbackKind {
    Text,
    Binary,
}

/// The media type of a file, from its extension.
fn mime_type(path: &Path, fallback: FallbackKind) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "xml" => "application/xml",
        "js" => "text/javascript",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ if fallback == FallbackKind::Text => "text/plain",
        _ => "application/octet-stream",
    }
}

/// `path` with its `%XX` escapes decoded.
pub(super) fn percent_decode(path: &str) -> Result<String, ResourceError> {
    let invalid = || ResourceError::Invalid(format!("{path:?} is not a valid resource path"));
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = bytes.get(at + 1..at + 3).ok_or_else(invalid)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return Err(invalid());
            }
            let Ok(hex) = std::str::from_utf8(hex) else {
                return Err(invalid());
            };
            let Ok(byte) = u8::from_str_radix(hex, 16) else {
                return Err(invalid());
            };
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    let Ok(text) = String::from_utf8(decoded) else {
        return Err(invalid());
    };
    Ok(text)
}

fn decode_confined_path(path: &str) -> Result<String, ResourceError> {
    let decoded = percent_decode(path)?;
    if decoded.contains('\0') {
        return Err(ResourceError::Invalid(
            "a resource path cannot hold a NUL".to_owned(),
        ));
    }
    Ok(decoded)
}

fn finish_output_body(real: &Path, bytes: Vec<u8>) -> ResourceBody {
    match String::from_utf8(bytes) {
        Ok(text) => ResourceBody::text(text, mime_type(real, FallbackKind::Text)),
        Err(error) => ResourceBody::blob(error.into_bytes(), mime_type(real, FallbackKind::Binary)),
    }
}

/// Reads `decoded` at `wanted` inside `output_dir`, verifying canonical containment and `limit`.
async fn read_confined_output(
    output_dir: &Path,
    wanted: &Path,
    decoded: &str,
    limit: u64,
) -> Result<(PathBuf, Vec<u8>), ResourceError> {
    let not_found =
        || ResourceError::NotFound(format!("no file {decoded:?} in the output directory"));
    let root = match tokio::fs::canonicalize(output_dir).await {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(not_found()),
        Err(error) => {
            tracing::debug!(path = %output_dir.display(), %error, "cannot open resource output directory");
            return Err(ResourceError::Failed(format!(
                "output directory {} could not be opened: {error:#}",
                output_dir.display()
            )));
        }
    };
    let real = match tokio::fs::canonicalize(wanted).await {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(not_found()),
        Err(error) => {
            tracing::debug!(path = %wanted.display(), %error, "cannot resolve output resource path");
            return Err(ResourceError::Failed(format!(
                "{decoded:?} could not be read: {error:#}"
            )));
        }
    };
    // A link inside the folder that points out of it ends up outside `root`.
    if !real.starts_with(&root) {
        return Err(ResourceError::Invalid(format!(
            "{decoded:?} leads out of the output directory"
        )));
    }
    let metadata = match tokio::fs::metadata(&real).await {
        Ok(meta) => meta,
        Err(error) => {
            tracing::debug!(path = %real.display(), %error, "cannot stat output resource");
            return Err(ResourceError::Failed(format!(
                "{decoded:?} could not be read: {error:#}"
            )));
        }
    };
    validate_output_metadata(&metadata, decoded, limit)?;
    let bytes = match tokio::fs::read(&real).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::debug!(path = %real.display(), %error, "cannot read output resource");
            return Err(ResourceError::Failed(format!(
                "{decoded:?} could not be read: {error:#}"
            )));
        }
    };
    Ok((real, bytes))
}

fn validate_output_metadata(
    metadata: &std::fs::Metadata,
    decoded: &str,
    limit: u64,
) -> Result<(), ResourceError> {
    if !metadata.file_type().is_file() {
        return Err(ResourceError::Invalid(format!("{decoded:?} is not a file")));
    }
    if metadata.len() > limit {
        return Err(ResourceError::Invalid(format!(
            "{decoded:?} is {} bytes; resources are limited to {limit}",
            metadata.len()
        )));
    }
    Ok(())
}

pub(super) async fn read_ctx_output<S: Send + 'static>(
    ctx: &Ctx<S>,
    path: &str,
    limit: u64,
) -> Result<ResourceBody, ResourceError> {
    let decoded = decode_confined_path(path)?;
    let wanted = match ctx.output_path(None, &decoded) {
        Ok(path) => path,
        Err(error) => return Err(ResourceError::Invalid(format!("{error:#}"))),
    };
    let (real, bytes) = read_confined_output(ctx.output_dir(), &wanted, &decoded, limit).await?;
    Ok(finish_output_body(&real, bytes))
}

/// Reads the file `path` (percent-encoded) under the output directory of
/// `settings`, refusing anything that is not a regular file inside it.
#[cfg(test)]
pub(super) async fn read_output(
    settings: &Settings,
    path: &str,
    limit: u64,
) -> Result<ResourceBody, ResourceError> {
    let decoded = decode_confined_path(path)?;
    let wanted = match settings.output_path(None, &decoded) {
        Ok(path) => path,
        Err(error) => return Err(ResourceError::Invalid(format!("{error:#}"))),
    };
    let (real, bytes) =
        read_confined_output(settings.output_dir(), &wanted, &decoded, limit).await?;
    Ok(finish_output_body(&real, bytes))
}

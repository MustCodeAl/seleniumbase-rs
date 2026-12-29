//! Core driver operations: `list`, `sync`, `update`, `uninstall`, `clean`, `path`,
//! `doctor`, `patch`, `launch`, and `clone`.

mod discovery;
mod doctor_launch;
mod manage;
mod relocate;
mod sync;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::{ResultExt as _, SeleniumBaseError};
use serde_json::{Value, json};

pub(crate) use doctor_launch::{DoctorMode, run_clone, run_doctor, run_launch, run_patch};
pub(crate) use manage::{run_clean, run_path, run_uninstall};
pub(crate) use relocate::{DownloadDirOrigin, mirror_driver_to_global_cache};
pub(crate) use sync::{run_list, run_sync, run_update};

/// Channel/version metadata persisted as `.sbrs-driver-meta.json` inside driver folders.
#[derive(Clone, Debug)]
pub(crate) struct DriverMeta {
    pub(crate) driver: String,
    pub(crate) version: String,
    pub(crate) channel: String,
    pub(crate) browser: Option<String>,
}

pub(crate) fn write_driver_meta(
    entry_dir: &Path,
    meta: &DriverMeta,
) -> Result<(), SeleniumBaseError> {
    let path = entry_dir.join(".sbrs-driver-meta.json");
    let mut obj = serde_json::Map::new();
    obj.insert("driver".to_owned(), json!(meta.driver));
    obj.insert("version".to_owned(), json!(meta.version));
    obj.insert("channel".to_owned(), json!(meta.channel));
    if let Some(browser) = &meta.browser {
        obj.insert("browser".to_owned(), json!(browser));
    }
    let data = serde_json::to_vec_pretty(&Value::Object(obj)).sb_context("serialize meta")?;
    fs::write(&path, data).sb_context(format!("write {}", path.display()))
}

fn parse_driver_meta_bytes(path: &Path, bytes: &[u8]) -> Option<DriverMeta> {
    let val: Value = match serde_json::from_slice(bytes) {
        Ok(val) => val,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to parse driver metadata");
            return None;
        }
    };
    Some(DriverMeta {
        driver: val.get("driver")?.as_str()?.to_owned(),
        version: val.get("version")?.as_str()?.to_owned(),
        channel: val.get("channel")?.as_str()?.to_owned(),
        browser: val
            .get("browser")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub(crate) fn read_driver_meta(entry_dir: &Path) -> Option<DriverMeta> {
    let path = entry_dir.join(".sbrs-driver-meta.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to read driver metadata");
            return None;
        }
    };
    parse_driver_meta_bytes(&path, &bytes)
}

pub(super) async fn read_driver_meta_async(entry_dir: &Path) -> Option<DriverMeta> {
    let path = entry_dir.join(".sbrs-driver-meta.json");
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to read driver metadata");
            return None;
        }
    };
    parse_driver_meta_bytes(&path, &bytes)
}

/// Normalizes a driver name alias (`firefoxdriver`, `uc`, `edge`, etc.) to its canonical stem.
pub(crate) fn normalize_driver_stem(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chrome" | "chromedriver" => Ok("chromedriver"),
        "uc" | "uc_driver" | "uc-driver" => Ok("uc_driver"),
        "edge" | "edgedriver" | "msedgedriver" => Ok("msedgedriver"),
        "firefox" | "gecko" | "geckodriver" | "firefoxdriver" => Ok("geckodriver"),
        other => Err(format!(
            "unknown driver `{other}`; expected chromedriver, uc_driver, msedgedriver (edgedriver), or geckodriver"
        )),
    }
}

pub(super) fn driver_name_from_stem(stem: &str) -> Option<sb_install::DriverName> {
    match stem {
        "chromedriver" => Some(sb_install::DriverName::Chromedriver),
        "uc_driver" => Some(sb_install::DriverName::UcDriver),
        "msedgedriver" => Some(sb_install::DriverName::Msedgedriver),
        "geckodriver" => Some(sb_install::DriverName::Geckodriver),
        _ => None,
    }
}

/// Checks an already-loaded `Metadata` value without touching the filesystem.
pub(crate) fn metadata_is_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

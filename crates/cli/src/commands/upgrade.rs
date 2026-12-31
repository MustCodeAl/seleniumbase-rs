//! Self-updater for `sbrs upgrade` (alias `sbrs update`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use seleniumbase_rs::{ResultExt as _, SeleniumBaseError};
use serde_json::{Value, json};

use crate::self_upgrade::{InstallMethod, detect_method};

const DEFAULT_API_BASE: &str = "https://api.github.com/repos/MustCodeAl/seleniumbase-rs/releases";
const REPO_URL: &str = "https://github.com/MustCodeAl/seleniumbase-rs";

/// Options for `sbrs upgrade` / `sbrs update`.
#[derive(Clone, Debug)]
pub struct SelfUpgradeOptions {
    pub check: bool,
    pub dry_run: bool,
    pub version: Option<String>,
    pub method: Option<InstallMethod>,
    pub force: bool,
    pub json: bool,
    pub api_base: String,
}

impl Default for SelfUpgradeOptions {
    fn default() -> Self {
        let api_base = std::env::var("SB_UPGRADE_API_BASE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_BASE.to_owned());
        Self {
            check: false,
            dry_run: false,
            version: None,
            method: None,
            force: false,
            json: false,
            api_base,
        }
    }
}

/// Computes the lowercase hex SHA-256 digest of `data` (FIPS 180-4).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).saturating_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w[..16].iter_mut().enumerate() {
            let off = i * 4;
            *word =
                u32::from_be_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

/// Extracts the expected SHA-256 hex digest for `asset_name` from a `SHA256SUMS` file.
pub fn parse_sha256_sums(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let file = parts.next()?.trim().trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && (file == asset_name || file.ends_with(&format!("/{asset_name}")))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn target_triple() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        "unknown-target"
    }
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches('v');
    let core = clean.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('v') {
        trimmed.to_owned()
    } else {
        format!("v{trimmed}")
    }
}

fn package_manager_command(
    method: InstallMethod,
    version: Option<&str>,
) -> Option<(String, Vec<String>)> {
    match method {
        InstallMethod::Homebrew => Some((
            "brew".to_owned(),
            vec!["upgrade".to_owned(), "mustcodeal/tap/sbrs".to_owned()],
        )),
        InstallMethod::Mise => {
            if let Some(ver) = version {
                Some((
                    "mise".to_owned(),
                    vec![
                        "use".to_owned(),
                        "-g".to_owned(),
                        format!("sbrs@{}", ver.trim_start_matches('v')),
                    ],
                ))
            } else {
                Some((
                    "mise".to_owned(),
                    vec!["upgrade".to_owned(), "sbrs".to_owned()],
                ))
            }
        }
        InstallMethod::Binstall => {
            let mut args = vec![
                "binstall".to_owned(),
                "--no-confirm".to_owned(),
                "seleniumbase-rs-cli".to_owned(),
            ];
            if let Some(ver) = version {
                args.push("--version".to_owned());
                args.push(ver.trim_start_matches('v').to_owned());
            }
            Some(("cargo".to_owned(), args))
        }
        InstallMethod::Cargo => {
            let mut args = vec![
                "install".to_owned(),
                "--git".to_owned(),
                REPO_URL.to_owned(),
            ];
            if let Some(ver) = version {
                args.push("--tag".to_owned());
                args.push(normalize_tag(ver));
            }
            args.push("seleniumbase-rs-cli".to_owned());
            args.push("--locked".to_owned());
            Some(("cargo".to_owned(), args))
        }
        InstallMethod::Archive => None,
    }
}

fn method_str(method: InstallMethod) -> &'static str {
    match method {
        InstallMethod::Homebrew => "homebrew",
        InstallMethod::Mise => "mise",
        InstallMethod::Binstall => "binstall",
        InstallMethod::Cargo => "cargo",
        InstallMethod::Archive => "archive",
    }
}

struct UpgradeReport<'a> {
    method: &'a str,
    current_version: &'a str,
    target_version: Option<&'a str>,
    command: Option<String>,
    replaced: Option<&'a [String]>,
    status: &'a str,
}

fn emit_report(report: &UpgradeReport<'_>, json_mode: bool, out: &mut dyn Write) {
    if json_mode {
        let mut obj = serde_json::Map::new();
        obj.insert("method".to_owned(), json!(report.method));
        obj.insert("current_version".to_owned(), json!(report.current_version));
        if let Some(target) = report.target_version {
            obj.insert("target_version".to_owned(), json!(target));
        }
        if let Some(cmd) = &report.command {
            obj.insert("command".to_owned(), json!(cmd));
        }
        if let Some(replaced) = report.replaced {
            obj.insert("replaced".to_owned(), json!(replaced));
        }
        obj.insert("status".to_owned(), json!(report.status));
        if let Ok(line) = serde_json::to_string_pretty(&Value::Object(obj)) {
            let _ = writeln!(out, "{line}");
        }
        return;
    }
    let _ = writeln!(out, "sbrs {} ({})", report.current_version, report.method);
    if let Some(target) = report.target_version {
        let _ = writeln!(out, "target version: {target}");
    }
    if let Some(cmd) = &report.command {
        let _ = writeln!(out, "command: {cmd}");
    }
    if let Some(replaced) = report.replaced {
        for bin in replaced {
            let _ = writeln!(out, "updated: {bin}");
        }
    }
    let _ = writeln!(out, "status: {}", report.status);
}

fn probe_system(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs `sbrs upgrade` / `sbrs update` and returns the process exit code.
pub async fn run_self_upgrade(
    opts: &SelfUpgradeOptions,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => {
            let _ = writeln!(err, "sbrs upgrade: cannot determine executable path: {e}");
            return 1;
        }
    };
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".cargo")))
        .unwrap_or_else(|| PathBuf::from(".cargo"));
    let path_env = std::env::var_os("PATH");
    let method = match opts.method {
        Some(method) => method,
        None => {
            let exe_owned = exe.clone();
            let cargo_home_owned = cargo_home.clone();
            let path_env_owned = path_env.clone();
            match tokio::task::spawn_blocking(move || {
                detect_method(
                    &exe_owned,
                    &cargo_home_owned,
                    path_env_owned.as_deref(),
                    &probe_system,
                )
            })
            .await
            {
                Ok(method) => method,
                Err(error) => {
                    tracing::debug!(%error, "install-method detection task failed");
                    InstallMethod::Archive
                }
            }
        }
    };

    if let Some((prog, args)) = package_manager_command(method, opts.version.as_deref()) {
        return run_pm_upgrade(opts, method, &prog, &args, out, err).await;
    }
    run_archive_upgrade(opts, &exe, out, err).await
}

async fn run_pm_upgrade(
    opts: &SelfUpgradeOptions,
    method: InstallMethod,
    prog: &str,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let cmd_str = format!("{prog} {}", args.join(" "));
    let current = env!("CARGO_PKG_VERSION");
    if opts.check || opts.dry_run {
        let status = if opts.check { "check-only" } else { "dry-run" };
        emit_report(
            &UpgradeReport {
                method: method_str(method),
                current_version: current,
                target_version: opts.version.as_deref(),
                command: Some(cmd_str),
                replaced: None,
                status,
            },
            opts.json,
            out,
        );
        return 0;
    }
    let status = match tokio::process::Command::new(prog).args(args).status().await {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(err, "sbrs upgrade: failed to start `{cmd_str}`: {e}");
            return 1;
        }
    };
    if !status.success() {
        let _ = writeln!(
            err,
            "sbrs upgrade: `{cmd_str}` exited with status {}",
            status.code().unwrap_or(1)
        );
        return status.code().unwrap_or(1);
    }
    emit_report(
        &UpgradeReport {
            method: method_str(method),
            current_version: current,
            target_version: opts.version.as_deref(),
            command: Some(cmd_str),
            replaced: None,
            status: "upgraded",
        },
        opts.json,
        out,
    );
    0
}

struct ReleaseInfo {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

fn parse_release_info(val: &Value) -> Result<ReleaseInfo, String> {
    let tag_name = val
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or("missing tag_name")?
        .to_owned();
    let assets_arr = val
        .get("assets")
        .and_then(Value::as_array)
        .ok_or("missing assets array")?;
    let mut assets = Vec::with_capacity(assets_arr.len());
    for item in assets_arr {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = item.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        assets.push(ReleaseAsset {
            name: name.to_owned(),
            browser_download_url: url.to_owned(),
        });
    }
    Ok(ReleaseInfo { tag_name, assets })
}

#[derive(Debug)]
enum UpgradeFetchError {
    FetchRelease {
        url: String,
        source: reqwest::Error,
    },
    ReleaseStatus {
        url: String,
        status: reqwest::StatusCode,
    },
    ReleaseJson(reqwest::Error),
    ReleaseMetadata(String),
    DownloadSums(reqwest::Error),
    SumsStatus(reqwest::StatusCode),
    ReadSums(reqwest::Error),
    MissingChecksum {
        archive: String,
        sums: String,
    },
    DownloadArchive(reqwest::Error),
    ArchiveStatus(reqwest::StatusCode),
    ReadArchive(reqwest::Error),
    ChecksumMismatch {
        archive: String,
        expected: String,
        actual: String,
    },
}

impl std::fmt::Display for UpgradeFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FetchRelease { url, source } => write!(f, "failed to fetch {url}: {source}"),
            Self::ReleaseStatus { url, status } => {
                write!(f, "release lookup {url} returned HTTP {status}")
            }
            Self::ReleaseJson(err) => write!(f, "invalid release metadata JSON: {err}"),
            Self::ReleaseMetadata(msg) => write!(f, "invalid release metadata: {msg}"),
            Self::DownloadSums(err) => write!(f, "failed to download SHA256SUMS: {err}"),
            Self::SumsStatus(status) => {
                write!(f, "SHA256SUMS download returned HTTP {status}")
            }
            Self::ReadSums(err) => write!(f, "failed to read SHA256SUMS: {err}"),
            Self::MissingChecksum { archive, sums } => {
                write!(f, "no SHA-256 entry for {archive} in {sums}")
            }
            Self::DownloadArchive(err) => write!(f, "failed to download archive: {err}"),
            Self::ArchiveStatus(status) => write!(f, "archive download returned HTTP {status}"),
            Self::ReadArchive(err) => write!(f, "failed to read archive bytes: {err}"),
            Self::ChecksumMismatch {
                archive,
                expected,
                actual,
            } => write!(
                f,
                "SHA-256 checksum mismatch for {archive} (expected {expected}, got {actual})"
            ),
        }
    }
}

impl std::error::Error for UpgradeFetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FetchRelease { source, .. }
            | Self::ReleaseJson(source)
            | Self::DownloadSums(source)
            | Self::ReadSums(source)
            | Self::DownloadArchive(source)
            | Self::ReadArchive(source) => Some(source),
            Self::ReleaseStatus { .. }
            | Self::ReleaseMetadata(_)
            | Self::SumsStatus(_)
            | Self::MissingChecksum { .. }
            | Self::ArchiveStatus(_)
            | Self::ChecksumMismatch { .. } => None,
        }
    }
}

async fn fetch_release_info(
    client: &reqwest::Client,
    opts: &SelfUpgradeOptions,
) -> Result<ReleaseInfo, UpgradeFetchError> {
    let base = opts.api_base.trim_end_matches('/');
    let url = match &opts.version {
        Some(tag) => format!("{base}/tags/{}", normalize_tag(tag)),
        None => format!("{base}/latest"),
    };
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|source| UpgradeFetchError::FetchRelease {
            url: url.clone(),
            source,
        })?;
    if !resp.status().is_success() {
        return Err(UpgradeFetchError::ReleaseStatus {
            url,
            status: resp.status(),
        });
    }
    let val = resp
        .json::<Value>()
        .await
        .map_err(UpgradeFetchError::ReleaseJson)?;
    parse_release_info(&val).map_err(UpgradeFetchError::ReleaseMetadata)
}

async fn download_verified_archive(
    client: &reqwest::Client,
    archive_asset: &ReleaseAsset,
    sums_asset: &ReleaseAsset,
) -> Result<Vec<u8>, UpgradeFetchError> {
    let sums_resp = client
        .get(&sums_asset.browser_download_url)
        .send()
        .await
        .map_err(UpgradeFetchError::DownloadSums)?;
    if !sums_resp.status().is_success() {
        return Err(UpgradeFetchError::SumsStatus(sums_resp.status()));
    }
    let sums_text = sums_resp
        .text()
        .await
        .map_err(UpgradeFetchError::ReadSums)?;
    let expected_hash = parse_sha256_sums(&sums_text, &archive_asset.name).ok_or_else(|| {
        UpgradeFetchError::MissingChecksum {
            archive: archive_asset.name.clone(),
            sums: sums_asset.name.clone(),
        }
    })?;

    let archive_resp = client
        .get(&archive_asset.browser_download_url)
        .send()
        .await
        .map_err(UpgradeFetchError::DownloadArchive)?;
    if !archive_resp.status().is_success() {
        return Err(UpgradeFetchError::ArchiveStatus(archive_resp.status()));
    }
    let archive_bytes = archive_resp
        .bytes()
        .await
        .map_err(UpgradeFetchError::ReadArchive)?;
    let actual_hash = sha256_hex(&archive_bytes);
    if actual_hash != expected_hash {
        return Err(UpgradeFetchError::ChecksumMismatch {
            archive: archive_asset.name.clone(),
            expected: expected_hash,
            actual: actual_hash,
        });
    }
    Ok(archive_bytes.to_vec())
}

async fn run_archive_upgrade(
    opts: &SelfUpgradeOptions,
    exe: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let current = env!("CARGO_PKG_VERSION");
    seleniumbase_rs::install_tls_provider();
    let client = match reqwest::Client::builder()
        .user_agent(format!("sbrs/{current}"))
        .timeout(std::time::Duration::from_secs(60))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "sbrs upgrade: failed to build HTTP client: {e}");
            return 1;
        }
    };
    let release = match fetch_release_info(&client, opts).await {
        Ok(info) => info,
        Err(msg) => {
            let _ = writeln!(err, "sbrs upgrade: {msg}");
            return 1;
        }
    };

    let target_ver = release.tag_name.trim_start_matches('v');
    if !opts.force
        && opts.version.is_none()
        && let (Some(cur_sv), Some(tgt_sv)) = (parse_semver(current), parse_semver(target_ver))
        && tgt_sv <= cur_sv
    {
        emit_report(
            &UpgradeReport {
                method: method_str(InstallMethod::Archive),
                current_version: current,
                target_version: Some(&release.tag_name),
                command: None,
                replaced: None,
                status: "up-to-date",
            },
            opts.json,
            out,
        );
        return 0;
    }

    if opts.check {
        emit_report(
            &UpgradeReport {
                method: method_str(InstallMethod::Archive),
                current_version: current,
                target_version: Some(&release.tag_name),
                command: None,
                replaced: None,
                status: "update-available",
            },
            opts.json,
            out,
        );
        return 0;
    }

    let triple = target_triple();
    let Some(archive_asset) = select_archive_asset(&release.assets, triple) else {
        let _ = writeln!(
            err,
            "sbrs upgrade: no release archive found for target `{triple}` in {}",
            release.tag_name
        );
        return 1;
    };
    let Some(sums_asset) = release
        .assets
        .iter()
        .find(|a| a.name.starts_with("SHA256SUMS"))
    else {
        let _ = writeln!(
            err,
            "sbrs upgrade: release {} has no SHA256SUMS asset",
            release.tag_name
        );
        return 1;
    };

    if opts.dry_run {
        emit_report(
            &UpgradeReport {
                method: method_str(InstallMethod::Archive),
                current_version: current,
                target_version: Some(&release.tag_name),
                command: Some(format!("download {}", archive_asset.browser_download_url)),
                replaced: None,
                status: "dry-run",
            },
            opts.json,
            out,
        );
        return 0;
    }

    let archive_bytes = match download_verified_archive(&client, archive_asset, sums_asset).await {
        Ok(bytes) => bytes,
        Err(msg) => {
            let _ = writeln!(err, "sbrs upgrade: {msg}");
            return 1;
        }
    };

    let archive_name = archive_asset.name.clone();
    let exe_owned = exe.to_path_buf();
    let replaced = match tokio::task::spawn_blocking(move || {
        install_from_archive(&archive_bytes, &archive_name, &exe_owned)
    })
    .await
    {
        Ok(Ok(list)) => list,
        Ok(Err(error)) => {
            let _ = writeln!(err, "sbrs upgrade: {error}");
            return 1;
        }
        Err(error) => {
            let _ = writeln!(err, "sbrs upgrade: install task failed: {error}");
            return 1;
        }
    };

    emit_report(
        &UpgradeReport {
            method: method_str(InstallMethod::Archive),
            current_version: current,
            target_version: Some(&release.tag_name),
            command: None,
            replaced: Some(&replaced),
            status: "upgraded",
        },
        opts.json,
        out,
    );
    0
}

fn select_archive_asset<'a>(assets: &'a [ReleaseAsset], triple: &str) -> Option<&'a ReleaseAsset> {
    let ext = if cfg!(windows) { ".zip" } else { ".tar.gz" };
    assets
        .iter()
        .find(|a| a.name.contains(triple) && a.name.ends_with(ext))
        .or_else(|| {
            assets.iter().find(|a| {
                a.name.contains(triple)
                    && (a.name.ends_with(".tar.gz")
                        || a.name.ends_with(".tgz")
                        || a.name.ends_with(".zip"))
            })
        })
}

fn install_from_archive(
    archive_bytes: &[u8],
    asset_name: &str,
    exe: &Path,
) -> Result<Vec<String>, SeleniumBaseError> {
    let temp = tempfile::tempdir().sb_context("failed to create temp dir")?;
    let archive_path = temp.path().join(asset_name);
    fs::write(&archive_path, archive_bytes).sb_context("failed to write temp archive")?;
    let extract_dir = temp.path().join("extracted");
    fs::create_dir_all(&extract_dir).sb_context("failed to create extract dir")?;

    let status = if asset_name.ends_with(".zip") {
        if cfg!(windows) {
            Command::new("tar")
                .args(["-xf"])
                .arg(&archive_path)
                .arg("-C")
                .arg(&extract_dir)
                .status()
        } else {
            Command::new("unzip")
                .arg("-q")
                .arg(&archive_path)
                .arg("-d")
                .arg(&extract_dir)
                .status()
        }
    } else {
        Command::new("tar")
            .args(["-xzf"])
            .arg(&archive_path)
            .arg("-C")
            .arg(&extract_dir)
            .status()
    }
    .sb_context("failed to extract archive")?;

    if !status.success() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "archive extraction failed with status {}",
            status.code().unwrap_or(1)
        )));
    }

    let mut replaced = Vec::new();
    let suffix = std::env::consts::EXE_SUFFIX;
    let main_name = format!("sbrs{suffix}");
    let extracted_main = find_binary(&extract_dir, &main_name).ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!("archive did not contain `{main_name}`"))
    })?;
    atomic_replace_binary(&extracted_main, exe)?;
    replaced.push(exe.display().to_string());

    if let Some(parent) = exe.parent() {
        for sibling in ["sbrs-mcp", "sbrs-dev"] {
            let bin_name = format!("{sibling}{suffix}");
            let target_sibling = parent.join(&bin_name);
            if target_sibling.exists()
                && let Some(extracted_sib) = find_binary(&extract_dir, &bin_name)
            {
                atomic_replace_binary(&extracted_sib, &target_sibling)?;
                replaced.push(target_sibling.display().to_string());
            }
        }
    }
    Ok(replaced)
}

fn find_binary(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::debug!(dir = %dir.display(), %error, "failed to read extracted archive directory");
            return None;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && let Some(found) = find_binary(&path, name)
        {
            return Some(found);
        }
    }
    None
}

fn atomic_replace_binary(src: &Path, dest: &Path) -> Result<(), SeleniumBaseError> {
    let parent = dest.parent().ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!(
            "destination `{}` has no parent directory",
            dest.display()
        ))
    })?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).sb_context(format!(
        "failed to create staging file in {}",
        parent.display()
    ))?;
    let bytes = fs::read(src).sb_context(format!("failed to read {}", src.display()))?;
    tmp.write_all(&bytes)
        .sb_context("failed to write staging file")?;
    tmp.flush().sb_context("failed to flush staging file")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut perms = fs::metadata(tmp.path())
            .sb_context("failed to stat staging file")?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(tmp.path(), perms).sb_context("failed to chmod staging file")?;
    }
    tmp.persist(dest)
        .sb_context(format!("failed to replace {}", dest.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parse_sha256_sums_matches_exact_asset_name() {
        let sums = "\
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  seleniumbase-rs-v0.9.0-aarch64-apple-darwin.tar.gz\n\
0000000000000000000000000000000000000000000000000000000000000000 *other.tar.gz\n";
        assert_eq!(
            parse_sha256_sums(sums, "seleniumbase-rs-v0.9.0-aarch64-apple-darwin.tar.gz")
                .as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(parse_sha256_sums(sums, "missing.tar.gz"), None);
    }
}

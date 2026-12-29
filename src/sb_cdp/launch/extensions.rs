//! `.zip` and `.crx` browser extension archive unpacking for Pure CDP launches.

use std::path::{Path, PathBuf};

use crate::error::SeleniumBaseError;

/// Strips a CRX2 or CRX3 header (`Cr24` magic) to expose the embedded ZIP payload.
pub(super) fn crx_zip_payload(bytes: &[u8]) -> Result<&[u8], SeleniumBaseError> {
    if !bytes.starts_with(b"Cr24") {
        return Ok(bytes);
    }
    let version_bytes: [u8; 4] = bytes
        .get(4..8)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX header"))?;
    let offset = match u32::from_le_bytes(version_bytes) {
        2 => {
            let pk_bytes: [u8; 4] = bytes
                .get(8..12)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX2 header"))?;
            let sig_bytes: [u8; 4] = bytes
                .get(12..16)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX2 header"))?;
            let pk_len = usize::try_from(u32::from_le_bytes(pk_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "CRX2 public key length overflow: {error:#}"
                ))
                .with_source(error)
            })?;
            let sig_len = usize::try_from(u32::from_le_bytes(sig_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "CRX2 signature length overflow: {error:#}"
                ))
                .with_source(error)
            })?;
            16usize
                .checked_add(pk_len)
                .and_then(|n| n.checked_add(sig_len))
                .ok_or_else(|| SeleniumBaseError::invalid_config("CRX2 header length overflow"))?
        }
        3 => {
            let hdr_bytes: [u8; 4] = bytes
                .get(8..12)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX3 header"))?;
            let hdr_len = usize::try_from(u32::from_le_bytes(hdr_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!("CRX3 header length overflow: {error:#}"))
                    .with_source(error)
            })?;
            12usize
                .checked_add(hdr_len)
                .ok_or_else(|| SeleniumBaseError::invalid_config("CRX3 header length overflow"))?
        }
        version => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "unsupported CRX format version {version}"
            )));
        }
    };
    bytes
        .get(offset..)
        .ok_or_else(|| SeleniumBaseError::invalid_config("CRX header extends past end of file"))
}

fn sanitize_ext_stem(path: &Path) -> String {
    let raw = path.file_stem().and_then(|s| s.to_str()).unwrap_or("ext");
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "ext".to_owned()
    } else {
        clean
    }
}

/// Computes a deterministic 64-bit FNV-1a hex digest for extension archive change detection.
fn archive_hash_hex(bytes: &[u8]) -> String {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:016x}")
}

/// Unpacks `.zip`/`.crx` extension archives into `profile_dir/sb-extensions/`,
/// reusing an existing extraction only when its content digest matches.
pub(super) fn unpack_extension_archives(
    archives: &[crate::base::options::ExtensionArchive],
    profile_dir: &Path,
) -> Result<Vec<PathBuf>, SeleniumBaseError> {
    if archives.is_empty() {
        return Ok(Vec::new());
    }
    let root = profile_dir.join("sb-extensions");
    let mut dirs = Vec::with_capacity(archives.len());
    for (index, archive) in archives.iter().enumerate() {
        let dest = root.join(format!("{index}-{}", sanitize_ext_stem(archive.path())));
        let bytes = std::fs::read(archive.path()).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "cannot read extension archive {}: {error:#}",
                archive.path().display()
            ))
            .with_source(error)
        })?;
        let digest = archive_hash_hex(&bytes);
        let stamp_path = dest.join(".sb-archive-hash");
        let up_to_date = dest.join("manifest.json").is_file()
            && match std::fs::read_to_string(&stamp_path) {
                Ok(existing) => existing == digest,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => {
                    tracing::debug!(
                        path = %stamp_path.display(),
                        %error,
                        "failed to read extension archive digest stamp; re-extracting"
                    );
                    false
                }
            };
        if !up_to_date {
            if dest.exists()
                && let Err(error) = std::fs::remove_dir_all(&dest)
            {
                tracing::debug!(
                    path = %dest.display(),
                    %error,
                    "failed to remove stale unpacked extension directory before re-extracting"
                );
            }
            let payload = crx_zip_payload(&bytes)?;
            crate::base::extensions::extract_extension(payload, &dest)?;
            if let Err(error) = std::fs::write(&stamp_path, digest.as_bytes()) {
                tracing::debug!(
                    path = %stamp_path.display(),
                    %error,
                    "failed to persist extension archive digest stamp"
                );
            }
        }
        dirs.push(dest);
    }
    Ok(dirs)
}

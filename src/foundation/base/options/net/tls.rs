//! Scoped TLS CA trust, pure-Rust X.509 SPKI SHA-256 pinning, and intercepting proxy presets.
//!
//! Enables local security proxies (Burp Suite, OWASP ZAP, mitmproxy, Charles, Proxyman)
//! without disabling CORS or the Same-Origin Policy (`--disable-web-security`).
//! Chromium-family browsers accept `--ignore-certificate-errors-spki-list=<pins>` to trust
//! only a specific CA's SubjectPublicKeyInfo (SPKI) SHA-256 pin, or standalone
//! `--ignore-certificate-errors` when [`TlsSettings::accept_insecure_certs`] is enabled.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};

use super::{ProxyBypassList, ProxySettings};
use crate::error::{ErrorKind, SeleniumBaseError};

/// Maximum certificate file size read when extracting SPKI pins (1 MiB).
const MAX_CERT_FILE_BYTES: u64 = 1024 * 1024;

/// Expected byte length of a SHA-256 digest.
const SHA256_BYTES: usize = 32;

/// Chromium `--proxy-bypass-list` token that routes loopback traffic through the proxy.
pub const LOOPBACK_BYPASS_OVERRIDE: &str = "<-loopback>";

const PEM_CERT_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const PEM_CERT_END: &str = "-----END CERTIFICATE-----";

const ASN1_TAG_INTEGER: u8 = 0x02;
const ASN1_TAG_BIT_STRING: u8 = 0x03;
const ASN1_TAG_SEQUENCE: u8 = 0x30;
const ASN1_TAG_EXPLICIT_VERSION: u8 = 0xA0;

/// Built-in local intercepting proxy presets for security testing and traffic inspection.
///
/// Each preset configures its tool's default local listener address and Chromium's
/// `<-loopback>` bypass override so requests to `127.0.0.1` and `localhost` are proxied.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::ProxyPreset;
///
/// assert_eq!(ProxyPreset::Burp.default_server(), "http://127.0.0.1:8080");
/// assert_eq!(ProxyPreset::Charles.default_server(), "http://127.0.0.1:8888");
/// assert_eq!(ProxyPreset::Proxyman.default_server(), "http://127.0.0.1:9090");
/// assert_eq!(ProxyPreset::Zap.bypass_list_override(), "<-loopback>");
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ProxyPreset {
    /// PortSwigger Burp Suite (`http://127.0.0.1:8080`).
    Burp,
    /// OWASP ZAP (`http://127.0.0.1:8080`).
    Zap,
    /// mitmproxy / mitmdump / mitmweb (`http://127.0.0.1:8080`).
    Mitmproxy,
    /// Charles Proxy (`http://127.0.0.1:8888`).
    Charles,
    /// Proxyman (`http://127.0.0.1:9090`).
    Proxyman,
}

impl ProxyPreset {
    /// Canonical lowercase CLI and settings identifier for this preset.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Burp => "burp",
            Self::Zap => "zap",
            Self::Mitmproxy => "mitmproxy",
            Self::Charles => "charles",
            Self::Proxyman => "proxyman",
        }
    }

    /// Default proxy server URL listened on by this tool.
    #[must_use]
    pub const fn default_server(self) -> &'static str {
        match self {
            Self::Burp | Self::Zap | Self::Mitmproxy => "http://127.0.0.1:8080",
            Self::Charles => "http://127.0.0.1:8888",
            Self::Proxyman => "http://127.0.0.1:9090",
        }
    }

    /// Chromium `--proxy-bypass-list` override ensuring loopback targets are intercepted.
    #[must_use]
    pub const fn bypass_list_override(self) -> &'static str {
        LOOPBACK_BYPASS_OVERRIDE
    }

    /// Returns a [`ProxyBypassList`] containing `<-loopback>`.
    #[must_use]
    pub fn proxy_bypass_list(self) -> ProxyBypassList {
        ProxyBypassList::from_loopback_override()
    }

    /// Returns [`ProxySettings`] preconfigured with this preset's server and loopback override.
    #[must_use]
    pub fn proxy_settings(self) -> ProxySettings {
        ProxySettings {
            server: Some(self.default_server().to_owned()),
            pac_url: None,
            bypass_list: self.proxy_bypass_list(),
            preset: Some(self),
        }
    }
}

impl fmt::Display for ProxyPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProxyPreset {
    type Err = SeleniumBaseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim().to_ascii_lowercase().as_str() {
            "burp" => Ok(Self::Burp),
            "zap" => Ok(Self::Zap),
            "mitmproxy" => Ok(Self::Mitmproxy),
            "charles" => Ok(Self::Charles),
            "proxyman" => Ok(Self::Proxyman),
            other => Err(SeleniumBaseError::parse(
                other,
                "a proxy preset: burp, zap, mitmproxy, charles, or proxyman",
            )),
        }
    }
}

/// Scoped TLS certificate trust settings shared by WebDriver and Pure CDP engines.
///
/// Prefer [`ca_cert`](Self::ca_cert) or [`trusted_ca_spkis`](Self::trusted_ca_spkis) over
/// [`accept_insecure_certs`](Self::accept_insecure_certs) whenever the intercepting proxy's
/// CA certificate is available: Chromium's `--ignore-certificate-errors-spki-list` pins trust
/// strictly to the provided CA key while preserving CORS and Same-Origin Policy enforcement.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct TlsSettings {
    /// Path to a PEM- or DER-encoded CA certificate whose SPKI SHA-256 pin is trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<PathBuf>,
    /// Explicit Base64-encoded SHA-256 SubjectPublicKeyInfo (SPKI) pins to trust.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trusted_ca_spkis: Vec<String>,
    /// Accept untrusted TLS certificates without disabling CORS or Same-Origin Policy.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub accept_insecure_certs: bool,
}

impl TlsSettings {
    /// Creates default strict TLS settings (no custom CA pins, certificate validation on).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when no custom CA certificate, SPKI pin, or insecure override is set.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.ca_cert.is_none() && self.trusted_ca_spkis.is_empty() && !self.accept_insecure_certs
    }

    /// Sets a PEM- or DER-encoded CA certificate file to trust via its SPKI SHA-256 pin.
    #[must_use]
    pub fn with_ca_cert(mut self, path: impl Into<PathBuf>) -> Self {
        self.ca_cert = Some(path.into());
        self
    }

    /// Appends one Base64-encoded SHA-256 SPKI pin to trust.
    #[must_use]
    pub fn with_trusted_ca_spki(mut self, pin: impl Into<String>) -> Self {
        self.trusted_ca_spkis.push(pin.into());
        self
    }

    /// Appends multiple Base64-encoded SHA-256 SPKI pins to trust.
    #[must_use]
    pub fn with_trusted_ca_spkis(
        mut self,
        pins: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.trusted_ca_spkis
            .extend(pins.into_iter().map(Into::into));
        self
    }

    /// Enables standalone certificate error bypass without disabling web security (CORS/SOP).
    #[must_use]
    pub fn allow_insecure_certs(mut self) -> Self {
        self.accept_insecure_certs = true;
        self
    }

    /// Restores strict certificate validation (disables [`accept_insecure_certs`](Self::accept_insecure_certs)).
    #[must_use]
    pub fn require_valid_certs(mut self) -> Self {
        self.accept_insecure_certs = false;
        self
    }

    /// Whether WebDriver capabilities should request `acceptInsecureCerts: true`.
    #[must_use]
    pub fn accepts_insecure_certs_capability(&self) -> bool {
        self.accept_insecure_certs || self.ca_cert.is_some()
    }

    /// Validates explicit SPKI pins and extracts pins from [`ca_cert`](Self::ca_cert),
    /// deduplicating in stable order.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if any explicit SPKI pin is malformed or if
    /// [`ca_cert`](Self::ca_cert) cannot be read or parsed as a PEM/DER X.509 certificate.
    pub fn resolve_spki_pins(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let mut pins = Vec::new();
        for raw in &self.trusted_ca_spkis {
            let pin = validate_spki_pin(raw)?;
            if !pins.contains(&pin) {
                pins.push(pin);
            }
        }
        if let Some(path) = &self.ca_cert {
            for pin in spki_pins_from_file(path)? {
                if !pins.contains(&pin) {
                    pins.push(pin);
                }
            }
        }
        Ok(pins)
    }

    /// Builds Chromium's `--ignore-certificate-errors-spki-list=<pins>` argument when any CA
    /// certificate or explicit SPKI pin is configured.
    ///
    /// # Errors
    ///
    /// Propagates validation or certificate parsing errors from [`resolve_spki_pins`](Self::resolve_spki_pins).
    pub fn chromium_spki_arg(&self) -> Result<Option<String>, SeleniumBaseError> {
        let pins = self.resolve_spki_pins()?;
        Ok((!pins.is_empty()).then(|| format!("--ignore-certificate-errors-spki-list={}", pins.join(","))))
    }
}

/// Validates a Base64-encoded SHA-256 SPKI pin string (32 decoded bytes, no delimiters).
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `pin` contains whitespace or commas, is not
/// valid standard Base64, or does not decode to a 32-byte SHA-256 digest.
pub fn validate_spki_pin(pin: &str) -> Result<String, SeleniumBaseError> {
    let trimmed = pin.trim();
    if trimmed.is_empty()
        || trimmed.contains(',')
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(SeleniumBaseError::invalid_config(format!(
            "invalid SPKI SHA-256 pin {pin:?}: expected a single Base64-encoded 32-byte digest"
        )));
    }
    let decoded = STANDARD.decode(trimmed).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::InvalidConfig(format!(
                "invalid SPKI SHA-256 pin {trimmed:?}: invalid Base64 ({error})"
            )),
            error,
        )
    })?;
    if decoded.len() != SHA256_BYTES {
        return Err(SeleniumBaseError::invalid_config(format!(
            "invalid SPKI SHA-256 pin {trimmed:?}: expected {SHA256_BYTES} decoded bytes, got {}",
            decoded.len()
        )));
    }
    Ok(STANDARD.encode(decoded))
}

/// Computes the Base64-encoded SHA-256 SPKI pin of a DER-encoded X.509 certificate.
///
/// The returned value matches `openssl x509 -pubkey -noout | openssl pkey -pubin -outform der |
/// openssl dgst -sha256 -binary | openssl enc -base64` and is directly accepted by Chromium's
/// `--ignore-certificate-errors-spki-list` flag.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `der` is not a valid DER-encoded X.509 certificate
/// containing a `SubjectPublicKeyInfo` sequence.
pub fn spki_pin_from_der(der: &[u8]) -> Result<String, SeleniumBaseError> {
    let (cert, trailing) = expect_der_tag(der, ASN1_TAG_SEQUENCE, "X.509 Certificate")?;
    if !trailing.is_empty() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "invalid X.509 DER certificate: {} trailing byte(s) after outer SEQUENCE",
            trailing.len()
        )));
    }
    let (tbs, _) = expect_der_tag(cert.value, ASN1_TAG_SEQUENCE, "TBSCertificate")?;
    let mut cursor = tbs.value;

    // Optional explicit [0] version (present in X.509 v2/v3, omitted in v1).
    if cursor.first() == Some(&ASN1_TAG_EXPLICIT_VERSION) {
        let (_, rest) = read_der_tlv(cursor, "TBSCertificate.version")?;
        cursor = rest;
    }

    let (_, cursor) = expect_der_tag(cursor, ASN1_TAG_INTEGER, "TBSCertificate.serialNumber")?;
    let (_, cursor) = expect_der_tag(cursor, ASN1_TAG_SEQUENCE, "TBSCertificate.signature")?;
    let (_, cursor) = expect_der_tag(cursor, ASN1_TAG_SEQUENCE, "TBSCertificate.issuer")?;
    let (_, cursor) = expect_der_tag(cursor, ASN1_TAG_SEQUENCE, "TBSCertificate.validity")?;
    let (_, cursor) = expect_der_tag(cursor, ASN1_TAG_SEQUENCE, "TBSCertificate.subject")?;
    let (spki, _) = expect_der_tag(
        cursor,
        ASN1_TAG_SEQUENCE,
        "TBSCertificate.subjectPublicKeyInfo",
    )?;

    // Confirm SubjectPublicKeyInfo holds AlgorithmIdentifier (SEQUENCE) + subjectPublicKey (BIT STRING).
    let (_, spki_rest) = expect_der_tag(
        spki.value,
        ASN1_TAG_SEQUENCE,
        "SubjectPublicKeyInfo.algorithm",
    )?;
    let (_, spki_tail) = expect_der_tag(
        spki_rest,
        ASN1_TAG_BIT_STRING,
        "SubjectPublicKeyInfo.subjectPublicKey",
    )?;
    if !spki_tail.is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "invalid SubjectPublicKeyInfo: unexpected trailing bytes",
        ));
    }

    let hash = digest(&SHA256, spki.full);
    Ok(STANDARD.encode(hash.as_ref()))
}

/// Extracts Base64-encoded SHA-256 SPKI pins for every certificate in a PEM document.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if no `CERTIFICATE` PEM block is present, if a block
/// is unclosed or contains invalid Base64, or if any certificate DER payload is malformed.
pub fn spki_pins_from_pem(pem: &str) -> Result<Vec<String>, SeleniumBaseError> {
    let mut pins = Vec::new();
    let mut remaining = pem;
    while let Some(begin_idx) = remaining.find(PEM_CERT_BEGIN) {
        let after_begin = &remaining[begin_idx + PEM_CERT_BEGIN.len()..];
        let Some(end_idx) = after_begin.find(PEM_CERT_END) else {
            return Err(SeleniumBaseError::invalid_config(
                "unterminated PEM certificate block: missing `-----END CERTIFICATE-----`",
            ));
        };
        let b64_body: String = after_begin[..end_idx]
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace())
            .collect();
        let der = STANDARD.decode(&b64_body).map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::InvalidConfig(format!(
                    "invalid Base64 inside PEM certificate block: {error}"
                )),
                error,
            )
        })?;
        let pin = spki_pin_from_der(&der)?;
        if !pins.contains(&pin) {
            pins.push(pin);
        }
        remaining = &after_begin[end_idx + PEM_CERT_END.len()..];
    }
    if pins.is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "no PEM `-----BEGIN CERTIFICATE-----` block found",
        ));
    }
    Ok(pins)
}

/// Extracts SPKI SHA-256 pins from either a PEM bundle or a single raw DER X.509 certificate.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `bytes` is empty or cannot be parsed as PEM or DER.
pub fn spki_pins_from_bytes(bytes: &[u8]) -> Result<Vec<String>, SeleniumBaseError> {
    if bytes.is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "certificate payload is empty",
        ));
    }
    if let Ok(text) = std::str::from_utf8(bytes)
        && text.contains(PEM_CERT_BEGIN)
    {
        return spki_pins_from_pem(text);
    }
    Ok(vec![spki_pin_from_der(bytes)?])
}

/// Reads a PEM or DER X.509 certificate file from `path` and returns its SPKI SHA-256 pin(s).
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `path` cannot be read, exceeds 1 MiB, or does not
/// contain a valid PEM/DER X.509 certificate.
pub fn spki_pins_from_file(path: impl AsRef<Path>) -> Result<Vec<String>, SeleniumBaseError> {
    let path = path.as_ref();
    let meta = std::fs::metadata(path).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::InvalidConfig(format!(
                "cannot read CA certificate {}: {error}",
                path.display()
            )),
            error,
        )
    })?;
    if meta.len() > MAX_CERT_FILE_BYTES {
        return Err(SeleniumBaseError::invalid_config(format!(
            "CA certificate {} is too large ({} bytes; max {MAX_CERT_FILE_BYTES} bytes)",
            path.display(),
            meta.len()
        )));
    }
    let bytes = std::fs::read(path).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::InvalidConfig(format!(
                "cannot read CA certificate {}: {error}",
                path.display()
            )),
            error,
        )
    })?;
    spki_pins_from_bytes(&bytes).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::InvalidConfig(format!(
                "invalid CA certificate {}: {error}",
                path.display()
            )),
            error,
        )
    })
}

/// One parsed ASN.1 DER Tag-Length-Value slice.
struct DerElement<'a> {
    tag: u8,
    full: &'a [u8],
    value: &'a [u8],
}

fn expect_der_tag<'a>(
    input: &'a [u8],
    expected_tag: u8,
    field: &str,
) -> Result<(DerElement<'a>, &'a [u8]), SeleniumBaseError> {
    let (elem, rest) = read_der_tlv(input, field)?;
    if elem.tag != expected_tag {
        return Err(SeleniumBaseError::invalid_config(format!(
            "invalid X.509 DER at {field}: expected tag 0x{expected_tag:02x}, got 0x{:02x}",
            elem.tag
        )));
    }
    Ok((elem, rest))
}

fn read_der_tlv<'a>(
    input: &'a [u8],
    field: &str,
) -> Result<(DerElement<'a>, &'a [u8]), SeleniumBaseError> {
    let (&tag, after_tag) = input.split_first().ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!(
            "truncated X.509 DER at {field}: missing tag byte"
        ))
    })?;
    let (&first_len, after_first_len) = after_tag.split_first().ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!(
            "truncated X.509 DER at {field}: missing length byte"
        ))
    })?;
    let (header_len, value_len) = if first_len < 0x80 {
        (2_usize, usize::from(first_len))
    } else {
        let num_octets = usize::from(first_len & 0x7f);
        if num_octets == 0 {
            return Err(SeleniumBaseError::invalid_config(format!(
                "invalid X.509 DER at {field}: indefinite length encoding is not allowed"
            )));
        }
        if num_octets > 4 {
            return Err(SeleniumBaseError::invalid_config(format!(
                "invalid X.509 DER at {field}: length field exceeds 4 octets"
            )));
        }
        let len_bytes = after_first_len.get(..num_octets).ok_or_else(|| {
            SeleniumBaseError::invalid_config(format!(
                "truncated X.509 DER at {field}: incomplete multi-byte length"
            ))
        })?;
        if len_bytes.first() == Some(&0) {
            return Err(SeleniumBaseError::invalid_config(format!(
                "invalid X.509 DER at {field}: non-minimal leading zero in length"
            )));
        }
        let mut len = 0_usize;
        for &byte in len_bytes {
            len = (len << 8) | usize::from(byte);
        }
        if len < 0x80 {
            return Err(SeleniumBaseError::invalid_config(format!(
                "invalid X.509 DER at {field}: non-minimal long-form length {len}"
            )));
        }
        (2 + num_octets, len)
    };

    let total_len = header_len.checked_add(value_len).ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!("invalid X.509 DER at {field}: length overflow"))
    })?;
    let full = input.get(..total_len).ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!(
            "truncated X.509 DER at {field}: need {total_len} bytes, have {}",
            input.len()
        ))
    })?;
    let value = &full[header_len..total_len];
    let rest = &input[total_len..];
    Ok((DerElement { tag, full, value }, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Self-signed EC P-256 X.509 v3 certificate generated with `openssl req -x509`.
    const TEST_EC_CERT_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBeDCCAR6gAwIBAgIULdyAv3iIf3p1WKz8euDbqwL5OJwwCgYIKoZIzj0EAwIw
IjEgMB4GA1UEAwwXc2VsZW5pdW1iYXNlLXJzLXRlc3QtY2EwHhcNMjYxMjIzMjAx
ODUzWhcNMzYxMjIwMjAxODUzWjAiMSAwHgYDVQQDDBdzZWxlbml1bWJhc2UtcnMt
dGVzdC1jYTBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABIX6iwVIJLYsiReYrqk2
f+EYGeNiZJNKhu4DaVNagDBK491hJS1gZdeQLJNef3H8gsZ1to5Z8CBAGy25abpJ
cIyjMjAwMB0GA1UdDgQWBBRARiXlOcaORB+wcDnmFlDQiLlOeTAPBgNVHRMBAf8E
BTADAQH/MAoGCCqGSM49BAMCA0gAMEUCIQC5APEomgw395592DNzU6E/TwAo24ns
m6gMFkX/FFNr9wIgT/c16imwJBZ90rBRPHjhCu3w7W36lrikFphC141jft0=
-----END CERTIFICATE-----";

    /// Expected pin verified directly via:
    /// `openssl x509 -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64`
    const TEST_EC_CERT_SPKI_PIN: &str = "t2sJQ4rqUevn3Ir3aKFKIpIOa0RlORxdTyFlaUSVykU=";

    fn der_tlv(tag: u8, value: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if value.len() < 0x80 {
            out.push(u8::try_from(value.len()).expect("short DER length fits u8"));
        } else {
            let bytes = value.len().to_be_bytes();
            let first_nonzero = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len() - 1);
            let len_slice = &bytes[first_nonzero..];
            out.push(0x80 | u8::try_from(len_slice.len()).expect("len octet count fits u8"));
            out.extend_from_slice(len_slice);
        }
        out.extend_from_slice(value);
        out
    }

    #[test]
    fn pem_and_der_spki_pin_matches_openssl_digest() {
        let pins = spki_pins_from_pem(TEST_EC_CERT_PEM).expect("valid PEM cert");
        assert_eq!(pins, [TEST_EC_CERT_SPKI_PIN]);

        let b64: String = TEST_EC_CERT_PEM
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        let der = STANDARD.decode(b64).expect("valid base64");
        assert_eq!(spki_pin_from_der(&der).unwrap(), TEST_EC_CERT_SPKI_PIN);
        assert_eq!(
            spki_pins_from_bytes(&der).unwrap(),
            [TEST_EC_CERT_SPKI_PIN]
        );
        assert_eq!(
            spki_pins_from_bytes(TEST_EC_CERT_PEM.as_bytes()).unwrap(),
            [TEST_EC_CERT_SPKI_PIN]
        );
    }

    #[test]
    fn x509_v1_certificate_without_explicit_version_tag_parses() {
        let alg = der_tlv(ASN1_TAG_SEQUENCE, &[0x06, 0x03, 0x55, 0x04, 0x03]);
        let key = der_tlv(ASN1_TAG_BIT_STRING, &[0x00, 0xde, 0xad, 0xbe, 0xef]);
        let mut spki_body = Vec::new();
        spki_body.extend_from_slice(&alg);
        spki_body.extend_from_slice(&key);
        let spki = der_tlv(ASN1_TAG_SEQUENCE, &spki_body);

        let mut tbs_body = Vec::new();
        tbs_body.extend_from_slice(&der_tlv(ASN1_TAG_INTEGER, &[0x01]));
        tbs_body.extend_from_slice(&alg);
        tbs_body.extend_from_slice(&der_tlv(ASN1_TAG_SEQUENCE, &[]));
        tbs_body.extend_from_slice(&der_tlv(ASN1_TAG_SEQUENCE, &[]));
        tbs_body.extend_from_slice(&der_tlv(ASN1_TAG_SEQUENCE, &[]));
        tbs_body.extend_from_slice(&spki);
        let tbs = der_tlv(ASN1_TAG_SEQUENCE, &tbs_body);

        let mut cert_body = Vec::new();
        cert_body.extend_from_slice(&tbs);
        cert_body.extend_from_slice(&alg);
        cert_body.extend_from_slice(&der_tlv(ASN1_TAG_BIT_STRING, &[0x00, 0x01]));
        let cert = der_tlv(ASN1_TAG_SEQUENCE, &cert_body);

        let expected = STANDARD.encode(digest(&SHA256, &spki).as_ref());
        assert_eq!(spki_pin_from_der(&cert).unwrap(), expected);
    }

    #[test]
    fn rejects_malformed_der_and_pem_inputs() {
        assert!(spki_pin_from_der(&[]).is_err());
        assert!(spki_pin_from_der(&[0x30, 0x80, 0x00, 0x00]).is_err()); // indefinite length
        assert!(spki_pin_from_der(&[0x30, 0x81, 0x01, 0x00]).is_err()); // non-minimal long length
        assert!(spki_pin_from_der(&[0x30, 0x82, 0x00, 0x80]).is_err()); // leading zero length
        assert!(spki_pin_from_der(&[0x30, 0x05, 0x01]).is_err()); // truncated
        assert!(spki_pins_from_pem("not a certificate").is_err());
        assert!(spki_pins_from_pem("-----BEGIN CERTIFICATE-----\nabc").is_err());
        assert!(validate_spki_pin("not-base64!!!").is_err());
        assert!(validate_spki_pin(&STANDARD.encode([0_u8; 16])).is_err());
        assert!(validate_spki_pin(&format!("{TEST_EC_CERT_SPKI_PIN},extra")).is_err());
    }

    #[test]
    fn tls_settings_resolves_file_and_deduplicates_spki_pins() {
        let dir = tempfile::tempdir().unwrap();
        let pem_path = dir.path().join("ca.pem");
        std::fs::write(&pem_path, TEST_EC_CERT_PEM).unwrap();

        let settings = TlsSettings::new()
            .with_trusted_ca_spki(TEST_EC_CERT_SPKI_PIN)
            .with_ca_cert(&pem_path);
        assert_eq!(settings.resolve_spki_pins().unwrap(), [TEST_EC_CERT_SPKI_PIN]);
        assert_eq!(
            settings.chromium_spki_arg().unwrap().as_deref(),
            Some(format!("--ignore-certificate-errors-spki-list={TEST_EC_CERT_SPKI_PIN}").as_str())
        );
        assert!(settings.accepts_insecure_certs_capability());
        assert!(!settings.accept_insecure_certs);
    }

    #[test]
    fn proxy_presets_have_expected_defaults_and_round_trip() {
        let cases = [
            (ProxyPreset::Burp, "burp", "http://127.0.0.1:8080"),
            (ProxyPreset::Zap, "zap", "http://127.0.0.1:8080"),
            (ProxyPreset::Mitmproxy, "mitmproxy", "http://127.0.0.1:8080"),
            (ProxyPreset::Charles, "charles", "http://127.0.0.1:8888"),
            (ProxyPreset::Proxyman, "proxyman", "http://127.0.0.1:9090"),
        ];
        for (preset, name, server) in cases {
            assert_eq!(preset.as_str(), name);
            assert_eq!(preset.to_string(), name);
            assert_eq!(name.parse::<ProxyPreset>().unwrap(), preset);
            assert_eq!(name.to_ascii_uppercase().parse::<ProxyPreset>().unwrap(), preset);
            assert_eq!(preset.default_server(), server);
            assert_eq!(preset.bypass_list_override(), "<-loopback>");
            let settings = preset.proxy_settings();
            assert_eq!(settings.server.as_deref(), Some(server));
            assert_eq!(settings.bypass_list.to_chrome_value().as_deref(), Some("<-loopback>"));
            assert_eq!(settings.preset, Some(preset));
        }
        assert!("unknown".parse::<ProxyPreset>().is_err());
    }
}

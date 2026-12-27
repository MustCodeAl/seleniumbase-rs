//! Binary-level anti-detection patching for Chromium drivers and engines.
//!
//! Chromedriver leaks several identifying markers into the page (the `cdc_`
//! variables, `__webdriver` globals, etc.). The helpers here patch those
//! markers directly in the driver binary before it is launched, so the browser
//! never injects them in the first place.
//!
//! Typical usage:
//!
//! ```ignore
//! use seleniumbase_rs::undetected::patcher::{ChromedriverPatcher, EnginePatch};
//!
//! ChromedriverPatcher::new("chromedriver")
//!     .patch(EnginePatch::all())?;
//! ```

use crate::error::SeleniumBaseError;
use ring::digest::Context;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

mod binary;
#[cfg(test)]
mod tests;

pub use binary::{
    ChromeBinaryPatcher, engine_spoofing_args, find_system_chrome, find_system_chrome_with,
    patch_bytes, patch_chromedriver,
};
use binary::{apply_binary_patches, inspect_bytes};
/// Named preset profiles for binary automation marker patching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PatchPreset {
    /// Conservative set of patches (`cdc_` properties, prefixes, core `__webdriver` globals) with `.orig` backup.
    Balanced,
    /// Full standard set of driver and browser markers with `.orig` backup.
    #[default]
    All,
    /// Maximum scrubbing including embedded `sourceURL` comments, DOM automation flags, and all extended globals.
    Aggressive,
    /// Preset tuned for cloning and patching Chrome/Chromium binaries in cache without mutating source files.
    ChromeBinary,
}

impl PatchPreset {
    /// Canonical lowercase preset name used by CLI options.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::All => "all",
            Self::Aggressive => "aggressive",
            Self::ChromeBinary => "chrome-binary",
        }
    }

    /// Converts this preset into an [`EnginePatch`] configuration.
    #[must_use]
    pub fn to_patch(self) -> EnginePatch {
        match self {
            Self::Balanced => EnginePatch::balanced(),
            Self::All => EnginePatch::all(),
            Self::Aggressive => EnginePatch::aggressive(),
            Self::ChromeBinary => EnginePatch::chrome_binary(),
        }
    }
}

impl fmt::Display for PatchPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PatchPreset {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "balanced" => Ok(Self::Balanced),
            "all" => Ok(Self::All),
            "aggressive" => Ok(Self::Aggressive),
            "chrome-binary" | "chrome_binary" | "chrome" => Ok(Self::ChromeBinary),
            other => Err(SeleniumBaseError::patcher(
                other,
                format!(
                    "unknown patch preset '{other}' (expected balanced, all, aggressive, or chrome-binary)"
                ),
            )),
        }
    }
}

/// Detected executable container format read from leading magic bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BinaryFormat {
    /// ELF executable or shared object (Linux / BSD).
    Elf,
    /// Mach-O single-architecture or fat binary (macOS).
    MachO,
    /// PE/COFF `.exe` or `.dll` image (Windows).
    Pe,
    /// Unrecognized or plain script/fixture byte sequence.
    #[default]
    Unknown,
}

/// Leading 4-byte Mach-O and universal (fat) magic numbers in big- and little-endian order.
const MACHO_MAGIC_HEADERS: [[u8; 4]; 6] = [
    [0xfe, 0xed, 0xfa, 0xce], // MH_MAGIC (32-bit big-endian)
    [0xce, 0xfa, 0xed, 0xfe], // MH_CIGAM (32-bit little-endian)
    [0xfe, 0xed, 0xfa, 0xcf], // MH_MAGIC_64 (64-bit big-endian)
    [0xcf, 0xfa, 0xed, 0xfe], // MH_CIGAM_64 (64-bit little-endian)
    [0xca, 0xfe, 0xba, 0xbe], // FAT_MAGIC (universal big-endian)
    [0xbe, 0xba, 0xfe, 0xca], // FAT_CIGAM (universal little-endian)
];

impl BinaryFormat {
    /// Identifies a binary format from its header magic bytes.
    #[must_use]
    pub fn detect(bytes: &[u8]) -> Self {
        if bytes.starts_with(b"\x7fELF") {
            return Self::Elf;
        }
        if bytes.starts_with(b"MZ") {
            return Self::Pe;
        }
        if let Some(magic) = bytes.first_chunk::<4>()
            && MACHO_MAGIC_HEADERS.contains(magic)
        {
            return Self::MachO;
        }
        Self::Unknown
    }

    /// Human-readable format label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Elf => "ELF",
            Self::MachO => "Mach-O",
            Self::Pe => "PE",
            Self::Unknown => "Unknown",
        }
    }
}

impl fmt::Display for BinaryFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Equal-length custom byte replacement rule for binary patching.
///
/// Replacements preserve exact byte lengths so Mach-O, ELF, and PE section
/// offsets and virtual addresses remain intact after patching.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BinaryPatchRule {
    needle: Vec<u8>,
    replacement: Vec<u8>,
}

impl BinaryPatchRule {
    /// Validates and constructs an equal-length byte replacement rule.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when `needle` is empty or its
    /// byte length differs from `replacement`.
    pub fn try_new(
        needle: impl Into<Vec<u8>>,
        replacement: impl Into<Vec<u8>>,
    ) -> Result<Self, SeleniumBaseError> {
        let needle = needle.into();
        let replacement = replacement.into();
        if needle.is_empty() {
            return Err(SeleniumBaseError::patcher(
                "<custom-rule>",
                "binary patch needle cannot be empty",
            ));
        }
        if needle.len() != replacement.len() {
            return Err(SeleniumBaseError::patcher(
                String::from_utf8_lossy(&needle).into_owned(),
                format!(
                    "binary patch replacement length ({}) must match needle length ({})",
                    replacement.len(),
                    needle.len()
                ),
            ));
        }
        Ok(Self {
            needle,
            replacement,
        })
    }

    /// Builds an equal-length ASCII/UTF-8 byte replacement rule.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when `needle` is empty or its byte length
    /// differs from `replacement`.
    pub fn ascii(needle: &str, replacement: &str) -> Result<Self, SeleniumBaseError> {
        Self::try_new(needle.as_bytes().to_vec(), replacement.as_bytes().to_vec())
    }

    /// Builds a rule that overwrites `needle` with ASCII space bytes of the same length.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when `needle` is empty.
    pub fn neutralize(needle: impl AsRef<[u8]>) -> Result<Self, SeleniumBaseError> {
        let needle = needle.as_ref().to_vec();
        let spaces = vec![b' '; needle.len()];
        Self::try_new(needle, spaces)
    }

    /// Builds a rule that overwrites `needle` with NUL (`0x00`) bytes of the same length.
    ///
    /// Useful for zeroing C-string automation markers inside ELF/Mach-O/PE `.rodata`
    /// sections without altering section sizes or offsets.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when `needle` is empty.
    pub fn neutralize_nul(needle: impl AsRef<[u8]>) -> Result<Self, SeleniumBaseError> {
        let needle = needle.as_ref().to_vec();
        let nuls = vec![0u8; needle.len()];
        Self::try_new(needle, nuls)
    }

    /// Builds a rule from hex-encoded byte sequences (spaces and underscores ignored).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when either hex string is invalid,
    /// empty, or has mismatched byte lengths.
    pub fn from_hex(needle_hex: &str, replacement_hex: &str) -> Result<Self, SeleniumBaseError> {
        let needle = decode_hex_bytes(needle_hex)?;
        let replacement = decode_hex_bytes(replacement_hex)?;
        Self::try_new(needle, replacement)
    }

    /// Pattern bytes matched literally in the binary.
    #[must_use]
    pub fn needle(&self) -> &[u8] {
        &self.needle
    }

    /// Replacement bytes of identical length.
    #[must_use]
    pub fn replacement(&self) -> &[u8] {
        &self.replacement
    }
}

fn decode_hex_bytes(input: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '_')
        .collect();
    if cleaned.is_empty() || !cleaned.len().is_multiple_of(2) {
        return Err(SeleniumBaseError::patcher(
            input,
            "hex patch sequence must be non-empty with an even number of hex digits",
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for chunk in cleaned.as_bytes().as_chunks::<2>().0 {
        let pair = std::str::from_utf8(chunk).map_err(|error| {
            SeleniumBaseError::patcher(input, "invalid UTF-8 in hex sequence").with_source(error)
        })?;
        let byte = u8::from_str_radix(pair, 16).map_err(|error| {
            SeleniumBaseError::patcher(input, format!("invalid hex byte '{pair}'"))
                .with_source(error)
        })?;
        out.push(byte);
    }
    Ok(out)
}

/// Breakdown of known automation and CDP markers detected inside a binary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MarkerCounts {
    /// `window.cdc_<22-char>_...` property assignments or checks.
    pub cdc_properties: usize,
    /// Quoted `$cdc_<22-char>_` prefix literals.
    pub cdc_prefixes: usize,
    /// Inline `{window.cdc...;}` injection blocks.
    pub cdc_blocks: usize,
    /// Core `__webdriver`, `__selenium`, and `__driver` tokens.
    pub webdriver_markers: usize,
    /// Extended driver globals (`__fxdriver`, `__nightmare`, `_phantom`, `calledSelenium`, `$wdc_`, Watir/Edge markers).
    pub extra_driver_globals: usize,
    /// `domAutomation` and `domAutomationController` globals.
    pub dom_automation: usize,
    /// Embedded `ChromeDriver/<version>` or `EdgeDriver/<version>` strings.
    pub chrome_driver_versions: usize,
    /// `HeadlessChrome` user-agent token occurrences.
    pub headless_user_agent: usize,
    /// Embedded `navigator.webdriver = !0 / true` assignments.
    pub navigator_webdriver: usize,
    /// `kAutomationControlled`, `enable-automation`, and `webdriver-active` strings.
    pub automation_flags: usize,
    /// CDP runtime evaluation markers (`__puppeteer_evaluation_script__`, `__playwright_evaluation_script__`).
    pub cdp_isolation_markers: usize,
    /// Automation `sourceURL=` annotations (`//# sourceURL=...webdriver/cdc_/pptr:`).
    pub source_urls: usize,
    /// Testing and headless browser brand strings (`Chrome for Testing`, `HeadlessChrome`, `HeadlessEdg`).
    pub testing_brand_markers: usize,
    /// Software renderer binary tells (`Google SwiftShader`, `SwiftShader`, `Mesa OffScreen`, `llvmpipe`).
    pub software_renderer_markers: usize,
    /// Extended automation and driver bindings (`__playwright__binding__`, `__pwInitScripts`, `_Selenium_IDE_Recorder`, etc.).
    pub automation_bindings: usize,
    /// CLI debugging and automation flag strings (`--enable-automation`, `--test-type`, `--remote-debugging-port`, `--remote-debugging-pipe`).
    pub debug_flag_markers: usize,
}

impl MarkerCounts {
    /// Total number of detected automation markers across every category.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.cdc_properties
            + self.cdc_prefixes
            + self.cdc_blocks
            + self.webdriver_markers
            + self.extra_driver_globals
            + self.dom_automation
            + self.chrome_driver_versions
            + self.headless_user_agent
            + self.navigator_webdriver
            + self.automation_flags
            + self.cdp_isolation_markers
            + self.source_urls
            + self.testing_brand_markers
            + self.software_renderer_markers
            + self.automation_bindings
            + self.debug_flag_markers
    }
}

/// Diagnostic inspection report describing automation markers inside a driver or browser binary.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BinaryMarkerReport {
    /// Inspected file path.
    pub path: PathBuf,
    /// Container format inferred from header bytes.
    pub format: BinaryFormat,
    /// File length in bytes.
    pub size_bytes: usize,
    /// Lower-case SHA-256 hex digest of the inspected file.
    pub sha256: String,
    /// Per-family marker counts.
    pub counts: MarkerCounts,
}

impl BinaryMarkerReport {
    /// Returns `true` if any automation marker was detected in the binary.
    #[must_use]
    pub const fn has_markers(&self) -> bool {
        self.counts.total() > 0
    }

    /// Formats a concise one-line diagnostic summary of this report.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} ({}, {} bytes): {} markers (cdc={}, wd={}, extra={}, headless={}, flags={}, cdp={}, source_urls={})",
            self.path.display(),
            self.format.as_str(),
            self.size_bytes,
            self.counts.total(),
            self.counts.cdc_properties + self.counts.cdc_prefixes + self.counts.cdc_blocks,
            self.counts.webdriver_markers + self.counts.navigator_webdriver,
            self.counts.extra_driver_globals + self.counts.dom_automation,
            self.counts.headless_user_agent,
            self.counts.automation_flags,
            self.counts.cdp_isolation_markers,
            self.counts.source_urls,
        )
    }

    /// Reads and inspects a driver or browser binary on disk for automation markers.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if the file cannot be read.
    pub fn inspect(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError> {
        let path = path.as_ref();
        let content = fs::read(path).map_err(|e| {
            SeleniumBaseError::patcher(
                path.display().to_string(),
                format!("failed to read binary for inspection: {e:#}"),
            )
            .with_source(e)
        })?;
        Ok(Self::from_bytes(path, &content))
    }

    /// Inspects an in-memory binary buffer and produces a [`BinaryMarkerReport`].
    #[must_use]
    pub fn from_bytes(path: impl AsRef<Path>, content: &[u8]) -> Self {
        let (format, sha256, counts) = inspect_bytes(content);
        Self {
            path: path.as_ref().to_path_buf(),
            format,
            size_bytes: content.len(),
            sha256,
            counts,
        }
    }

    /// Returns `true` when core chromedriver/webdriver automation markers remain unpatched.
    #[must_use]
    pub const fn needs_patch(&self) -> bool {
        self.counts.cdc_properties
            + self.counts.cdc_prefixes
            + self.counts.cdc_blocks
            + self.counts.webdriver_markers
            + self.counts.chrome_driver_versions
            + self.counts.navigator_webdriver
            > 0
    }

    /// Returns `true` when any automation marker of any category was detected.
    #[must_use]
    pub const fn has_any_markers(&self) -> bool {
        self.counts.total() > 0
    }
}

impl fmt::Display for BinaryMarkerReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}, {} bytes, sha256: {}): {} total markers [cdc={}/{}/{}, webdriver={}, extra={}, dom_auto={}, version={}, headless_ua={}, nav_wd={}, flags={}, cdp_iso={}, source_urls={}]",
            self.path.display(),
            self.format,
            self.size_bytes,
            self.sha256,
            self.counts.total(),
            self.counts.cdc_properties,
            self.counts.cdc_prefixes,
            self.counts.cdc_blocks,
            self.counts.webdriver_markers,
            self.counts.extra_driver_globals,
            self.counts.dom_automation,
            self.counts.chrome_driver_versions,
            self.counts.headless_user_agent,
            self.counts.navigator_webdriver,
            self.counts.automation_flags,
            self.counts.cdp_isolation_markers,
            self.counts.source_urls,
        )
    }
}

/// Paths produced when caching and patching a browser executable along with any companion library.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PatchedBrowserBundle {
    /// Patched primary browser executable inside the cache directory.
    pub executable: PathBuf,
    /// Patched companion framework or DLL (`Google Chrome Framework` on macOS, `chrome.dll` on Windows), if found.
    pub companion: Option<PathBuf>,
}

/// Kinds of binary patches that can be applied to a Chromium driver or browser binary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnginePatch {
    /// Replace `cdc_` property assignments with spaces.
    pub scrub_cdc_props: bool,
    /// Replace quoted `$cdc_` prefix strings with random ids.
    pub randomize_cdc_prefix: bool,
    /// Replace `__webdriver`, `__selenium`, `__driver` markers.
    pub scrub_webdriver_markers: bool,
    /// Replace `{window.cdc_...;}` blocks.
    pub replace_cdc_blocks: bool,
    /// Replace hard-coded `ChromeDriver/<version>` strings.
    pub scrub_chrome_version: bool,
    /// Replace `navigator.webdriver = !0` / `= true` assignments.
    pub patch_navigator_webdriver: bool,
    /// Replace `HeadlessChrome` user-agent markers with `Chrome`.
    pub patch_headless_user_agent: bool,
    /// Replace `kAutomationControlled` Chromium feature flags.
    pub scrub_k_automation_controlled: bool,
    /// Replace `--enable-automation` command line checks.
    pub scrub_enable_automation: bool,
    /// Replace CDP evaluation isolation script markers.
    pub patch_cdp_runtime_isolate: bool,
    /// Replace `domAutomation` / `domAutomationController` embedded identifiers.
    pub scrub_dom_automation: bool,
    /// Replace extended driver/Watir/Phantom/Nightmare/EdgeDriver globals.
    pub scrub_extra_driver_globals: bool,
    /// Replace additional CDP/automation state tokens (`webdriver-active`, `AutomationControlled`).
    pub scrub_cdp_serialization_markers: bool,
    /// Scrub embedded `//# sourceURL=...` comments naming automation tools.
    pub neutralize_source_urls: bool,
    /// Replace testing and headless browser brand strings (`Chrome for Testing`, `HeadlessChrome`, `HeadlessEdg`).
    pub scrub_testing_brand_markers: bool,
    /// Replace software renderer binary tells (`Google SwiftShader`, `SwiftShader`, `Mesa OffScreen`, `llvmpipe`).
    pub scrub_software_renderer_markers: bool,
    /// Replace extended automation and driver bindings (`__playwright__binding__`, `__pwInitScripts`, `_Selenium_IDE_Recorder`, etc.).
    pub scrub_automation_bindings: bool,
    /// Replace CLI debugging and automation flag strings (`--enable-automation`, `--test-type`, `--remote-debugging-port`, `--remote-debugging-pipe`).
    pub scrub_debug_flag_markers: bool,
    /// Additional user-supplied equal-length byte replacement rules.
    pub custom_rules: Vec<BinaryPatchRule>,
    /// Create a `.orig` backup before patching.
    pub backup: bool,
}

impl EnginePatch {
    /// Builds a patch configuration from a [`PatchPreset`].
    #[must_use]
    pub fn from_preset(preset: PatchPreset) -> Self {
        preset.to_patch()
    }

    /// A conservative set of patches with backup enabled.
    #[must_use]
    pub fn balanced() -> Self {
        Self {
            scrub_cdc_props: true,
            randomize_cdc_prefix: true,
            scrub_webdriver_markers: true,
            backup: true,
            ..Self::default()
        }
    }

    /// All standard driver and browser marker patches with backup enabled.
    #[must_use]
    pub fn all() -> Self {
        Self {
            scrub_cdc_props: true,
            randomize_cdc_prefix: true,
            scrub_webdriver_markers: true,
            replace_cdc_blocks: true,
            scrub_chrome_version: true,
            patch_navigator_webdriver: true,
            patch_headless_user_agent: true,
            scrub_k_automation_controlled: true,
            scrub_enable_automation: true,
            patch_cdp_runtime_isolate: true,
            scrub_dom_automation: true,
            scrub_extra_driver_globals: true,
            scrub_cdp_serialization_markers: true,
            neutralize_source_urls: false,
            scrub_testing_brand_markers: true,
            scrub_software_renderer_markers: true,
            scrub_automation_bindings: true,
            // Opt-in only: scrubbing `--remote-debugging-port`/`--test-type` in a live
            // Chrome or chromedriver binary disables CDP attachment and infobar suppression.
            scrub_debug_flag_markers: false,
            custom_rules: Vec::new(),
            backup: true,
        }
    }

    /// Maximum scrubbing preset including `sourceURL` comment neutralization.
    #[must_use]
    pub fn aggressive() -> Self {
        Self {
            neutralize_source_urls: true,
            ..Self::all()
        }
    }

    /// No backup; useful in CI where the binary is ephemeral.
    #[must_use]
    pub fn no_backup() -> Self {
        Self {
            backup: false,
            ..Self::all()
        }
    }

    /// Patches suitable for the Chrome/Chromium browser binary itself.
    #[must_use]
    pub fn chrome_binary() -> Self {
        Self {
            scrub_cdc_props: false,
            randomize_cdc_prefix: false,
            replace_cdc_blocks: false,
            scrub_chrome_version: false,
            scrub_webdriver_markers: true,
            patch_navigator_webdriver: true,
            patch_headless_user_agent: true,
            scrub_k_automation_controlled: true,
            scrub_enable_automation: true,
            patch_cdp_runtime_isolate: true,
            scrub_dom_automation: true,
            scrub_extra_driver_globals: true,
            scrub_cdp_serialization_markers: true,
            neutralize_source_urls: false,
            scrub_testing_brand_markers: true,
            scrub_software_renderer_markers: false,
            scrub_automation_bindings: true,
            // Opt-in only: keeps `--remote-debugging-port` and `--test-type` functional.
            scrub_debug_flag_markers: false,
            custom_rules: Vec::new(),
            backup: false,
        }
    }

    /// Preset targeting headless and automation flags (`HeadlessChrome`, `--enable-automation`,
    /// `kAutomationControlled`, `navigator.webdriver`) without touching `cdc_` driver properties.
    #[must_use]
    pub fn headless_chrome() -> Self {
        Self {
            patch_headless_user_agent: true,
            scrub_enable_automation: true,
            scrub_k_automation_controlled: true,
            patch_navigator_webdriver: true,
            backup: false,
            ..Self::default()
        }
    }

    /// Full browser-binary stealth preset scrubbing headless/testing brands, software renderer tells,
    /// automation bindings, and webdriver markers without modifying `cdc_` driver properties or
    /// disabling CDP `--remote-debugging-port` / `--test-type` CLI flags.
    #[must_use]
    pub fn stealth_browser() -> Self {
        Self {
            scrub_software_renderer_markers: true,
            neutralize_source_urls: true,
            ..Self::chrome_binary()
        }
    }

    /// Appends multiple user-supplied equal-length byte replacement rules.
    #[must_use]
    pub fn custom_rules(mut self, rules: impl IntoIterator<Item = BinaryPatchRule>) -> Self {
        self.custom_rules.extend(rules);
        self
    }

    /// Builds a custom-only patch containing only the supplied rules (no built-in marker scrubbing).
    #[must_use]
    pub fn from_rules(rules: impl IntoIterator<Item = BinaryPatchRule>) -> Self {
        Self {
            custom_rules: rules.into_iter().collect(),
            backup: true,
            ..Self::default()
        }
    }

    /// Appends a custom equal-length byte replacement rule to run after built-in passes.
    #[must_use]
    pub fn custom_rule(mut self, rule: BinaryPatchRule) -> Self {
        self.custom_rules.push(rule);
        self
    }

    fn hash_cache_key(&self, ctx: &mut Context) {
        let Self {
            scrub_cdc_props,
            randomize_cdc_prefix,
            scrub_webdriver_markers,
            replace_cdc_blocks,
            scrub_chrome_version,
            patch_navigator_webdriver,
            patch_headless_user_agent,
            scrub_k_automation_controlled,
            scrub_enable_automation,
            patch_cdp_runtime_isolate,
            scrub_dom_automation,
            scrub_extra_driver_globals,
            scrub_cdp_serialization_markers,
            neutralize_source_urls,
            scrub_testing_brand_markers,
            scrub_software_renderer_markers,
            scrub_automation_bindings,
            scrub_debug_flag_markers,
            custom_rules,
            // Backups apply only to ChromedriverPatcher in-place patching, never cached copies.
            backup: _,
        } = self;

        // Bump format revision when built-in replacement tables change.
        ctx.update(b"sbrs-engine-patch-v5");
        let flags = [
            *scrub_cdc_props,
            *randomize_cdc_prefix,
            *scrub_webdriver_markers,
            *replace_cdc_blocks,
            *scrub_chrome_version,
            *patch_navigator_webdriver,
            *patch_headless_user_agent,
            *scrub_k_automation_controlled,
            *scrub_enable_automation,
            *patch_cdp_runtime_isolate,
            *scrub_dom_automation,
            *scrub_extra_driver_globals,
            *scrub_cdp_serialization_markers,
            *neutralize_source_urls,
            *scrub_testing_brand_markers,
            *scrub_software_renderer_markers,
            *scrub_automation_bindings,
            *scrub_debug_flag_markers,
        ];
        for flag in flags {
            ctx.update(&[u8::from(flag)]);
        }
        ctx.update(&(custom_rules.len() as u64).to_le_bytes());
        for rule in custom_rules {
            hash_len_prefixed(ctx, rule.needle());
            hash_len_prefixed(ctx, rule.replacement());
        }
    }
}

pub(super) fn hash_len_prefixed(ctx: &mut Context, bytes: &[u8]) {
    ctx.update(&(bytes.len() as u64).to_le_bytes());
    ctx.update(bytes);
}

pub(super) fn hash_file_metadata(ctx: &mut Context, path: &Path, meta: &fs::Metadata) {
    hash_len_prefixed(ctx, path.as_os_str().as_encoded_bytes());
    ctx.update(&meta.len().to_le_bytes());
    let (secs, nanos) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    ctx.update(&secs.to_le_bytes());
    ctx.update(&nanos.to_le_bytes());
}

/// Replaces the file at `path` with `content` in one step.
///
/// The new bytes are written beside it and renamed over it, keeping the
/// original's permissions. Writing into the file itself fails while it is
/// running (`ETXTBSY` on Linux) and leaves a half-written binary if the write
/// is interrupted; a rename does neither.
fn replace_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".patching");
    let temp = PathBuf::from(temp);
    let written = fs::write(&temp, content)
        .and_then(|()| fs::set_permissions(&temp, fs::metadata(path)?.permissions()))
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err()
        && let Err(remove_error) = fs::remove_file(&temp)
    {
        tracing::debug!(%remove_error, path = %temp.display(), "failed to remove temporary patched driver");
    }
    written
}

/// Fluent patcher for a chromedriver-style binary.
#[derive(Clone, Debug)]
pub struct ChromedriverPatcher<P: AsRef<Path>> {
    path: P,
}

impl<P: AsRef<Path>> ChromedriverPatcher<P> {
    /// Wraps the path to a chromedriver binary.
    pub fn new(path: P) -> Self {
        Self { path }
    }

    /// Path to the binary being patched.
    pub fn path(&self) -> &Path {
        self.path.as_ref()
    }

    /// Default backup path (`<binary>.orig`).
    pub fn backup_path(&self) -> PathBuf {
        self.path.as_ref().with_extension("orig")
    }

    /// Applies `spec` to the binary in-place.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if reading, backing up, writing,
    /// or re-signing the binary fails.
    pub fn patch(&self, spec: EnginePatch) -> Result<(), SeleniumBaseError> {
        let path = self.path.as_ref();
        let path_str = path.display().to_string();
        // The first backup is the original. A later patch must not replace it
        // with a file that is already patched, or nothing is left to restore.
        if spec.backup && !self.backup_path().exists() {
            let backup = self.backup_path();
            fs::copy(path, &backup).map_err(|e| {
                SeleniumBaseError::patcher(
                    &path_str,
                    format!(
                        "failed to back up chromedriver to {}: {:#}",
                        backup.display(),
                        e
                    ),
                )
                .with_source(e)
            })?;
        }

        let content = fs::read(path).map_err(|e| {
            SeleniumBaseError::patcher(&path_str, format!("failed to read chromedriver: {e:#}"))
                .with_source(e)
        })?;
        let patched = apply_binary_patches(content, &spec);

        replace_file(path, &patched).map_err(|e| {
            let err = SeleniumBaseError::patcher(
                &path_str,
                format!("failed to write patched chromedriver: {e:#}"),
            )
            .with_source(e);
            err.log_in_context("ChromedriverPatcher::patch");
            err
        })?;
        // Changing the bytes of a signed binary breaks its signature, and
        // macOS kills a program whose signature does not match.
        if cfg!(target_os = "macos") {
            crate::base::driver_access::make_runnable(
                path,
                crate::base::driver_access::CodeSignature::Resign,
            )?;
        }
        Ok(())
    }

    /// Restores the binary from the `.orig` backup if it exists.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when no `.orig` backup exists or
    /// restoring the file fails.
    pub fn restore(&self) -> Result<(), SeleniumBaseError> {
        let path_str = self.path.as_ref().display().to_string();
        let backup = self.backup_path();
        if !backup.exists() {
            return Err(SeleniumBaseError::patcher(
                &path_str,
                "no .orig backup found to restore",
            ));
        }
        let original = fs::read(&backup).map_err(|e| {
            SeleniumBaseError::patcher(
                &path_str,
                format!("failed to read the backup {}: {:#}", backup.display(), e),
            )
            .with_source(e)
        })?;
        replace_file(self.path.as_ref(), &original).map_err(|e| {
            SeleniumBaseError::patcher(
                &path_str,
                format!(
                    "failed to restore chromedriver from {}: {:#}",
                    backup.display(),
                    e
                ),
            )
            .with_source(e)
        })?;
        Ok(())
    }

    /// Inspects the driver binary and returns counts for every known marker family.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if the binary cannot be read.
    pub fn inspect(&self) -> Result<BinaryMarkerReport, SeleniumBaseError> {
        BinaryMarkerReport::inspect(self.path.as_ref())
    }

    /// Returns `true` when known core automation markers are still present.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if reading the binary fails.
    pub fn needs_patch(&self) -> Result<bool, SeleniumBaseError> {
        let path_str = self.path.as_ref().display().to_string();
        let content = fs::read(self.path.as_ref()).map_err(|e| {
            let err = SeleniumBaseError::patcher(
                &path_str,
                format!("failed to read chromedriver: {e:#}"),
            )
            .with_source(e);
            err.log_in_context("ChromedriverPatcher::needs_patch");
            err
        })?;
        Ok(BinaryMarkerReport::from_bytes(self.path.as_ref(), &content).needs_patch())
    }

    /// Returns `true` when core chromedriver automation markers are no longer present.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if reading the binary fails.
    pub fn verify_clean(&self) -> Result<bool, SeleniumBaseError> {
        Ok(!self.needs_patch()?)
    }
}

impl ChromeBinaryPatcher {
    /// Inspects the source Chrome/Chromium binary without modifying it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if reading the binary fails.
    pub fn inspect(&self) -> Result<BinaryMarkerReport, SeleniumBaseError> {
        BinaryMarkerReport::inspect(self.source())
    }

    /// Inspects both the source executable and any discovered companion library.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if reading either binary fails.
    pub fn inspect_bundle(&self) -> Result<Vec<BinaryMarkerReport>, SeleniumBaseError> {
        let mut reports = vec![self.inspect()?];
        if let Some(companion) = self.find_companion_binary() {
            reports.push(BinaryMarkerReport::inspect(companion)?);
        }
        Ok(reports)
    }
}

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use rand::RngExt;
use regex::bytes::Regex;
use ring::digest::{Context, SHA256, digest};

use super::{
    BinaryFormat, ChromedriverPatcher, EnginePatch, MarkerCounts, PatchedBrowserBundle,
    hash_file_metadata,
};
use crate::error::SeleniumBaseError;

/// Patcher for the Chrome/Chromium browser binary itself.
///
/// Unlike [`ChromedriverPatcher`], this operates on a *copy* of the browser
/// executable. The original binary is never modified; the patched copy is
/// written to a cache directory and returned for use in launch capabilities.
/// This makes the spoofing invisible to page-side JS introspection because
/// there is no JavaScript override to detect — the browser executable itself
/// returns the fake value.
#[derive(Clone, Debug)]
pub struct ChromeBinaryPatcher {
    source: PathBuf,
    cache_dir: Option<PathBuf>,
}

impl ChromeBinaryPatcher {
    /// Wraps the path to a Chrome/Chromium binary.
    pub fn new(source: impl AsRef<Path>) -> Self {
        Self {
            source: source.as_ref().to_path_buf(),
            cache_dir: None,
        }
    }

    /// Use a specific cache directory for the patched copy. If unset, the
    /// platform cache directory is used.
    #[must_use]
    pub fn cache_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.cache_dir = Some(dir.as_ref().to_path_buf());
        self
    }

    /// Returns the source binary path.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Computes the cached patched-binary path for [`EnginePatch::chrome_binary()`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when no cache directory is known
    /// or reading source binary metadata fails.
    pub fn patched_path(&self) -> Result<PathBuf, SeleniumBaseError> {
        self.patched_path_for(&EnginePatch::chrome_binary())
    }

    /// Computes the cached patched-binary path for a specific [`EnginePatch`].
    ///
    /// The SHA-256 digest incorporates the source path, byte length, sub-second
    /// modification time, any discovered companion library's metadata, and the
    /// full `spec` fingerprint (preset flags and custom rules), so different
    /// patch configurations or updated binaries never collide in the cache.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) when no cache directory is known
    /// or reading source binary metadata fails.
    pub fn patched_path_for(&self, spec: &EnginePatch) -> Result<PathBuf, SeleniumBaseError> {
        let base = self
            .cache_dir
            .clone()
            .or_else(|| {
                crate::base::env_read::read_trimmed("SB_PATCH_CACHE_DIR").map(PathBuf::from)
            })
            .or_else(dirs::cache_dir)
            .ok_or_else(|| {
                SeleniumBaseError::patcher(
                    self.source.display().to_string(),
                    "no cache directory available for patched binary",
                )
            })?;
        let meta = fs::metadata(&self.source).map_err(|e| {
            SeleniumBaseError::patcher(
                self.source.display().to_string(),
                format!("failed to read chrome binary metadata: {e:#}"),
            )
            .with_source(e)
        })?;
        let mut ctx = Context::new(&SHA256);
        ctx.update(b"sbrs-chrome-cache-v5");
        hash_file_metadata(&mut ctx, &self.source, &meta);
        if let Some(comp) = self.find_companion_binary()
            && let Ok(comp_meta) = fs::metadata(&comp)
        {
            ctx.update(&[1u8]);
            hash_file_metadata(&mut ctx, &comp, &comp_meta);
        } else {
            ctx.update(&[0u8]);
        }
        spec.hash_cache_key(&mut ctx);
        let digest = ctx.finish();
        let mut hash = String::with_capacity(32);
        for byte in &digest.as_ref()[..16] {
            let _ = write!(hash, "{byte:02x}");
        }
        Ok(base
            .join("seleniumbase-rs")
            .join("chrome-patches")
            .join(hash)
            .join(if cfg!(windows) {
                "chrome.exe"
            } else {
                "chrome"
            }))
    }

    /// Locates the companion shared library alongside a browser executable, if present.
    ///
    /// Checks macOS `Contents/Frameworks/{Google Chrome,Chromium,Microsoft Edge} Framework.framework/...`
    /// as well as sibling or version-directory shared libraries (`chrome.dll`, `msedge.dll`,
    /// `libchrome.so`, `libchromium.so`).
    #[must_use]
    pub fn find_companion_binary(&self) -> Option<PathBuf> {
        find_companion_binary_for(&self.source)
    }

    /// Applies `spec` to a cached copy of the source binary and returns its path.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when the binary is missing or reading/writing fails.
    pub fn patch(&self, spec: EnginePatch) -> Result<PathBuf, SeleniumBaseError> {
        let source_str = self.source.display().to_string();
        if !self.source.exists() {
            return Err(SeleniumBaseError::browser_launch(
                source_str,
                "chrome binary not found",
            ));
        }

        let out = self.patched_path_for(&spec)?;
        patch_to_cached_copy(&self.source, &out, &spec)?;
        Ok(out)
    }

    /// Applies `spec` to a cached copy of both the primary executable and any companion library.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when reading, patching, or writing either file fails.
    pub fn patch_bundle(
        &self,
        spec: EnginePatch,
    ) -> Result<PatchedBrowserBundle, SeleniumBaseError> {
        let executable = self.patch(spec.clone())?;
        let companion = match (self.find_companion_binary(), executable.parent()) {
            (Some(comp_src), Some(cache_dir)) => {
                let file_name = comp_src
                    .file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("companion.bin"));
                let comp_out = cache_dir.join(file_name);
                patch_to_cached_copy(&comp_src, &comp_out, &spec)?;
                Some(comp_out)
            }
            _ => None,
        };
        Ok(PatchedBrowserBundle {
            executable,
            companion,
        })
    }
}

pub(super) fn patch_to_cached_copy(
    source: &Path,
    out: &Path,
    spec: &EnginePatch,
) -> Result<(), SeleniumBaseError> {
    let source_str = source.display().to_string();
    if out.exists() {
        tracing::debug!(path = %out.display(), "reusing cached patched binary");
        return Ok(());
    }

    tracing::info!(source = %source_str, dest = %out.display(), "patching browser binary copy");
    let source_meta = fs::metadata(source).map_err(|e| {
        SeleniumBaseError::patcher(
            source_str.clone(),
            format!("failed to read chrome binary metadata: {e:#}"),
        )
        .with_source(e)
    })?;
    let content = fs::read(source).map_err(|e| {
        SeleniumBaseError::patcher(
            source_str.clone(),
            format!("failed to read chrome binary: {e:#}"),
        )
        .with_source(e)
    })?;

    let patched = apply_binary_patches(content, spec);

    let parent = out.parent().ok_or_else(|| {
        SeleniumBaseError::patcher(
            source_str.clone(),
            format!(
                "cached binary path '{}' has no parent directory",
                out.display()
            ),
        )
    })?;
    fs::create_dir_all(parent).map_err(|e| {
        SeleniumBaseError::patcher(
            source_str.clone(),
            format!("failed to create patch cache dir: {e:#}"),
        )
        .with_source(e)
    })?;

    // Stage into a sibling temp file, set permissions and ad-hoc signature before
    // renaming so an interrupted write never poisons the cache.
    let mut temp = tempfile::Builder::new()
        .prefix(".patching-")
        .tempfile_in(parent)
        .map_err(|e| {
            SeleniumBaseError::patcher(
                source_str.clone(),
                format!("failed to create staging file for patched chrome binary: {e:#}"),
            )
            .with_source(e)
        })?;
    {
        use std::io::Write as _;
        temp.as_file_mut()
            .write_all(&patched)
            .and_then(|()| temp.as_file_mut().flush())
            .map_err(|e| {
                SeleniumBaseError::patcher(
                    source_str.clone(),
                    format!("failed to write patched chrome binary: {e:#}"),
                )
                .with_source(e)
            })?;
    }
    let temp_path = temp.into_temp_path();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = source_meta.permissions();
        perms.set_mode(perms.mode() | 0o111);
        fs::set_permissions(&temp_path, perms).map_err(|e| {
            SeleniumBaseError::patcher(
                source_str.clone(),
                format!("failed to make patched binary executable: {e:#}"),
            )
            .with_source(e)
        })?;
    }
    #[cfg(not(unix))]
    let _ = source_meta;

    #[cfg(target_os = "macos")]
    crate::base::driver_access::make_runnable(
        &temp_path,
        crate::base::driver_access::CodeSignature::Resign,
    )?;

    temp_path.persist(out).map_err(|e| {
        SeleniumBaseError::patcher(
            source_str.clone(),
            format!(
                "failed to commit patched chrome binary to {}: {}",
                out.display(),
                e.error
            ),
        )
    })?;

    tracing::info!(path = %out.display(), "patched binary ready");
    Ok(())
}

pub(super) fn find_companion_binary_for(source: &Path) -> Option<PathBuf> {
    let parent = source.parent()?;
    if parent.file_name().and_then(|n| n.to_str()) == Some("MacOS")
        && let Some(contents) = parent.parent()
    {
        let frameworks = contents.join("Frameworks");
        for framework_name in [
            "Google Chrome Framework",
            "Chromium Framework",
            "Microsoft Edge Framework",
        ] {
            let bundle = frameworks.join(format!("{framework_name}.framework"));
            let current = bundle.join("Versions").join("Current").join(framework_name);
            if current.exists() {
                return Some(current);
            }
            let versions_dir = bundle.join("Versions");
            match fs::read_dir(&versions_dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        let candidate = entry.path().join(framework_name);
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
                Err(error) => {
                    tracing::debug!(
                        %error,
                        path = %versions_dir.display(),
                        "skipping unreadable browser framework Versions directory"
                    );
                }
            }
            let direct = bundle.join(framework_name);
            if direct.exists() {
                return Some(direct);
            }
        }
    }

    let lib_names = ["chrome.dll", "msedge.dll", "libchrome.so", "libchromium.so"];
    for name in lib_names {
        let sibling = parent.join(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    match fs::read_dir(parent) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    for name in lib_names {
                        let nested = path.join(name);
                        if nested.is_file() {
                            return Some(nested);
                        }
                    }
                }
            }
        }
        Err(error) => {
            tracing::debug!(
                %error,
                path = %parent.display(),
                "skipping unreadable browser executable directory"
            );
        }
    }
    None
}

/// Attempts to locate a system Chrome/Chromium binary.
///
/// Calls [`find_system_chrome_with`] using [`std::env::var`].
#[must_use]
pub fn find_system_chrome() -> Option<PathBuf> {
    find_system_chrome_with(|name| std::env::var(name).ok())
}

/// Attempts to locate a system Chrome/Chromium binary, reading environment variables through `lookup`.
///
/// Checks, in order:
/// * The `CHROME_BIN` / `CHROMIUM_BIN` environment variables returned by `lookup`.
/// * Common well-known paths per platform.
/// * `which google-chrome` / `which chromium` / `which chromium-browser`.
#[must_use]
pub fn find_system_chrome_with(lookup: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(path) = lookup("CHROME_BIN").filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }
    if let Some(path) = lookup("CHROMIUM_BIN").filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }

    let candidates: Vec<PathBuf> = {
        #[cfg(target_os = "macos")]
        {
            vec![
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                "/Applications/Chromium.app/Contents/MacOS/Chromium".into(),
                "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary".into(),
                "~/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
            ]
        }
        #[cfg(target_os = "windows")]
        {
            let mut paths = Vec::new();
            for var in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
                if let Some(base) = lookup(var).filter(|s| !s.trim().is_empty()) {
                    paths.push(format!(r"{base}\Google\Chrome\Application\chrome.exe").into());
                }
            }
            paths.extend([
                r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
                r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe".into(),
            ]);
            paths
        }
        #[cfg(target_os = "linux")]
        {
            vec![
                "/usr/bin/google-chrome".into(),
                "/usr/bin/google-chrome-stable".into(),
                "/usr/bin/chromium".into(),
                "/usr/bin/chromium-browser".into(),
                "/snap/bin/chromium".into(),
            ]
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            vec![]
        }
    };

    for candidate in candidates {
        let expanded = expand_tilde(candidate);
        if expanded.exists() {
            return Some(expanded);
        }
    }

    for name in [
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
    ] {
        if let Ok(p) = which::which(name) {
            return Some(p);
        }
    }

    None
}

struct MarkerPatterns {
    cdc_properties: Regex,
    cdc_prefixes: Regex,
    cdc_blocks: Regex,
    webdriver_markers: Regex,
    extra_driver_globals: Regex,
    dom_automation: Regex,
    chrome_driver_versions: Regex,
    headless_user_agent: Regex,
    navigator_webdriver: Regex,
    automation_flags: Regex,
    cdp_isolation_markers: Regex,
    source_urls: Regex,
    testing_brand_markers: Regex,
    software_renderer_markers: Regex,
    automation_bindings: Regex,
    debug_flag_markers: Regex,
}

/// Compiles one of this module's constant patterns.
#[expect(
    clippy::expect_used,
    reason = "the patterns are constants: a bad one is a bug, not an input error"
)]
fn static_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a constant pattern compiles")
}

fn marker_patterns() -> &'static MarkerPatterns {
    static PATTERNS: std::sync::OnceLock<MarkerPatterns> = std::sync::OnceLock::new();
    PATTERNS.get_or_init(|| MarkerPatterns {
        cdc_properties: static_regex(r"window\.cdc_[a-zA-Z0-9]{22}_"),
        cdc_prefixes: static_regex(r#"['\"]?\$cdc_[a-zA-Z0-9]{22}_['\"]?"#),
        cdc_blocks: static_regex(r"\{window\.cdc.*?;\}"),
        webdriver_markers: static_regex(r"__webdriver|__selenium|__driver"),
        extra_driver_globals: static_regex(r"__fxdriver|__nightmare|_phantom|callPhantom|calledSelenium|\$wdc_|__lastWatir"),
        dom_automation: static_regex(r"domAutomationController|domAutomation"),
        chrome_driver_versions: static_regex(r"(?:Chrome|Edge)Driver/\d+\.\d+\.\d+\.\d+"),
        headless_user_agent: static_regex(r"HeadlessChrome"),
        navigator_webdriver: static_regex(r"navigator\.webdriver\s*=\s*(!0|true)"),
        automation_flags: static_regex(r"kAutomationControlled|AutomationControlled|enable-automation|webdriver-active"),
        cdp_isolation_markers: static_regex(r"__puppeteer_evaluation_script__|__playwright_evaluation_script__"),
        source_urls: static_regex(r"//[#@]\s*sourceURL\s*=[^\n\r\x00]*(?:webdriver|cdc_|pptr:|puppeteer|playwright)[^\n\r\x00]*"),
        testing_brand_markers: static_regex(r"Chrome for Testing|HeadlessChrome|HeadlessEdg"),
        software_renderer_markers: static_regex(r"Google SwiftShader|SwiftShader|Mesa OffScreen|llvmpipe"),
        automation_bindings: static_regex(r"__playwright__binding__|__pwInitScripts|_Selenium_IDE_Recorder|__lastWatirAlert|__lastWatirConfirm|__lastWatirPrompt|\$chrome_asyncScriptInfo|__\$webdriverAsyncExecutor|callPhantom"),
        debug_flag_markers: static_regex(r"--enable-automation|--test-type|--remote-debugging-port|--remote-debugging-pipe"),
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let sum = digest(&SHA256, bytes);
    let mut out = String::with_capacity(sum.as_ref().len() * 2);
    for byte in sum.as_ref() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(super) fn inspect_bytes(content: &[u8]) -> (BinaryFormat, String, MarkerCounts) {
    let p = marker_patterns();
    let counts = MarkerCounts {
        cdc_properties: p.cdc_properties.find_iter(content).count(),
        cdc_prefixes: p.cdc_prefixes.find_iter(content).count(),
        cdc_blocks: p.cdc_blocks.find_iter(content).count(),
        webdriver_markers: p.webdriver_markers.find_iter(content).count(),
        extra_driver_globals: p.extra_driver_globals.find_iter(content).count(),
        dom_automation: p.dom_automation.find_iter(content).count(),
        chrome_driver_versions: p.chrome_driver_versions.find_iter(content).count(),
        headless_user_agent: p.headless_user_agent.find_iter(content).count(),
        navigator_webdriver: p.navigator_webdriver.find_iter(content).count(),
        automation_flags: p.automation_flags.find_iter(content).count(),
        cdp_isolation_markers: p.cdp_isolation_markers.find_iter(content).count(),
        source_urls: p.source_urls.find_iter(content).count(),
        testing_brand_markers: p.testing_brand_markers.find_iter(content).count(),
        software_renderer_markers: p.software_renderer_markers.find_iter(content).count(),
        automation_bindings: p.automation_bindings.find_iter(content).count(),
        debug_flag_markers: p.debug_flag_markers.find_iter(content).count(),
    };
    (BinaryFormat::detect(content), sha256_hex(content), counts)
}

/// Applies `spec` to an in-memory binary buffer without touching disk.
///
/// Returns the patched byte buffer (preserving exact byte length) together with
/// the total number of replacements performed across all enabled passes and custom rules.
#[must_use]
pub fn patch_bytes(content: &[u8], spec: &EnginePatch) -> (Vec<u8>, usize) {
    apply_binary_patches_counted(content.to_vec(), spec)
}

pub(super) fn apply_binary_patches(content: Vec<u8>, spec: &EnginePatch) -> Vec<u8> {
    apply_binary_patches_counted(content, spec).0
}

pub(super) fn apply_binary_patches_counted(
    mut content: Vec<u8>,
    spec: &EnginePatch,
) -> (Vec<u8>, usize) {
    let mut total = 0usize;
    if spec.scrub_cdc_props {
        let (next, count) = scrub_cdc_property_assignments(content);
        content = next;
        total += count;
    }
    if spec.randomize_cdc_prefix {
        let (next, count) = randomize_cdc_string_prefix(content);
        content = next;
        total += count;
    }
    if spec.replace_cdc_blocks {
        let (next, count) = replace_cdc_blocks(content);
        content = next;
        total += count;
    }
    if spec.scrub_chrome_version {
        let (next, count) = scrub_chrome_version_strings(content);
        content = next;
        total += count;
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"ChromeDriver", b"Chrome      "),
                (b"EdgeDriver", b"Edge      "),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_webdriver_markers {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"__webdriver", b"__000000000"),
                (b"__selenium", b"__00000000"),
                (b"__driver", b"__000000"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_extra_driver_globals {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"__fxdriver", b"__00000000"),
                (b"__nightmare", b"__000000000"),
                (b"_phantom", b"_0000000"),
                (b"callPhantom", b"call0000000"),
                (b"calledSelenium", b"called00000000"),
                (b"$wdc_", b"$000_"),
                (b"__lastWatir", b"__last00000"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_dom_automation {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"domAutomationController", b"dom00000000000000000000"),
                (b"domAutomation", b"dom0000000000"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.patch_headless_user_agent {
        let (next, count) =
            replace_literal_equal_len(&content, b"HeadlessChrome", b"Chrome        ");
        content = next;
        total += count;
    }
    if spec.scrub_k_automation_controlled {
        let (next, count) =
            replace_literal_equal_len(&content, b"kAutomationControlled", b"kNotControlled0000000");
        content = next;
        total += count;
    }
    if spec.scrub_enable_automation {
        let (next, count) =
            replace_literal_equal_len(&content, b"enable-automation", b"x-not-automation0");
        content = next;
        total += count;
    }
    if spec.scrub_cdp_serialization_markers {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"webdriver-active", b"browser-active00"),
                (b"AutomationControlled", b"NotControlled0000000"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.patch_cdp_runtime_isolate {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (
                    b"__puppeteer_evaluation_script__",
                    b"__user_client_script_executed__",
                ),
                (
                    b"__playwright_evaluation_script__",
                    b"__user_client_script_executed0__",
                ),
            ],
        );
        content = next;
        total += count;
    }
    if spec.patch_navigator_webdriver {
        let (next, count) = patch_navigator_webdriver_assignments(content);
        content = next;
        total += count;
    }
    if spec.neutralize_source_urls {
        let (next, count) = scrub_source_urls(content);
        content = next;
        total += count;
    }
    if spec.scrub_testing_brand_markers {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"Chrome for Testing", b"Google Chrome     "),
                (b"HeadlessChrome", b"Chrome        "),
                (b"HeadlessEdg", b"Edg        "),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_software_renderer_markers {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"Google SwiftShader", b"Google ANGLE GPU  "),
                (b"SwiftShader", b"ANGLE GPU  "),
                (b"Mesa OffScreen", b"ANGLE GPU     "),
                (b"llvmpipe", b"gpu_pipe"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_automation_bindings {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"__playwright__binding__", b"__user_client_binding__"),
                (b"__pwInitScripts", b"__uiInitScripts"),
                (b"_Selenium_IDE_Recorder", b"_Browser__IDE_Recorder"),
                (b"__lastWatirAlert", b"__last00000Alert"),
                (b"__lastWatirConfirm", b"__last00000Confirm"),
                (b"__lastWatirPrompt", b"__last00000Prompt"),
                (b"$chrome_asyncScriptInfo", b"$client_asyncScriptInfo"),
                (b"__$webdriverAsyncExecutor", b"__$000000000AsyncExecutor"),
                (b"callPhantom", b"call0000000"),
            ],
        );
        content = next;
        total += count;
    }
    if spec.scrub_debug_flag_markers {
        let (next, count) = replace_literal_pairs(
            content,
            &[
                (b"--enable-automation", b"--x-not-automation0"),
                (b"--test-type", b"--prod-type"),
                (b"--remote-debugging-port", b"--x-local-metrics-port0"),
                (b"--remote-debugging-pipe", b"--x-local-metrics-pipe0"),
            ],
        );
        content = next;
        total += count;
    }
    for rule in &spec.custom_rules {
        let (next, count) = replace_literal_equal_len(&content, rule.needle(), rule.replacement());
        content = next;
        total += count;
    }
    (content, total)
}

fn replace_literal_pairs(mut content: Vec<u8>, pairs: &[(&[u8], &[u8])]) -> (Vec<u8>, usize) {
    let mut total = 0usize;
    for &(needle, replacement) in pairs {
        let (next, count) = replace_literal_equal_len(&content, needle, replacement);
        content = next;
        total += count;
    }
    (content, total)
}

fn replace_literal_equal_len(
    content: &[u8],
    needle: &[u8],
    replacement: &[u8],
) -> (Vec<u8>, usize) {
    assert_eq!(
        needle.len(),
        replacement.len(),
        "replacement must match needle length"
    );
    let mut out = content.to_vec();
    let mut count = 0usize;
    let mut i = 0;
    while i + needle.len() <= out.len() {
        if &out[i..i + needle.len()] == needle {
            out[i..i + needle.len()].copy_from_slice(replacement);
            count += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    (out, count)
}

pub(super) fn expand_tilde(path: PathBuf) -> PathBuf {
    let s = path.display().to_string();
    if let Some(rest) = s.strip_prefix("~/") {
        dirs::home_dir().map(|home| home.join(rest)).unwrap_or(path)
    } else {
        path
    }
}

pub(super) fn scrub_cdc_property_assignments(mut content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE_ASSIGN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    static RE_OR: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let mut count = 0usize;

    let re_assign = RE_ASSIGN.get_or_init(|| {
        static_regex(r"window\.cdc_[a-zA-Z0-9]{22}_(Array|Promise|Symbol|Object|Proxy|JSON|Window|Document)\s*=\s*window\.(Array|Promise|Symbol|Object|Proxy|JSON|Window|Document);")
    });
    content = re_assign
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            vec![b' '; caps[0].len()]
        })
        .into_owned();

    let re_or = RE_OR.get_or_init(|| {
        static_regex(r"window\.cdc_[a-zA-Z0-9]{22}_(Array|Promise|Symbol|Object|Proxy|JSON|Window|Document)\s*\|\|")
    });
    content = re_or
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            vec![b' '; caps[0].len()]
        })
        .into_owned();
    (content, count)
}

pub(super) fn randomize_cdc_string_prefix(mut content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE_STMT: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    static RE_TOKEN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let mut count = 0usize;

    let re_stmt = RE_STMT.get_or_init(|| static_regex(r#"['\"]\$cdc_[a-zA-Z0-9]{22}_['\"];"#));
    content = re_stmt
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            let full = &caps[0];
            let quote = full[0];
            let inner_len = full.len().saturating_sub(3); // two quotes + semicolon
            let mut rng = rand::rng();
            let ran_len = rng.random_range(6..=inner_len.max(6));
            let chars: Vec<u8> = (0..ran_len)
                .map(|_| rng.random_range(b'a'..=b'z'))
                .collect();

            let mut out = Vec::with_capacity(full.len());
            out.push(quote);
            out.extend(chars);
            out.push(quote);
            out.push(b';');
            out.extend(std::iter::repeat_n(
                b'\n',
                inner_len.saturating_sub(ran_len),
            ));
            out
        })
        .into_owned();

    let re_token = RE_TOKEN.get_or_init(|| static_regex(r"\$cdc_[a-zA-Z0-9]{22}_"));
    content = re_token
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            let len = caps[0].len();
            let mut rng = rand::rng();
            let mut out = Vec::with_capacity(len);
            out.push(b'$');
            // Start with non-'c' letter so the replacement never re-matches `$cdc_`.
            out.push(rng.random_range(b'd'..=b'z'));
            for _ in 2..len.saturating_sub(1) {
                out.push(rng.random_range(b'a'..=b'z'));
            }
            if len > 2 {
                out.push(b'_');
            }
            out
        })
        .into_owned();
    (content, count)
}

pub(super) fn replace_cdc_blocks(content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| static_regex(r"\{window\.cdc.*?;\}"));
    let mut count = 0usize;
    let out = re
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            let mut out = b"{console.log(\"chromedriver is undetectable!\")}".to_vec();
            if out.len() < caps[0].len() {
                out.extend(vec![b' '; caps[0].len() - out.len()]);
            } else {
                out.truncate(caps[0].len());
            }
            out
        })
        .into_owned();
    (out, count)
}

fn scrub_chrome_version_strings(content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| static_regex(r"(?:Chrome|Edge)Driver/\d+\.\d+\.\d+\.\d+"));
    let mut count = 0usize;
    let out = re
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            vec![b' '; caps[0].len()]
        })
        .into_owned();
    (out, count)
}

fn patch_navigator_webdriver_assignments(content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| static_regex(r"(navigator\.webdriver\s*=\s*)(!0|true)"));
    let mut count = 0usize;
    let out = re
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            let full_len = caps[0].len();
            let prefix = &caps[1];
            let mut out = Vec::with_capacity(full_len);
            out.extend_from_slice(prefix);
            out.extend_from_slice(b"!1");
            out.resize(full_len, b' ');
            out
        })
        .into_owned();
    (out, count)
}

fn scrub_source_urls(content: Vec<u8>) -> (Vec<u8>, usize) {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        static_regex(r"//[#@]\s*sourceURL\s*=[^\n\r\x00]*(?:webdriver|cdc_|pptr:|puppeteer|playwright)[^\n\r\x00]*")
    });
    let mut count = 0usize;
    let out = re
        .replace_all(&content, |caps: &regex::bytes::Captures| {
            count += 1;
            vec![b' '; caps[0].len()]
        })
        .into_owned();
    (out, count)
}

/// Convenience one-shot patcher preserving the old API.
///
/// # Errors
///
/// Returns [`ErrorKind::Patcher`](crate::ErrorKind::Patcher) if patching `path` fails.
pub fn patch_chromedriver<P: AsRef<Path>>(path: P) -> Result<(), SeleniumBaseError> {
    ChromedriverPatcher::new(path).patch(EnginePatch::all())
}

/// Returns additional Chromium command-line flags that reduce engine-level
/// automation fingerprints. These complement the JS evasions applied at
/// runtime.
#[must_use]
pub fn engine_spoofing_args() -> Vec<String> {
    vec![
        "--disable-blink-features=AutomationControlled".to_owned(),
        "--disable-features=IsolateOrigins,site-per-process,PrivacySandboxSettings4,InterestFeedContentSuggestions,FedCm,WebRtcHideLocalIpsWithMdns".to_owned(),
        "--disable-component-extensions-with-background-pages".to_owned(),
        "--disable-background-networking".to_owned(),
        "--disable-background-timer-throttling".to_owned(),
        "--disable-backgrounding-occluded-windows".to_owned(),
        "--disable-renderer-backgrounding".to_owned(),
        "--disable-client-side-phishing-detection".to_owned(),
        "--disable-default-apps".to_owned(),
        "--disable-hang-monitor".to_owned(),
        "--disable-popup-blocking".to_owned(),
        "--disable-prompt-on-repost".to_owned(),
        "--disable-sync".to_owned(),
        "--disable-translate".to_owned(),
        "--metrics-recording-only".to_owned(),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        "--no-pings".to_owned(),
        "--password-store=basic".to_owned(),
        "--use-mock-keychain".to_owned(),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_owned(),
    ]
}

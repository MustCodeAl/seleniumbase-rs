//! Undetected ChromeDriver helpers: binary patching, CDC scrubbing, and detached
//! process spawning.

pub mod dprocess;
pub mod patcher;
/// Undetected-chrome JavaScript stealth scripts and CDP runtime overrides.
pub mod uc;

pub use dprocess::start_detached;
pub use patcher::{
    BinaryFormat, BinaryMarkerReport, BinaryPatchRule, ChromeBinaryPatcher, ChromedriverPatcher,
    EnginePatch, MarkerCounts, PatchPreset, patch_chromedriver,
};
pub use uc::{CLEAR_CDC_SCRIPT, UC_STEALTH_SCRIPT};
#[cfg(feature = "webdriver")]
pub use uc::{
    apply_uc_stealth, clear_cdc_properties, override_geolocation, override_timezone,
    override_user_agent,
};

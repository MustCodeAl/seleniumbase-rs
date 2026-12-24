//! Shared v0.18.0 schemas, option parsers, and security-header evaluation helpers.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::schema::{Prop, Schema};
use super::support::nonempty;
use super::tool::{Args, ToolError};
use crate::sb_cdp::{
    ColorScheme, MediaOptions, MediaType, PdfOptions, Permission, ReducedMotion,
    SecurityHeaderPolicy,
};

/// Whether a permission schema exposes an optional `origin` argument.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum OriginScope {
    #[expect(dead_code, reason = "kept for symmetric origin-scope modeling")]
    SessionOnly,
    WithOrigin,
}

/// Appends optional PDF layout and range properties to a tool schema.
#[must_use]
pub(crate) fn add_pdf_schema_props(schema: Schema) -> Schema {
    schema
        .optional(
            "landscape",
            Prop::boolean("Print in landscape orientation").default(false),
        )
        .optional(
            "print_background",
            Prop::boolean("Render CSS background colors and images").default(true),
        )
        .optional(
            "scale",
            Prop::number("Webpage rendering scale factor (0.1 to 2.0)").min(0.1),
        )
        .optional(
            "paper_width",
            Prop::number("Paper width in inches (default 8.5)").min(0.1),
        )
        .optional(
            "paper_height",
            Prop::number("Paper height in inches (default 11.0)").min(0.1),
        )
        .optional("margin_top", Prop::number("Top margin in inches").min(0.0))
        .optional(
            "margin_bottom",
            Prop::number("Bottom margin in inches").min(0.0),
        )
        .optional(
            "margin_left",
            Prop::number("Left margin in inches").min(0.0),
        )
        .optional(
            "margin_right",
            Prop::number("Right margin in inches").min(0.0),
        )
        .optional(
            "page_ranges",
            Prop::string("Paper ranges to print, such as \"1-5, 8\""),
        )
}

const PDF_ARG_NAMES: [&str; 10] = [
    "landscape",
    "print_background",
    "scale",
    "paper_width",
    "paper_height",
    "margin_top",
    "margin_bottom",
    "margin_left",
    "margin_right",
    "page_ranges",
];

fn positive_f64(args: &Args, name: &str) -> Result<Option<f64>, ToolError> {
    let Some(value) = args.opt_f64(name)? else {
        return Ok(None);
    };
    if value <= 0.0 {
        return Err(ToolError::invalid(name, "must be positive"));
    }
    Ok(Some(value))
}

fn non_negative_f64(args: &Args, name: &str) -> Result<Option<f64>, ToolError> {
    let Some(value) = args.opt_f64(name)? else {
        return Ok(None);
    };
    if value < 0.0 {
        return Err(ToolError::invalid(name, "must be non-negative"));
    }
    Ok(Some(value))
}

/// Parses optional PDF arguments into [`PdfOptions`], returning `None` when none were provided.
pub(crate) fn parse_pdf_options(args: &Args) -> Result<Option<PdfOptions>, ToolError> {
    if !PDF_ARG_NAMES.iter().any(|name| args.value(name).is_some()) {
        return Ok(None);
    }
    let mut opts = PdfOptions::new();
    if args.bool_or("landscape", /* default = */ false)? {
        opts = opts.landscape();
    }
    if !args.bool_or("print_background", /* default = */ true)? {
        opts = opts.omit_background();
    }
    if let Some(scale) = args.opt_f64("scale")? {
        if !(0.1..=2.0).contains(&scale) {
            return Err(ToolError::invalid("scale", "must be between 0.1 and 2.0"));
        }
        opts = opts.scale(scale);
    }
    if let Some(w) = positive_f64(args, "paper_width")? {
        opts = opts.paper_width(w);
    }
    if let Some(h) = positive_f64(args, "paper_height")? {
        opts = opts.paper_height(h);
    }
    if let Some(m) = non_negative_f64(args, "margin_top")? {
        opts = opts.margin_top(m);
    }
    if let Some(m) = non_negative_f64(args, "margin_bottom")? {
        opts = opts.margin_bottom(m);
    }
    if let Some(m) = non_negative_f64(args, "margin_left")? {
        opts = opts.margin_left(m);
    }
    if let Some(m) = non_negative_f64(args, "margin_right")? {
        opts = opts.margin_right(m);
    }
    if let Some(ranges) = nonempty(args, "page_ranges")? {
        opts = opts.page_ranges(ranges);
    }
    Ok(Some(opts))
}

/// Converts [`PdfOptions`] into CDP `Page.printToPDF` parameters.
#[must_use]
pub(crate) fn pdf_options_to_cdp_params(options: &PdfOptions) -> Value {
    let mut params = Map::new();
    params.insert("landscape".to_owned(), Value::Bool(options.landscape));
    params.insert(
        "printBackground".to_owned(),
        Value::Bool(options.print_background),
    );
    for (key, value) in [
        ("scale", options.scale),
        ("paperWidth", options.paper_width),
        ("paperHeight", options.paper_height),
        ("marginTop", options.margin_top),
        ("marginBottom", options.margin_bottom),
        ("marginLeft", options.margin_left),
        ("marginRight", options.margin_right),
    ] {
        if let Some(num) = value {
            params.insert(key.to_owned(), json!(num));
        }
    }
    if let Some(ranges) = &options.page_ranges {
        params.insert("pageRanges".to_owned(), json!(ranges));
    }
    Value::Object(params)
}

#[must_use]
pub(crate) fn security_headers_schema() -> Schema {
    Schema::new().optional(
        "policy",
        Prop::choice(&["baseline", "strict"], "Header policy to evaluate").default("baseline"),
    )
}

#[must_use]
pub(crate) fn media_schema() -> Schema {
    Schema::new()
        .optional(
            "media",
            Prop::choice(&["screen", "print"], "CSS media type (omit to leave/clear)"),
        )
        .optional(
            "color_scheme",
            Prop::choice(
                &["light", "dark", "no_preference"],
                "Emulated prefers-color-scheme value",
            ),
        )
        .optional(
            "reduced_motion",
            Prop::choice(
                &["reduce", "no_preference"],
                "Emulated prefers-reduced-motion value",
            ),
        )
}

#[must_use]
pub(crate) fn network_state_schema() -> Schema {
    Schema::new().required(
        "state",
        Prop::choice(&["online", "offline"], "Target network connectivity state"),
    )
}

#[must_use]
pub(crate) fn permissions_schema(scope: OriginScope) -> Schema {
    let schema = Schema::new().required(
        "permissions",
        Prop::string_array(
            "Permissions to grant (e.g. geolocation, notifications, microphone, camera, \
             clipboard, background_sync, idle_detection, or \"all\")",
        ),
    );
    match scope {
        OriginScope::WithOrigin => schema.optional(
            "origin",
            Prop::string("Origin to scope the permission grant to (omit for browser-wide)"),
        ),
        OriginScope::SessionOnly => schema,
    }
}

#[must_use]
pub(crate) fn har_start_schema() -> Schema {
    Schema::new().optional(
        "include_content",
        Prop::boolean("Capture response bodies in the HAR recording").default(false),
    )
}

#[must_use]
pub(crate) fn har_stop_schema() -> Schema {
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
        .optional("folder", Prop::string("Sub-folder of the output directory"))
}

/// Evaluates `headers` against the `"baseline"` or `"strict"` [`SecurityHeaderPolicy`].
#[must_use]
pub(crate) fn evaluate_security_headers(
    url: &str,
    headers: &BTreeMap<String, String>,
    policy_name: &str,
) -> Value {
    let normalized: BTreeMap<String, String> = headers
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
        .collect();
    let policy = if policy_name == "strict" {
        SecurityHeaderPolicy::strict()
    } else {
        SecurityHeaderPolicy::baseline()
    };
    let rules: &[(&str, Option<&str>)] = if policy_name == "strict" {
        &[
            ("content-security-policy", None),
            ("strict-transport-security", None),
            ("x-frame-options", None),
            ("x-content-type-options", Some("nosniff")),
            ("referrer-policy", None),
            ("permissions-policy", None),
        ]
    } else {
        &[
            ("content-security-policy", None),
            ("x-frame-options", None),
            ("x-content-type-options", Some("nosniff")),
        ]
    };
    let findings: Vec<Value> = rules
        .iter()
        .filter_map(|(name, expected)| match normalized.get(*name) {
            None => Some(json!({
                "header": name,
                "expected": expected.unwrap_or("present"),
                "actual": Value::Null,
                "message": format!("missing required header '{name}'"),
            })),
            Some(actual) if actual.trim().is_empty() => Some(json!({
                "header": name,
                "expected": expected.unwrap_or("non-empty"),
                "actual": actual,
                "message": format!("header '{name}' is empty"),
            })),
            Some(actual) => expected
                .filter(|sub| !actual.to_ascii_lowercase().contains(sub))
                .map(|sub| {
                    json!({
                        "header": name,
                        "expected": sub,
                        "actual": actual,
                        "message": format!("header '{name}' = '{actual}' does not contain '{sub}'"),
                    })
                }),
        })
        .collect();
    let passed = policy.check(url, &normalized).is_ok();
    json!({
        "url": url,
        "policy": policy_name,
        "passed": passed,
        "headers": normalized,
        "findings": findings,
    })
}

/// Parses `media`, `color_scheme`, and `reduced_motion` arguments into [`MediaOptions`].
pub(crate) fn parse_media_options(args: &Args) -> Result<MediaOptions, ToolError> {
    let mut opts = MediaOptions::new();
    if args.value("media").is_some() {
        let media = args.choice("media", &["screen", "print"], "screen")?;
        opts = opts.media(if media == "print" {
            MediaType::Print
        } else {
            MediaType::Screen
        });
    }
    if args.value("color_scheme").is_some() {
        let scheme = args.choice("color_scheme", &["light", "dark", "no_preference"], "light")?;
        opts = opts.color_scheme(match scheme {
            "dark" => ColorScheme::Dark,
            "light" => ColorScheme::Light,
            _ => ColorScheme::NoPreference,
        });
    }
    if args.value("reduced_motion").is_some() {
        let motion = args.choice("reduced_motion", &["reduce", "no_preference"], "reduce")?;
        opts = opts.reduced_motion(if motion == "reduce" {
            ReducedMotion::Reduce
        } else {
            ReducedMotion::NoPreference
        });
    }
    Ok(opts)
}

fn parse_permission_name(raw: &str) -> Option<Permission> {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "geolocation" => Some(Permission::Geolocation),
        "notifications" => Some(Permission::Notifications),
        "microphone" | "audiocapture" => Some(Permission::Microphone),
        "camera" | "videocapture" => Some(Permission::Camera),
        "clipboard" | "clipboardreadwrite" | "clipboard_read_write" => Some(Permission::Clipboard),
        "midi" => Some(Permission::Midi),
        "sensors" => Some(Permission::Sensors),
        "background_sync" | "backgroundsync" => Some(Permission::BackgroundSync),
        "background_fetch" | "backgroundfetch" => Some(Permission::BackgroundFetch),
        "clipboard_sanitized_write" | "clipboardsanitizedwrite" => {
            Some(Permission::ClipboardSanitizedWrite)
        }
        "display_capture" | "displaycapture" => Some(Permission::DisplayCapture),
        "durable_storage" | "durablestorage" => Some(Permission::DurableStorage),
        "idle_detection" | "idledetection" => Some(Permission::IdleDetection),
        "local_fonts" | "localfonts" => Some(Permission::LocalFonts),
        "midi_sysex" | "midisysex" => Some(Permission::MidiSysex),
        "nfc" => Some(Permission::Nfc),
        "payment_handler" | "paymenthandler" => Some(Permission::PaymentHandler),
        "periodic_background_sync" | "periodicbackgroundsync" => {
            Some(Permission::PeriodicBackgroundSync)
        }
        "storage_access" | "storageaccess" => Some(Permission::StorageAccess),
        "top_level_storage_access" | "toplevelstorageaccess" => {
            Some(Permission::TopLevelStorageAccess)
        }
        "wake_lock_screen" | "wakelockscreen" => Some(Permission::WakeLockScreen),
        "wake_lock_system" | "wakelocksystem" => Some(Permission::WakeLockSystem),
        "window_management" | "windowmanagement" => Some(Permission::WindowManagement),
        _ => None,
    }
}

/// Parses a required `permissions` string array into [`Permission`] values.
pub(crate) fn parse_permissions(args: &Args) -> Result<Vec<Permission>, ToolError> {
    let Some(items) = args.value("permissions").and_then(Value::as_array) else {
        return Err(ToolError::invalid(
            "permissions",
            "expected a non-empty array of permission names",
        ));
    };
    if items.is_empty() {
        return Err(ToolError::invalid(
            "permissions",
            "give at least one permission name, or \"all\"",
        ));
    }
    let mut out = Vec::new();
    for item in items {
        let Some(name) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(ToolError::invalid(
                "permissions",
                "each permission must be a non-empty string",
            ));
        };
        if name.eq_ignore_ascii_case("all") {
            return Ok(Permission::ALL.to_vec());
        }
        let parsed = parse_permission_name(name).ok_or_else(|| {
            ToolError::invalid(
                "permissions",
                format!(
                    "unknown permission {name:?}; expected geolocation, notifications, microphone, \
                     camera, clipboard, midi, sensors, background_sync, background_fetch, \
                     clipboard_sanitized_write, display_capture, durable_storage, idle_detection, \
                     local_fonts, midi_sysex, nfc, payment_handler, periodic_background_sync, \
                     storage_access, top_level_storage_access, wake_lock_screen, wake_lock_system, \
                     window_management, or all"
                ),
            )
        })?;
        if !out.contains(&parsed) {
            out.push(parsed);
        }
    }
    Ok(out)
}

use std::borrow::Cow;

use super::super::emit::{Line, rust_str};
use super::super::parser::{Arg, Expr};
use super::Translator;
use super::tables::{
    Args, EmitTarget, Ev, Obj, TResult, Ty, check_options, code, lines_as_code, option,
};

/// Whether viewport-related options (`isMobile`, `hasTouch`, `deviceScaleFactor`) were already handled by `viewport`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewportMode {
    Separate,
    Embedded,
}

impl Translator<'_> {
    /// Translates `page.setExtraHTTPHeaders(...)` or `context.setExtraHTTPHeaders(...)`.
    pub(super) fn set_extra_http_headers(
        &mut self,
        args: &Args<'_>,
        target: EmitTarget,
    ) -> TResult<Ev> {
        let headers = args.need(0, "the headers")?;
        let line = self.headers_line(headers)?;
        Ok(self.emit_or_defer(vec![Line::Code(line)], target))
    }

    fn headers_line(&mut self, expr: &Expr) -> TResult<String> {
        let Expr::Object(entries) = expr else {
            return Err("headers that are not an object literal are not converted".to_owned());
        };
        if entries.is_empty() {
            return Ok(
                "page.set_extra_http_headers(std::iter::empty::<(&str, &str)>()).await?;"
                    .to_owned(),
            );
        }
        let mut pairs = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            if key == "..." {
                return Err("spread headers are not converted".to_owned());
            }
            let val = self.owned_string_arg(value)?;
            pairs.push(format!("({}, {val})", rust_str(key)));
        }
        Ok(format!(
            "page.set_extra_http_headers([{}]).await?;",
            pairs.join(", ")
        ))
    }

    /// Translates `browser.newContext({...})`.
    pub(super) fn browser_new_context(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let options = Args::new(args)?.options(0)?;
        if !options.is_empty() {
            let lines = self.apply_context_options(name, &options)?;
            if !lines.is_empty() {
                self.pending_page_setup.extend(lines);
            }
        }
        Ok(Ev::Object(Obj::Context))
    }

    /// Translates `context.*` calls cleanly (buffering before `newPage()` if needed).
    pub(super) fn context_method(&mut self, name: &str, args: &[Arg]) -> TResult<Ev> {
        let parsed = Args::new(args)?;
        match name {
            "addCookies" => match parsed.need(0, "the cookies")? {
                Expr::Array(items) => self.cookies(items, EmitTarget::ContextSetup),
                _ => Err("cookies that are not an array literal are not converted".to_owned()),
            },
            "clearCookies" if self.page_bound => {
                Ok(code("page.cookies().clear().await?;".to_owned()))
            }
            "clearCookies" => Ok(self.emit_or_defer(
                vec![Line::Code("page.cookies().clear().await?;".to_owned())],
                EmitTarget::ContextSetup,
            )),
            "cookies" => Ok(Ev::Value(
                "page.cookies().all().await?".to_owned(),
                Ty::Json,
            )),
            "setOffline" => {
                let ev = self.page_set_offline(&parsed)?;
                Ok(self.defer_if_lines(ev, EmitTarget::ContextSetup))
            }
            "addInitScript" => {
                let ev = self.page_add_init_script(name, &parsed)?;
                Ok(self.defer_if_lines(ev, EmitTarget::ContextSetup))
            }
            "setExtraHTTPHeaders" => self.set_extra_http_headers(&parsed, EmitTarget::ContextSetup),
            "setGeolocation" => {
                let ev = self.page_set_geolocation(&parsed)?;
                Ok(self.defer_if_lines(ev, EmitTarget::ContextSetup))
            }
            "grantPermissions" => self.context_grant_permissions(&parsed, EmitTarget::ContextSetup),
            "clearPermissions" => Ok(self.emit_or_defer(
                vec![Line::Code("browser.reset_permissions().await?;".to_owned())],
                EmitTarget::ContextSetup,
            )),
            "setDefaultTimeout" | "setDefaultNavigationTimeout" => {
                let ms = self.whole_number(parsed.need(0, "the timeout")?, "the timeout")?;
                let line = Line::Code(format!(
                    "let page = page.with_timeout(std::time::Duration::from_millis({ms}));"
                ));
                Ok(self.emit_or_defer(vec![line], EmitTarget::ContextSetup))
            }
            "route" => self.page_route(&parsed, EmitTarget::ContextSetup),
            "routeFromHAR" | "routeFromHar" => {
                let ev = self.page_route_from_har(name, &parsed)?;
                Ok(self.defer_if_lines(ev, EmitTarget::ContextSetup))
            }
            _ => Err(format!("`context.{name}()` is not converted")),
        }
    }

    fn defer_if_lines(&mut self, ev: Ev, target: EmitTarget) -> Ev {
        match ev {
            Ev::Lines(lines) => self.emit_or_defer(lines, target),
            other => other,
        }
    }

    /// Translates `test.use({ ... })` inside a Playwright group setup.
    pub(super) fn test_use(&mut self, args: &[Arg]) -> TResult<Ev> {
        let options = Args::new(args)?.options(0)?;
        let lines = self.apply_context_options("test.use", &options)?;
        Ok(Ev::Lines(lines))
    }

    fn context_grant_permissions(&mut self, args: &Args<'_>, target: EmitTarget) -> TResult<Ev> {
        let perms_expr = args.need(0, "the permissions")?;
        let options = args.options(1)?;
        check_options("grantPermissions", &options, &["origin"])?;
        let origin = option(&options, "origin")
            .map(|expr| self.text(expr))
            .transpose()?;
        let line = self.grant_permissions_line(perms_expr, origin.as_deref())?;
        Ok(self.emit_or_defer(vec![Line::Code(line)], target))
    }

    fn grant_permissions_line(
        &mut self,
        perms_expr: &Expr,
        origin: Option<&str>,
    ) -> TResult<String> {
        let Expr::Array(items) = perms_expr else {
            return Err("permissions that are not an array literal are not converted".to_owned());
        };
        let mut variants = Vec::with_capacity(items.len());
        for item in items {
            let name = self.literal_text(item, "permission name")?;
            let variant = permission_variant(&name)
                .ok_or_else(|| format!("the permission {name:?} is not converted"))?;
            self.needs.sb_cdp.insert("Permission");
            variants.push(format!("Permission::{variant}"));
        }
        let slice = variants.join(", ");
        Ok(match origin {
            Some(origin_str) => {
                format!("browser.grant_permissions_for({origin_str}, &[{slice}]).await?;")
            }
            None => format!("browser.grant_permissions(&[{slice}]).await?;"),
        })
    }

    fn apply_context_options(
        &mut self,
        caller: &str,
        options: &[(Cow<'_, str>, &Expr)],
    ) -> TResult<Vec<Line>> {
        let mut out = Vec::new();
        let (line, start, end) = self.current;
        let viewport_mode = if option(options, "viewport").is_some() {
            ViewportMode::Embedded
        } else {
            ViewportMode::Separate
        };
        for (key, value) in options {
            let translated =
                self.translate_context_option(caller, key.as_ref(), value, options, viewport_mode);
            match translated {
                Ok(lines) => out.extend(lines),
                Err(reason) => out.push(self.todo_line(line, start, end, &reason)),
            }
        }
        Ok(out)
    }

    fn translate_context_option(
        &mut self,
        caller: &str,
        key: &str,
        value: &Expr,
        all_options: &[(Cow<'_, str>, &Expr)],
        viewport_mode: ViewportMode,
    ) -> TResult<Vec<Line>> {
        match key {
            "viewport" => {
                if matches!(value, Expr::Null | Expr::Undefined) {
                    return Ok(Vec::new());
                }
                let Expr::Object(entries) = value else {
                    return Err(format!(
                        "a dynamic `viewport` of `{caller}()` is not converted"
                    ));
                };
                let mut merged = entries.clone();
                for extra in ["deviceScaleFactor", "isMobile", "hasTouch"] {
                    if !merged.iter().any(|(k, _)| k == extra)
                        && let Some(expr) = option(all_options, extra)
                    {
                        merged.push((extra.to_owned(), (*expr).clone()));
                    }
                }
                self.viewport_entries(caller, &merged)
            }
            "deviceScaleFactor" | "isMobile" | "hasTouch"
                if viewport_mode == ViewportMode::Embedded =>
            {
                Ok(Vec::new())
            }
            "userAgent" => {
                let ua = self.text(value)?;
                Ok(vec![Line::Code(format!(
                    "page.emulation().user_agent({ua}, None).await?;"
                ))])
            }
            "geolocation" => {
                let Expr::Object(entries) = value else {
                    return Err(format!(
                        "a dynamic `geolocation` of `{caller}()` is not converted"
                    ));
                };
                let raw_args = [Arg::Pos(Expr::Object(entries.clone()))];
                let args = Args::new(&raw_args)?;
                match self.page_set_geolocation(&args)? {
                    Ev::Lines(lines) => Ok(lines),
                    _ => Ok(Vec::new()),
                }
            }
            "timezoneId" => {
                let tz = self.text(value)?;
                Ok(vec![Line::Code(format!(
                    "page.emulation().timezone({tz}).await?;"
                ))])
            }
            "locale" => {
                let locale = self.text(value)?;
                Ok(vec![Line::Code(format!(
                    "page.emulation().locale({locale}).await?;"
                ))])
            }
            "colorScheme" => {
                let variant = self.color_scheme_variant(caller, value)?;
                self.needs.sb_cdp.insert("ColorScheme");
                Ok(vec![Line::Code(format!(
                    "page.emulation().color_scheme(ColorScheme::{variant}).await?;"
                ))])
            }
            "reducedMotion" => {
                let variant = self.reduced_motion_variant(caller, value)?;
                self.needs.sb_cdp.insert("MediaOptions");
                self.needs.sb_cdp.insert("ReducedMotion");
                Ok(vec![Line::Code(format!(
                    "page.emulation().media(&MediaOptions::new().reduced_motion(ReducedMotion::{variant})).await?;"
                ))])
            }
            "offline" => {
                let offline = self.boolean(value)?;
                let method = if offline { "go_offline" } else { "go_online" };
                Ok(vec![Line::Code(format!(
                    "page.emulation().{method}().await?;"
                ))])
            }
            "permissions" => Ok(vec![Line::Code(self.grant_permissions_line(value, None)?)]),
            "extraHTTPHeaders" => Ok(vec![Line::Code(self.headers_line(value)?)]),
            other => Err(format!(
                "the `{other}` option of `{caller}()` is not converted"
            )),
        }
    }

    fn viewport_entries(&mut self, name: &str, entries: &[(String, Expr)]) -> TResult<Vec<Line>> {
        let arg = Expr::Object(entries.to_vec());
        let raw_args = [Arg::Pos(arg)];
        let args = Args::new(&raw_args)?;
        match self.page_viewport(name, &args)? {
            Ev::Lines(lines) => Ok(lines),
            _ => Ok(Vec::new()),
        }
    }

    /// Recorder helper returning emitted Rust code lines for `setViewport`.
    pub(in crate::utilities::importer) fn recorder_viewport(
        &mut self,
        entries: &[(String, Expr)],
    ) -> TResult<Vec<String>> {
        Ok(lines_as_code(
            self.viewport_entries("setViewport", entries)?,
        ))
    }
}

fn permission_variant(name: &str) -> Option<&'static str> {
    match name {
        "geolocation" => Some("Geolocation"),
        "notifications" => Some("Notifications"),
        "microphone" | "audioCapture" => Some("Microphone"),
        "camera" | "videoCapture" => Some("Camera"),
        "clipboard-read" | "clipboard-write" => Some("Clipboard"),
        "clipboard-sanitized-write" => Some("ClipboardSanitizedWrite"),
        "midi" => Some("Midi"),
        "midi-sysex" => Some("MidiSysex"),
        "sensors" | "accelerometer" | "gyroscope" | "magnetometer" | "ambient-light-sensor" => {
            Some("Sensors")
        }
        "background-sync" => Some("BackgroundSync"),
        "background-fetch" => Some("BackgroundFetch"),
        "display-capture" => Some("DisplayCapture"),
        "durable-storage" => Some("DurableStorage"),
        "idle-detection" => Some("IdleDetection"),
        "local-fonts" => Some("LocalFonts"),
        "nfc" => Some("Nfc"),
        "payment-handler" => Some("PaymentHandler"),
        "periodic-background-sync" => Some("PeriodicBackgroundSync"),
        "storage-access" => Some("StorageAccess"),
        "top-level-storage-access" => Some("TopLevelStorageAccess"),
        "wake-lock-screen" => Some("WakeLockScreen"),
        "wake-lock-system" => Some("WakeLockSystem"),
        "window-management" => Some("WindowManagement"),
        _ => None,
    }
}

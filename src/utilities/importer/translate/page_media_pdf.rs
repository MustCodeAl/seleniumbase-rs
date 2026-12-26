use std::borrow::Cow;
use std::fmt::Write as _;

use super::super::emit::float;
use super::super::parser::Expr;
use super::Translator;
use super::tables::{Args, Ev, Lit, TResult, check_options, code, option};

impl Translator<'_> {
    /// Translates `page.screenshot(...)` and `locator.screenshot(...)`.
    pub(super) fn page_or_locator_screenshot(
        &mut self,
        base: &str,
        args: &Args<'_>,
    ) -> TResult<Ev> {
        let options = args.options(0)?;
        if base != "page" {
            check_options("screenshot", &options, &["path", "timeout", "animations"])?;
            let call = format!("{base}.screenshot().await?");
            return self.write_bytes_or_call(option(&options, "path"), &call);
        }
        check_options(
            "screenshot",
            &options,
            &[
                "path",
                "fullPage",
                "type",
                "format",
                "quality",
                "omitBackground",
                "clip",
                "timeout",
                "animations",
            ],
        )?;
        let full_page = option(&options, "fullPage")
            .map(|value| self.boolean(value))
            .transpose()?
            .unwrap_or(false);
        let format_variant = option(&options, "type")
            .or_else(|| option(&options, "format"))
            .map(|value| self.image_format_variant(value))
            .transpose()?;
        let quality = option(&options, "quality")
            .map(|value| self.screenshot_quality(value))
            .transpose()?;
        let omit_bg = option(&options, "omitBackground")
            .map(|value| self.boolean(value))
            .transpose()?
            .unwrap_or(false);
        let clip_expr = option(&options, "clip")
            .map(|value| self.rect_literal(value))
            .transpose()?;

        let custom_options =
            format_variant.is_some() || quality.is_some() || omit_bg || clip_expr.is_some();
        let call = if !custom_options {
            if full_page {
                "page.full_page_screenshot().await?".to_owned()
            } else {
                "page.screenshot().await?".to_owned()
            }
        } else {
            self.needs.sb_cdp.insert("ScreenshotOptions");
            let mut opts = "ScreenshotOptions::new()".to_owned();
            if let Some(format) = format_variant {
                self.needs.sb_cdp.insert("ImageFormat");
                let _ = write!(opts, ".format(ImageFormat::{format})");
            }
            if let Some(q) = quality {
                let _ = write!(opts, ".quality({q})");
            }
            if full_page {
                opts.push_str(".full_page()");
            }
            if let Some(clip) = clip_expr {
                self.needs.sb_cdp.insert("Rect");
                let _ = write!(opts, ".clip({clip})");
            }
            if omit_bg {
                opts.push_str(".omit_background()");
            }
            format!("page.screenshot_with(&{opts}).await?")
        };
        self.write_bytes_or_call(option(&options, "path"), &call)
    }

    fn write_bytes_or_call(&mut self, path: Option<&Expr>, call: &str) -> TResult<Ev> {
        match path {
            Some(path_expr) => {
                let path = self.text(path_expr)?;
                Ok(code(format!("std::fs::write({path}, {call})?;")))
            }
            None => Ok(code(format!("{call};"))),
        }
    }

    fn image_format_variant(&mut self, expr: &Expr) -> TResult<&'static str> {
        match self.literal_text(expr, "screenshot format")?.as_str() {
            "png" => Ok("Png"),
            "jpeg" | "jpg" => Ok("Jpeg"),
            "webp" => Ok("Webp"),
            other => Err(format!("the screenshot format {other:?} is not converted")),
        }
    }

    fn screenshot_quality(&mut self, expr: &Expr) -> TResult<u8> {
        let q = self.whole_number(expr, "screenshot quality")?;
        u8::try_from(q)
            .ok()
            .filter(|&val| val <= 100)
            .ok_or_else(|| format!("screenshot quality {q} must be between 0 and 100"))
    }

    fn rect_literal(&mut self, expr: &Expr) -> TResult<String> {
        let Expr::Object(entries) = expr else {
            return Err(
                "a screenshot `clip` that is not an object literal is not converted".to_owned(),
            );
        };
        for (key, _) in entries {
            if !matches!(key.as_str(), "x" | "y" | "width" | "height") {
                return Err(format!(
                    "the `{key}` field of screenshot `clip` is not converted"
                ));
            }
        }
        let coord = |this: &mut Self, key: &str| -> TResult<String> {
            let val = entries
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .ok_or_else(|| format!("screenshot `clip` is missing `{key}`"))?;
            let num = this.number(val)?;
            float(num).ok_or_else(|| format!("screenshot `clip.{key}` is not finite"))
        };
        let x = coord(self, "x")?;
        let y = coord(self, "y")?;
        let w = coord(self, "width")?;
        let h = coord(self, "height")?;
        Ok(format!(
            "Rect {{ x: {x}, y: {y}, width: {w}, height: {h} }}"
        ))
    }

    /// Translates `page.pdf(...)`.
    pub(super) fn page_pdf(&mut self, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(
            "pdf",
            &options,
            &[
                "path",
                "landscape",
                "printBackground",
                "scale",
                "width",
                "height",
                "format",
                "margin",
                "pageRanges",
                "headerTemplate",
                "footerTemplate",
                "displayHeaderFooter",
                "preferCSSPageSize",
            ],
        )?;
        let mut builders = String::new();
        self.append_pdf_layout(&options, &mut builders)?;
        self.append_pdf_margins(&options, &mut builders)?;
        self.append_pdf_templates(&options, &mut builders)?;

        let call = if builders.is_empty() {
            "page.pdf().await?".to_owned()
        } else {
            self.needs.sb_cdp.insert("PdfOptions");
            format!("page.pdf_with(&PdfOptions::new(){builders}).await?")
        };
        self.write_bytes_or_call(option(&options, "path"), &call)
    }

    fn append_pdf_layout(
        &mut self,
        options: &[(Cow<'_, str>, &Expr)],
        out: &mut String,
    ) -> TResult<()> {
        if let Some(landscape) = option(options, "landscape")
            && self.boolean(landscape)?
        {
            out.push_str(".landscape()");
        }
        if let Some(print_bg) = option(options, "printBackground")
            && !self.boolean(print_bg)?
        {
            out.push_str(".omit_background()");
        }
        if let Some(scale_expr) = option(options, "scale") {
            let scale = self.number(scale_expr)?;
            let scale_lit = float(scale).ok_or("a PDF scale that is not finite")?;
            let _ = write!(out, ".scale({scale_lit})");
        }
        if let Some(format_expr) = option(options, "format") {
            let name = self.literal_text(format_expr, "PDF format")?;
            let (w, h) = paper_format_inches(&name)?;
            let _ = write!(out, ".paper_width({w}).paper_height({h})");
        }
        if let Some(width_expr) = option(options, "width") {
            let inches = self.dimension_inches(width_expr, "PDF width")?;
            let _ = write!(out, ".paper_width({inches})");
        }
        if let Some(height_expr) = option(options, "height") {
            let inches = self.dimension_inches(height_expr, "PDF height")?;
            let _ = write!(out, ".paper_height({inches})");
        }
        Ok(())
    }

    fn append_pdf_margins(
        &mut self,
        options: &[(Cow<'_, str>, &Expr)],
        out: &mut String,
    ) -> TResult<()> {
        let Some(margin_expr) = option(options, "margin") else {
            return Ok(());
        };
        let Expr::Object(entries) = margin_expr else {
            return Err("a PDF `margin` that is not an object literal is not converted".to_owned());
        };
        for (key, value) in entries {
            let method = match key.as_str() {
                "top" => "margin_top",
                "bottom" => "margin_bottom",
                "left" => "margin_left",
                "right" => "margin_right",
                other => return Err(format!("the PDF margin `{other}` is not converted")),
            };
            let inches = self.dimension_inches(value, "PDF margin")?;
            let _ = write!(out, ".{method}({inches})");
        }
        Ok(())
    }

    fn append_pdf_templates(
        &mut self,
        options: &[(Cow<'_, str>, &Expr)],
        out: &mut String,
    ) -> TResult<()> {
        if let Some(display_hf) = option(options, "displayHeaderFooter") {
            let _ = self.boolean(display_hf)?;
        }
        if let Some(prefer_css) = option(options, "preferCSSPageSize") {
            let _ = self.boolean(prefer_css)?;
        }
        if let Some(ranges) = option(options, "pageRanges") {
            let ranges = self.text(ranges)?;
            let _ = write!(out, ".page_ranges({ranges})");
        }
        if let Some(header) = option(options, "headerTemplate") {
            let header = self.text(header)?;
            let _ = write!(out, ".header_template({header})");
        }
        if let Some(footer) = option(options, "footerTemplate") {
            let footer = self.text(footer)?;
            let _ = write!(out, ".footer_template({footer})");
        }
        Ok(())
    }

    fn dimension_inches(&mut self, expr: &Expr, what: &str) -> TResult<String> {
        let inches = match self.eval(expr)? {
            Ev::Lit(Lit::Num(px)) => px / 96.0,
            Ev::Lit(Lit::Str(raw)) => parse_css_dimension_inches(&raw)
                .ok_or_else(|| format!("the {what} {raw:?} is not a supported dimension"))?,
            _ => return Err(format!("a dynamic {what} is not converted")),
        };
        if !inches.is_finite() || inches < 0.0 {
            return Err(format!("the {what} must be non-negative"));
        }
        float(inches).ok_or_else(|| format!("the {what} is not finite"))
    }

    /// Translates Puppeteer `page.emulateMediaType('print' | 'screen' | null)`.
    pub(super) fn page_emulate_media_type(&mut self, args: &Args<'_>) -> TResult<Ev> {
        if args.pos.len() != 1 || !args.kw.is_empty() {
            return Err("`emulateMediaType()` expects a single media type or null".to_owned());
        }
        let expr = args.need(0, "the media type")?;
        self.needs.sb_cdp.insert("MediaOptions");
        match self.media_type_variant("emulateMediaType", expr)? {
            Some(variant) => {
                self.needs.sb_cdp.insert("MediaType");
                Ok(code(format!(
                    "page.emulation().media(&MediaOptions::new().media(MediaType::{variant})).await?;"
                )))
            }
            None => Ok(code(
                "page.emulation().media(&MediaOptions::new()).await?;".to_owned(),
            )),
        }
    }

    /// Translates `page.emulateMedia(...)` using `MediaOptions` or `color_scheme`.
    pub(super) fn page_emulate_media(&mut self, name: &str, args: &Args<'_>) -> TResult<Ev> {
        let options = args.options(0)?;
        check_options(name, &options, &["colorScheme", "media", "reducedMotion"])?;
        if options.len() == 1
            && let Some(expr) = option(&options, "colorScheme")
        {
            let variant = self.color_scheme_variant(name, expr)?;
            self.needs.sb_cdp.insert("ColorScheme");
            return Ok(code(format!(
                "page.emulation().color_scheme(ColorScheme::{variant}).await?;"
            )));
        }
        let mut builders = String::new();
        if let Some(media_expr) = option(&options, "media")
            && let Some(variant) = self.media_type_variant(name, media_expr)?
        {
            self.needs.sb_cdp.insert("MediaType");
            let _ = write!(builders, ".media(MediaType::{variant})");
        }
        if let Some(scheme_expr) = option(&options, "colorScheme") {
            let variant = self.color_scheme_variant(name, scheme_expr)?;
            self.needs.sb_cdp.insert("ColorScheme");
            let _ = write!(builders, ".color_scheme(ColorScheme::{variant})");
        }
        if let Some(motion_expr) = option(&options, "reducedMotion") {
            let variant = self.reduced_motion_variant(name, motion_expr)?;
            self.needs.sb_cdp.insert("ReducedMotion");
            let _ = write!(builders, ".reduced_motion(ReducedMotion::{variant})");
        }
        self.needs.sb_cdp.insert("MediaOptions");
        Ok(code(format!(
            "page.emulation().media(&MediaOptions::new(){builders}).await?;"
        )))
    }

    fn media_type_variant(&mut self, name: &str, expr: &Expr) -> TResult<Option<&'static str>> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(media)) => match media.trim().to_ascii_lowercase().as_str() {
                "screen" => Ok(Some("Screen")),
                "print" => Ok(Some("Print")),
                _ => Err(format!(
                    "the media {media:?} of `{name}()` is not converted"
                )),
            },
            Ev::Lit(Lit::Null) => Ok(None),
            _ => Err(format!("a dynamic media in `{name}()` is not converted")),
        }
    }

    pub(super) fn reduced_motion_variant(
        &mut self,
        name: &str,
        expr: &Expr,
    ) -> TResult<&'static str> {
        match self.eval(expr)? {
            Ev::Lit(Lit::Str(motion)) => match motion.trim().to_ascii_lowercase().as_str() {
                "reduce" => Ok("Reduce"),
                "no-preference" => Ok("NoPreference"),
                _ => Err(format!(
                    "the reducedMotion {motion:?} of `{name}()` is not converted"
                )),
            },
            Ev::Lit(Lit::Null) => Ok("NoPreference"),
            _ => Err(format!(
                "a dynamic reducedMotion in `{name}()` is not converted"
            )),
        }
    }
}

fn paper_format_inches(name: &str) -> TResult<(&'static str, &'static str)> {
    match name.trim().to_ascii_lowercase().as_str() {
        "letter" => Ok(("8.5", "11.0")),
        "legal" => Ok(("8.5", "14.0")),
        "tabloid" => Ok(("11.0", "17.0")),
        "ledger" => Ok(("17.0", "11.0")),
        "a0" => Ok(("33.1", "46.8")),
        "a1" => Ok(("23.4", "33.1")),
        "a2" => Ok(("16.54", "23.4")),
        "a3" => Ok(("11.7", "16.54")),
        "a4" => Ok(("8.27", "11.7")),
        "a5" => Ok(("5.83", "8.27")),
        "a6" => Ok(("4.13", "5.83")),
        other => Err(format!("the PDF paper format {other:?} is not converted")),
    }
}

fn parse_css_dimension_inches(raw: &str) -> Option<f64> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(num) = trimmed.strip_suffix("in") {
        return num.trim().parse::<f64>().ok();
    }
    if let Some(num) = trimmed.strip_suffix("cm") {
        return num.trim().parse::<f64>().ok().map(|v| v / 2.54);
    }
    if let Some(num) = trimmed.strip_suffix("mm") {
        return num.trim().parse::<f64>().ok().map(|v| v / 25.4);
    }
    if let Some(num) = trimmed.strip_suffix("pt") {
        return num.trim().parse::<f64>().ok().map(|v| v / 72.0);
    }
    if let Some(num) = trimmed.strip_suffix("px") {
        return num.trim().parse::<f64>().ok().map(|v| v / 96.0);
    }
    trimmed.parse::<f64>().ok()
}

use super::super::emit::whole;
use super::super::parser::Expr;
use super::Translator;
use super::tables::{Args, Ev, TResult, code, lines_as_code};

impl Translator<'_> {
    /// Translates `page.setUserAgent(ua, metadata?)`.
    pub(super) fn page_set_user_agent(&mut self, args: &Args<'_>) -> TResult<Ev> {
        let agent = self.text(args.need(0, "the user agent")?)?;
        if args.pos.len() > 2 {
            return Err("more arguments than the importer reads".to_owned());
        }
        let platform = match args.get(1) {
            None | Some(Expr::Undefined | Expr::Null) => "None".to_owned(),
            Some(Expr::Object(entries)) => self.extract_user_agent_platform(entries)?,
            Some(_) => return Err("setUserAgent() metadata must be an object literal".to_owned()),
        };
        Ok(code(format!(
            "page.emulation().user_agent({agent}, {platform}).await?;"
        )))
    }

    fn extract_user_agent_platform(&mut self, entries: &[(String, Expr)]) -> TResult<String> {
        for (key, _) in entries {
            if !matches!(key.as_str(), "platform" | "userAgentMetadata") {
                return Err(format!(
                    "the `{key}` option of `setUserAgent()` is not converted"
                ));
            }
        }
        let direct = entries
            .iter()
            .find(|(k, _)| k == "platform")
            .map(|(_, v)| v);
        let nested = entries
            .iter()
            .find(|(k, _)| k == "userAgentMetadata")
            .and_then(|(_, v)| match v {
                Expr::Object(inner) => inner
                    .iter()
                    .find(|(k, _)| k == "platform")
                    .map(|(_, val)| val),
                _ => None,
            });
        match direct.or(nested) {
            Some(expr) => Ok(format!("Some({})", self.text(expr)?)),
            None => Ok("None".to_owned()),
        }
    }

    /// Translates Puppeteer `page.emulateNetworkConditions(...)`.
    pub(super) fn page_emulate_network_conditions(&mut self, args: &Args<'_>) -> TResult<Ev> {
        if args.pos.len() > 1 || !args.kw.is_empty() {
            return Err("`emulateNetworkConditions()` expects a single object or null".to_owned());
        }
        let Some(arg) = args.get(0) else {
            return Err("`emulateNetworkConditions()` requires an argument".to_owned());
        };
        if matches!(arg, Expr::Null | Expr::Undefined) {
            self.needs.network_throttle = true;
            return Ok(code(
                "page.emulation().network_throttle(&NetworkThrottle::default()).await?;".to_owned(),
            ));
        }
        let Expr::Object(entries) = arg else {
            return Err(
                "`emulateNetworkConditions()` options must be an object literal".to_owned(),
            );
        };
        self.network_throttle_from_entries(entries)
    }

    /// Builds a `page.emulation().network_throttle(&NetworkThrottle { ... }).await?;` call.
    fn network_throttle_from_entries(&mut self, entries: &[(String, Expr)]) -> TResult<Ev> {
        for (key, _) in entries {
            if !matches!(
                key.as_str(),
                "offline"
                    | "downloadThroughput"
                    | "uploadThroughput"
                    | "latency"
                    | "download"
                    | "upload"
            ) {
                return Err(format!(
                    "the `{key}` option of `emulateNetworkConditions()` is not converted"
                ));
            }
        }
        let field = |k: &str| entries.iter().find(|(key, _)| key == k).map(|(_, v)| v);
        let offline = field("offline")
            .map(|v| self.boolean(v))
            .transpose()?
            .unwrap_or(false);
        let latency_ms = field("latency")
            .map(|v| self.whole_number(v, "latency"))
            .transpose()?
            .unwrap_or(0);
        let download = field("downloadThroughput")
            .or_else(|| field("download"))
            .map(|v| self.throughput_option(v, "downloadThroughput"))
            .transpose()?
            .flatten();
        let upload = field("uploadThroughput")
            .or_else(|| field("upload"))
            .map(|v| self.throughput_option(v, "uploadThroughput"))
            .transpose()?
            .flatten();
        self.needs.network_throttle = true;
        let dl_str = download.map_or_else(|| "None".to_owned(), |v| format!("Some({v})"));
        let ul_str = upload.map_or_else(|| "None".to_owned(), |v| format!("Some({v})"));
        Ok(code(format!(
            "page.emulation().network_throttle(&NetworkThrottle {{ \
             offline: {offline}, \
             latency: std::time::Duration::from_millis({latency_ms}), \
             download: {dl_str}, \
             upload: {ul_str} \
             }}).await?;"
        )))
    }

    /// Recorder helper returning emitted Rust code lines for `emulateNetworkConditions`.
    pub(in crate::utilities::importer) fn recorder_network_throttle(
        &mut self,
        entries: &[(String, Expr)],
    ) -> TResult<Vec<String>> {
        match self.network_throttle_from_entries(entries)? {
            Ev::Lines(lines) => Ok(lines_as_code(lines)),
            _ => Ok(Vec::new()),
        }
    }

    fn throughput_option(&mut self, expr: &Expr, label: &str) -> TResult<Option<u32>> {
        let val = self.number(expr)?;
        if val < 0.0 {
            return Ok(None);
        }
        let whole_val = whole(val).ok_or_else(|| format!("{label} {val} is not a whole number"))?;
        let capped = u32::try_from(whole_val)
            .ok()
            .ok_or_else(|| format!("{label} {whole_val} exceeds u32::MAX"))?;
        Ok(Some(capped))
    }
}

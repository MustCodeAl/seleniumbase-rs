//! Parity helpers for [`FirefoxBidiBrowser`]: cookies, color-scheme emulation,
//! and ergonomic DOM/action wrappers over WebDriver BiDi.

use base64::Engine as _;
use serde_json::{Value, json};

use crate::cookie::{Cookie, SameSite};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::ColorScheme;

use super::FirefoxBidiBrowser;

impl FirefoxBidiBrowser {
    /// Lists browser cookies via BiDi `storage.getCookies`, optionally filtered by `name`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects the command.
    pub async fn cookies(&self, name: Option<&str>) -> Result<Vec<Cookie>, SeleniumBaseError> {
        let params = match name {
            Some(name) => json!({ "filter": { "name": name } }),
            None => json!({}),
        };
        let res = self.execute("storage.getCookies", params).await?;
        let Some(raw_list) = res["cookies"].as_array() else {
            return Ok(Vec::new());
        };
        Ok(raw_list.iter().filter_map(cookie_from_bidi).collect())
    }

    /// Sets or updates a browser cookie via BiDi `storage.setCookie`.
    ///
    /// When `cookie.domain` is empty, resolves `window.location.hostname` from
    /// [`default_context`](Self::default_context) if available.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `cookie.domain`
    /// is empty and no active context hostname can be determined, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects `storage.setCookie`.
    pub async fn set_cookie(&self, cookie: &Cookie) -> Result<(), SeleniumBaseError> {
        let domain = if cookie.domain.is_empty() {
            let Some(ctx) = self.default_context() else {
                return Err(SeleniumBaseError::invalid_config(
                    "Firefox BiDi set_cookie requires cookie.domain when no default context is open",
                ));
            };
            let host = self
                .call_string(ctx, "() => window.location.hostname", &[])
                .await?;
            if host.is_empty() {
                return Err(SeleniumBaseError::invalid_config(
                    "Firefox BiDi set_cookie requires a non-empty cookie.domain on opaque origins",
                ));
            }
            host
        } else {
            cookie.domain.clone()
        };

        let mut partial = json!({
            "name": cookie.name,
            "value": { "type": "string", "value": cookie.value },
            "domain": domain,
            "path": if cookie.path.is_empty() { "/" } else { &cookie.path },
            "httpOnly": cookie.http_only,
            "secure": cookie.secure,
        });
        if let Some(same_site) = cookie.same_site {
            partial["sameSite"] = json!(match same_site {
                SameSite::Strict => "strict",
                SameSite::Lax => "lax",
                SameSite::None => "none",
            });
        }
        if let Some(expires) = cookie.expires
            && expires.is_finite()
            && expires >= 0.0
        {
            partial["expiry"] = json!(expires.round());
        }
        self.execute("storage.setCookie", json!({ "cookie": partial }))
            .await
            .map(drop)
    }

    /// Deletes browser cookies via BiDi `storage.deleteCookies`, optionally filtered by `name`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects the command.
    pub async fn delete_cookies(&self, name: Option<&str>) -> Result<(), SeleniumBaseError> {
        let params = match name {
            Some(name) => json!({ "filter": { "name": name } }),
            None => json!({}),
        };
        self.execute("storage.deleteCookies", params)
            .await
            .map(drop)
    }

    /// Emulates `prefers-color-scheme` via `script.addPreloadScript` and updates
    /// `window.matchMedia` on `context` (or [`default_context`](Self::default_context))
    /// immediately; passing [`ColorScheme::NoPreference`] removes the preload script
    /// and restores the original `matchMedia`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects
    /// preload script registration/removal or page evaluation.
    pub async fn emulate_color_scheme(
        &self,
        context: Option<&str>,
        scheme: ColorScheme,
    ) -> Result<(), SeleniumBaseError> {
        let previous = { self.color_scheme_preload.lock().await.take() };
        if let Some(prev_id) = previous {
            self.remove_preload_script(&prev_id).await?;
        }
        let target_ctx = context.or(self.default_context());
        if let Some(preload) = scheme.preload_script() {
            let save_real = "window.__sbrsRealMatchMedia = window.__sbrsRealMatchMedia || window.matchMedia.bind(window);";
            let fn_decl = format!("() => {{\n{save_real}\n{preload}\n}}");
            let script_id = self.add_preload_script(&fn_decl).await?;
            *self.color_scheme_preload.lock().await = Some(script_id);
            if let Some(ctx) = target_ctx {
                let immediate = format!(
                    "() => {{ if (!window.__sbrsRealMatchMedia) {{ window.__sbrsRealMatchMedia = window.matchMedia.bind(window); }} \
                     else {{ window.matchMedia = window.__sbrsRealMatchMedia; }}\n{preload}\n}}"
                );
                drop(self.call_function(ctx, &immediate, &[]).await?);
            }
        } else if let Some(ctx) = target_ctx {
            let restore = "() => { if (window.__sbrsRealMatchMedia) { window.matchMedia = window.__sbrsRealMatchMedia; } }";
            drop(self.call_function(ctx, restore, &[]).await?);
        }
        Ok(())
    }

    /// Returns the current page URL in `context` via `script.callFunction`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script execution fails.
    pub async fn url(&self, context: &str) -> Result<String, SeleniumBaseError> {
        self.call_string(context, "() => window.location.href", &[])
            .await
    }

    /// Returns the document title in `context` via `script.callFunction`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script execution fails.
    pub async fn title(&self, context: &str) -> Result<String, SeleniumBaseError> {
        self.call_string(context, "() => document.title", &[]).await
    }

    /// Returns the visible text (`innerText` or `textContent`) of the first element
    /// matching `selector` in `context`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the element is missing
    /// or script evaluation fails.
    pub async fn text(&self, context: &str, selector: &str) -> Result<String, SeleniumBaseError> {
        let fn_decl = "(sel) => { \
            const el = document.querySelector(sel); \
            if (!el) throw new Error('element not found: ' + sel); \
            return el.innerText ?? el.textContent ?? ''; \
        }";
        self.call_string(
            context,
            fn_decl,
            &[json!({ "type": "string", "value": selector })],
        )
        .await
    }

    /// Focuses the first element matching `selector` in `context` and fills `value`,
    /// dispatching `input` and `change` events.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the element is missing,
    /// not editable, or script evaluation fails.
    pub async fn fill(
        &self,
        context: &str,
        selector: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let fn_decl = "(sel, val) => { \
            const el = document.querySelector(sel); \
            if (!el) throw new Error('element not found: ' + sel); \
            const tag = el.tagName; \
            if (tag === 'INPUT' || tag === 'TEXTAREA') { \
                el.focus(); \
                const proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; \
                const desc = Object.getOwnPropertyDescriptor(proto, 'value'); \
                if (desc && desc.set) desc.set.call(el, val); else el.value = val; \
                el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: val })); \
                el.dispatchEvent(new Event('change', { bubbles: true })); \
                return true; \
            } \
            if (el.isContentEditable) { \
                el.focus(); \
                el.textContent = val; \
                el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: val })); \
                el.dispatchEvent(new Event('change', { bubbles: true })); \
                return true; \
            } \
            throw new Error('element is not editable: ' + sel); \
        }";
        drop(
            self.call_function(
                context,
                fn_decl,
                &[
                    json!({ "type": "string", "value": selector }),
                    json!({ "type": "string", "value": value }),
                ],
            )
            .await?,
        );
        Ok(())
    }

    /// Scrolls the first element matching `selector` in `context` into view and clicks
    /// its viewport center via `input.performActions`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the element is missing,
    /// has zero area, or BiDi rejects the pointer actions.
    pub async fn click(&self, context: &str, selector: &str) -> Result<(), SeleniumBaseError> {
        let fn_decl = "(sel) => { \
            const el = document.querySelector(sel); \
            if (!el) throw new Error('element not found: ' + sel); \
            el.scrollIntoView({ block: 'center', inline: 'center' }); \
            const r = el.getBoundingClientRect(); \
            if (r.width <= 0 || r.height <= 0) throw new Error('element has zero size: ' + sel); \
            return JSON.stringify({ x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }); \
        }";
        let raw = self
            .call_string(
                context,
                fn_decl,
                &[json!({ "type": "string", "value": selector })],
            )
            .await?;
        let coords: Value = serde_json::from_str(&raw).map_err(|error| {
            SeleniumBaseError::cdp_driver(format!("invalid click coordinates: {error:#}"))
                .with_source(error)
        })?;
        let x = coords["x"].as_i64().unwrap_or(0);
        let y = coords["y"].as_i64().unwrap_or(0);
        self.execute(
            "input.performActions",
            json!({
                "context": context,
                "actions": [{
                    "type": "pointer",
                    "id": "mouse",
                    "parameters": { "pointerType": "mouse" },
                    "actions": [
                        { "type": "pointerMove", "x": x, "y": y, "origin": "viewport" },
                        { "type": "pointerDown", "button": 0 },
                        { "type": "pointerUp", "button": 0 }
                    ]
                }]
            }),
        )
        .await
        .map(drop)
    }

    async fn call_function(
        &self,
        context: &str,
        function_declaration: &str,
        arguments: &[Value],
    ) -> Result<Value, SeleniumBaseError> {
        let res = self
            .execute(
                "script.callFunction",
                json!({
                    "functionDeclaration": function_declaration,
                    "target": { "context": context },
                    "arguments": arguments,
                    "awaitPromise": false,
                }),
            )
            .await?;
        if let Some(exception) = res.get("exceptionDetails") {
            let msg = exception["text"]
                .as_str()
                .unwrap_or("BiDi script.callFunction failed");
            return Err(SeleniumBaseError::cdp_driver(msg.to_owned()));
        }
        Ok(res)
    }

    async fn call_string(
        &self,
        context: &str,
        function_declaration: &str,
        arguments: &[Value],
    ) -> Result<String, SeleniumBaseError> {
        let res = self
            .call_function(context, function_declaration, arguments)
            .await?;
        res["result"]["value"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                SeleniumBaseError::cdp_driver("script.callFunction returned no string value")
            })
    }
}

fn cookie_from_bidi(raw: &Value) -> Option<Cookie> {
    let name = raw["name"].as_str()?;
    let value_obj = &raw["value"];
    let value = match value_obj["type"].as_str() {
        Some("base64") => {
            let encoded = value_obj["value"].as_str()?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()?;
            String::from_utf8(bytes).ok()?
        }
        _ => value_obj["value"]
            .as_str()
            .or_else(|| value_obj.as_str())?
            .to_owned(),
    };
    let mut cookie = Cookie::new(name, value);
    if let Some(domain) = raw["domain"].as_str() {
        cookie = cookie.domain(domain);
    }
    if let Some(path) = raw["path"].as_str() {
        cookie = cookie.path(path);
    }
    if let Some(expires) = raw["expiry"].as_f64() {
        cookie = cookie.expires(expires);
    }
    if raw["httpOnly"].as_bool() == Some(true) {
        cookie = cookie.http_only(true);
    }
    if raw["secure"].as_bool() == Some(true) {
        cookie = cookie.secure(true);
    }
    if let Some(same_site) = raw["sameSite"].as_str() {
        let mapped = match same_site {
            "strict" => Some(SameSite::Strict),
            "lax" => Some(SameSite::Lax),
            "none" => Some(SameSite::None),
            _ => None,
        };
        if let Some(ss) = mapped {
            cookie = cookie.same_site(ss);
        }
    }
    Some(cookie)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::webdriver_mock::MockBidiServer;

    #[tokio::test]
    async fn cookies_and_color_scheme_emit_expected_bidi_commands() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-h-1", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "storage.getCookies" => Ok(json!({
                "cookies": [{
                    "name": "sid",
                    "value": { "type": "string", "value": "abc123" },
                    "domain": "example.com",
                    "path": "/",
                    "httpOnly": true,
                    "secure": true,
                    "sameSite": "lax"
                }]
            })),
            "storage.setCookie" | "storage.deleteCookies" => Ok(json!({})),
            "script.addPreloadScript" => Ok(json!({ "script": "cs-pre-1" })),
            "script.removePreloadScript" => Ok(json!({})),
            "script.callFunction" => Ok(json!({ "result": { "type": "undefined" } })),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        let cookies = browser.cookies(None).await.expect("read cookies");
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0].name, "sid");
        assert_eq!(cookies[0].value, "abc123");
        assert_eq!(cookies[0].same_site, Some(SameSite::Lax));

        let new_cookie = Cookie::new("theme", "dark")
            .domain("example.com")
            .secure(true);
        browser
            .set_cookie(&new_cookie)
            .await
            .expect("set cookie should succeed");
        browser
            .delete_cookies(Some("sid"))
            .await
            .expect("delete cookies should succeed");

        browser
            .emulate_color_scheme(None, ColorScheme::Dark)
            .await
            .expect("emulate color scheme should succeed");
        browser
            .emulate_color_scheme(None, ColorScheme::NoPreference)
            .await
            .expect("emulate color scheme should succeed");
        browser.close().await.expect("close handle");

        let cmds = server.commands();
        assert!(cmds.iter().any(|c| {
            c.method == "storage.setCookie"
                && c.params["cookie"]["name"] == "theme"
                && c.params["cookie"]["value"]["value"] == "dark"
        }));
        assert!(cmds.iter().any(|c| {
            c.method == "storage.deleteCookies" && c.params["filter"]["name"] == "sid"
        }));
        assert!(cmds.iter().any(|c| c.method == "script.addPreloadScript"));
        assert!(cmds.iter().any(|c| {
            c.method == "script.removePreloadScript" && c.params["script"] == "cs-pre-1"
        }));
    }

    #[tokio::test]
    async fn dom_helpers_emit_call_function_and_perform_actions() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-dom-1", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.callFunction" => {
                let decl = cmd.params["functionDeclaration"].as_str().unwrap_or("");
                if decl.contains("window.location.href") {
                    Ok(json!({ "result": { "type": "string", "value": "https://example.test/home" } }))
                } else if decl.contains("document.title") {
                    Ok(json!({ "result": { "type": "string", "value": "Home" } }))
                } else if decl.contains("getBoundingClientRect") {
                    Ok(json!({ "result": { "type": "string", "value": "{\"x\":120,\"y\":45}" } }))
                } else if decl.contains("innerText") {
                    Ok(json!({ "result": { "type": "string", "value": "Hello" } }))
                } else {
                    Ok(json!({ "result": { "type": "boolean", "value": true } }))
                }
            }
            "input.performActions" => Ok(json!({})),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        assert_eq!(
            browser.url("ctx-1").await.expect("read page URL"),
            "https://example.test/home"
        );
        assert_eq!(
            browser.title("ctx-1").await.expect("read page title"),
            "Home"
        );
        assert_eq!(
            browser
                .text("ctx-1", "h1")
                .await
                .expect("read HTTP response text"),
            "Hello"
        );
        browser
            .fill("ctx-1", "#email", "a@b.test")
            .await
            .expect("fill should succeed");
        browser
            .click("ctx-1", "#submit")
            .await
            .expect("click element");
        browser.close().await.expect("close handle");

        let cmds = server.commands();
        assert!(cmds.iter().any(|c| {
            c.method == "input.performActions"
                && c.params["context"] == "ctx-1"
                && c.params["actions"][0]["actions"][0]["x"] == 120
                && c.params["actions"][0]["actions"][0]["y"] == 45
        }));
    }
}

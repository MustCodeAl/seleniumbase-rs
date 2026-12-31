//! Parity action, state-query, and collection methods for [`PlaywrightLocator`].

use seleniumbase_rs::SeleniumBaseError;
use seleniumbase_rs::json::Value;
use seleniumbase_rs::sb_cdp::{Key, Point, Rect, SelectBy};

use crate::locator::{PlaywrightLocator, encode_json};

#[derive(Clone, Copy)]
enum CheckedState {
    Checked,
    Unchecked,
}

impl PlaywrightLocator {
    /// Ensures a checkbox, radio button, or ARIA checkable control is checked.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`](seleniumbase_rs::ErrorKind::Playwright) on a strict-mode
    /// violation or if the element is not checkable, [`ErrorKind::WaitTimeout`](seleniumbase_rs::ErrorKind::WaitTimeout)
    /// if actionability times out, or the underlying CDP error.
    pub async fn check(&self) -> Result<(), SeleniumBaseError> {
        self.set_checked_state(CheckedState::Checked).await
    }

    /// Ensures a checkbox or ARIA switch control is unchecked.
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check).
    pub async fn uncheck(&self) -> Result<(), SeleniumBaseError> {
        self.set_checked_state(CheckedState::Unchecked).await
    }

    async fn set_checked_state(&self, target: CheckedState) -> Result<(), SeleniumBaseError> {
        let (want_js, action) = match target {
            CheckedState::Checked => ("true", "check"),
            CheckedState::Unchecked => ("false", "uncheck"),
        };
        let expr = self.build_picker_expr(&format!(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             const isNativeCheck = el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio'); \
             const role = el.getAttribute('role'); \
             const isAriaCheck = role === 'checkbox' || role === 'radio' || role === 'switch' || el.hasAttribute('aria-checked'); \
             if (!isNativeCheck && !isAriaCheck) {{ \
               return {{ status: 'error', message: 'element is not a checkbox, radio, or switch' }}; \
             }} \
             if (!isVisibleEl(el)) return {{ status: 'not_visible' }}; \
             if (isDisabledEl(el)) return {{ status: 'disabled' }}; \
             const checked = isNativeCheck ? Boolean(el.checked) : el.getAttribute('aria-checked') === 'true'; \
             if (checked === {want_js}) return {{ status: 'ok', already: true }}; \
             el.scrollIntoView({{ block: 'center', inline: 'center' }}); \
             const r = el.getBoundingClientRect(); \
             if (r.width <= 0 || r.height <= 0) return {{ status: 'not_visible' }}; \
             return {{ status: 'ok', already: false, x: r.left + r.width / 2, y: r.top + r.height / 2 }};"
        ))?;
        let value = self.poll_until_ok(action, &expr).await?;
        if value["already"].as_bool() == Some(true) {
            return Ok(());
        }
        let center = Point::new(
            value["x"].as_f64().unwrap_or(0.0),
            value["y"].as_f64().unwrap_or(0.0),
        );
        self.page_handle().mouse().click(center).await
    }

    /// Selects an `<option>` inside a `<select>` element by value, visible label, or index,
    /// returning the selected option values.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`](seleniumbase_rs::ErrorKind::Playwright) on a strict-mode
    /// violation or if the element is not a `<select>`, or [`ErrorKind::WaitTimeout`](seleniumbase_rs::ErrorKind::WaitTimeout)
    /// if the element or matching option does not become available in time.
    pub async fn select_option(
        &self,
        selection: SelectBy<'_>,
    ) -> Result<Vec<String>, SeleniumBaseError> {
        let match_clause = match selection {
            SelectBy::Value(val) => {
                let enc = encode_json(val)?;
                format!("opt.value === {enc}")
            }
            SelectBy::Text(label) => {
                let enc = encode_json(label)?;
                format!("norm(opt.label || opt.textContent || '') === norm({enc})")
            }
            SelectBy::Index(idx) => format!("idx === {idx}"),
            other => {
                return Err(SeleniumBaseError::playwright(format!(
                    "unsupported select_option strategy: {other:?}"
                )));
            }
        };
        let expr = self.build_picker_expr(&format!(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             if (el.localName !== 'select') return {{ status: 'error', message: 'not a dropdown control' }}; \
             if (!isVisibleEl(el)) return {{ status: 'not_visible' }}; \
             if (isDisabledEl(el)) return {{ status: 'disabled' }}; \
             const opts = [...el.options]; \
             const found = opts.find((opt, idx) => !opt.disabled && ({match_clause})); \
             if (!found) return {{ status: 'option_missing' }}; \
             if (!el.multiple) opts.forEach((o) => {{ o.selected = false; }}); \
             found.selected = true; \
             el.dispatchEvent(new Event('input', {{ bubbles: true }})); \
             el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
             return {{ status: 'ok', values: opts.filter((o) => o.selected).map((o) => o.value) }};"
        ))?;
        let value = self.poll_until_ok("select_option", &expr).await?;
        Ok(json_string_array(&value["values"]))
    }

    /// Focuses the located element and presses a single [`Key`].
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the element is not actionable or key dispatch fails.
    pub async fn press(&self, key: Key) -> Result<(), SeleniumBaseError> {
        self.focus_actionable("press").await?;
        self.page_handle().keyboard().press(key).await
    }

    /// Focuses the located element and types `text` character-by-character via CDP key events.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the element is not actionable or typing fails.
    pub async fn type_text(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.focus_actionable("type_text").await?;
        self.page_handle().keyboard().type_text(text.as_ref()).await
    }

    /// Waits for the located element to be actionable and moves DOM focus to it.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the element is not actionable within the timeout.
    pub async fn focus(&self) -> Result<(), SeleniumBaseError> {
        self.focus_actionable("focus").await
    }

    /// Waits for both this locator and `target` to be actionable, then drags
    /// from this element's center to `target`'s center over CDP pointer events.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] on strict-mode violation, timeout, or CDP input failure.
    pub async fn drag_to(&self, target: &Self) -> Result<(), SeleniumBaseError> {
        let from = self.wait_actionable_center("drag_to(source)").await?;
        let to = target.wait_actionable_center("drag_to(target)").await?;
        self.page_handle().mouse().drag(from, to).await
    }

    async fn focus_actionable(&self, action: &str) -> Result<(), SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             if (!isVisibleEl(el)) return { status: 'not_visible' }; \
             if (isDisabledEl(el)) return { status: 'disabled' }; \
             el.scrollIntoView({ block: 'center', inline: 'center' }); \
             if (typeof el.focus === 'function') el.focus(); \
             return { status: 'ok' };",
        )?;
        drop(self.poll_until_ok(action, &expr).await?);
        Ok(())
    }

    /// Waits for the located checkable control and returns whether it is checked.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`](seleniumbase_rs::ErrorKind::Playwright) on strict-mode
    /// violation or if the element is not checkable, or [`ErrorKind::WaitTimeout`](seleniumbase_rs::ErrorKind::WaitTimeout)
    /// if the element does not appear in time.
    pub async fn is_checked(&self) -> Result<bool, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             const isNative = el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio'); \
             const role = el.getAttribute('role'); \
             const isAria = role === 'checkbox' || role === 'radio' || role === 'switch' || el.hasAttribute('aria-checked'); \
             if (!isNative && !isAria) return { status: 'error', message: 'element is not a checkbox, radio, or switch' }; \
             const checked = isNative ? Boolean(el.checked) : el.getAttribute('aria-checked') === 'true'; \
             return { status: 'ok', value: checked };",
        )?;
        let value = self.poll_until_ok("is_checked", &expr).await?;
        Ok(value["value"].as_bool().unwrap_or(false))
    }

    /// Waits for the located element and returns whether it is disabled.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] on strict-mode violation or timeout.
    pub async fn is_disabled(&self) -> Result<bool, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             return { status: 'ok', value: isDisabledEl(picked.el) };",
        )?;
        let value = self.poll_until_ok("is_disabled", &expr).await?;
        Ok(value["value"].as_bool().unwrap_or(false))
    }

    /// Waits for the located element and returns whether it is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] on strict-mode violation or timeout.
    pub async fn is_enabled(&self) -> Result<bool, SeleniumBaseError> {
        Ok(!self.is_disabled().await?)
    }

    /// Waits for the located element and returns whether it is editable (not disabled or read-only).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] on strict-mode violation or timeout.
    pub async fn is_editable(&self) -> Result<bool, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             const tag = el.tagName; \
             const nonText = ['button', 'submit', 'reset', 'checkbox', 'radio', 'file', 'image', 'hidden']; \
             const textInput = tag === 'INPUT' && !nonText.includes((el.type || 'text').toLowerCase()); \
             const canEdit = (textInput || tag === 'TEXTAREA' || el.isContentEditable) && !isDisabledEl(el) && el.readOnly !== true; \
             return { status: 'ok', value: Boolean(canEdit) };",
        )?;
        let value = self.poll_until_ok("is_editable", &expr).await?;
        Ok(value["value"].as_bool().unwrap_or(false))
    }

    /// Returns whether the located element is missing or visually hidden, without waiting.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`](seleniumbase_rs::ErrorKind::Playwright) on strict-mode
    /// violation or if evaluation fails.
    pub async fn is_hidden(&self) -> Result<bool, SeleniumBaseError> {
        let value = self
            .eval_with_picker(
                "if (picked.status === 'missing') return { status: 'ok', value: true }; \
                 return { status: 'ok', value: !isVisibleEl(picked.el) };",
            )
            .await?;
        self.unwrap_strict(&value)?;
        Ok(value["value"].as_bool().unwrap_or(true))
    }

    /// Returns the `innerText` of all elements matching this locator, without waiting.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if evaluation fails.
    pub async fn all_inner_texts(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let expr = self.query_matches_expr(
            "(el) => el.innerText != null ? el.innerText : (el.textContent || '')",
        )?;
        let value = self.page_handle().evaluate(expr).await?;
        Ok(json_string_array(&value))
    }

    /// Returns the `textContent` of all elements matching this locator, without waiting.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if evaluation fails.
    pub async fn all_text_contents(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let expr = self.query_matches_expr("(el) => el.textContent || ''")?;
        let value = self.page_handle().evaluate(expr).await?;
        Ok(json_string_array(&value))
    }

    /// Waits for the located element and returns its viewport bounding box, or `None`
    /// if the element has no layout box.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] on strict-mode violation or timeout.
    pub async fn bounding_box(&self) -> Result<Option<Rect>, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             const rects = el.getClientRects(); \
             if (!rects || rects.length === 0) return { status: 'ok', box: null }; \
             const r = el.getBoundingClientRect(); \
             if (r.width === 0 && r.height === 0) return { status: 'ok', box: null }; \
             return { status: 'ok', box: { x: r.x, y: r.y, width: r.width, height: r.height } };",
        )?;
        let value = self.poll_until_ok("bounding_box", &expr).await?;
        let box_val = &value["box"];
        if box_val.is_null() {
            return Ok(None);
        }
        Ok(Some(Rect {
            x: box_val["x"].as_f64().unwrap_or(0.0),
            y: box_val["y"].as_f64().unwrap_or(0.0),
            width: box_val["width"].as_f64().unwrap_or(0.0),
            height: box_val["height"].as_f64().unwrap_or(0.0),
        }))
    }
}

fn json_string_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::json::json;
    use seleniumbase_rs::sb_cdp::{Browser, Key, SelectBy, TextMatch};
    use seleniumbase_rs::tokio;

    use crate::PlaywrightPage;

    #[tokio::test]
    async fn check_uncheck_select_press_and_type_text_dispatch_cdp() {
        let (browser, mock) = Browser::new_mocked();
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock page");

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "already": false, "x": 10.0, "y": 20.0 } } }),
        );
        mock.reply("Input.dispatchMouseEvent", json!({}));
        pw.locator("#agree")
            .check()
            .await
            .expect("plugin compatibility check should succeed");
        assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 3);

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "already": true } } }),
        );
        pw.locator("#agree")
            .uncheck()
            .await
            .expect("uncheck should succeed");
        assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 3);

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "values": ["us"] } } }),
        );
        let selected = pw
            .locator("#country")
            .select_option(SelectBy::Value("us"))
            .await
            .expect("select option should succeed");
        assert_eq!(selected, vec!["us".to_owned()]);

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok" } } }),
        );
        mock.reply("Input.dispatchKeyEvent", json!({}));
        pw.locator("#search")
            .press(Key::Enter)
            .await
            .expect("press should succeed");
        pw.locator("#search")
            .type_text("hi")
            .await
            .expect("type text should succeed");
        assert!(!mock.calls_to("Input.dispatchKeyEvent").is_empty());
    }

    #[tokio::test]
    async fn state_queries_collections_and_bounding_box_decode_values() {
        let (browser, mock) = Browser::new_mocked();
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock page");

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "value": true } } }),
        );
        assert!(
            pw.by_alt_text("Logo", TextMatch::Exact)
                .is_hidden()
                .await
                .expect("is hidden should succeed")
        );
        assert!(
            pw.by_title("Tip", TextMatch::Substring)
                .is_checked()
                .await
                .expect("is checked should succeed")
        );
        assert!(
            pw.locator("#btn")
                .is_disabled()
                .await
                .expect("is disabled should succeed")
        );
        assert!(
            !pw.locator("#btn")
                .is_enabled()
                .await
                .expect("is enabled should succeed")
        );
        assert!(
            pw.locator("#input")
                .is_editable()
                .await
                .expect("is editable should succeed")
        );

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": ["One", "Two"] } }),
        );
        assert_eq!(
            pw.locator("li")
                .all_inner_texts()
                .await
                .expect("all inner texts should succeed"),
            vec!["One".to_owned(), "Two".to_owned()]
        );
        assert_eq!(
            pw.locator("li")
                .all_text_contents()
                .await
                .expect("all text contents should succeed"),
            vec!["One".to_owned(), "Two".to_owned()]
        );

        mock.reply(
            "Runtime.evaluate",
            json!({
                "result": {
                    "value": {
                        "status": "ok",
                        "box": { "x": 12.5, "y": 24.0, "width": 100.0, "height": 40.0 }
                    }
                }
            }),
        );
        let bbox = pw
            .locator("#card")
            .bounding_box()
            .await
            .expect("bounding box should succeed")
            .expect("inner value should be present");
        assert_eq!(bbox.x, 12.5);
        assert_eq!(bbox.width, 100.0);
    }
}

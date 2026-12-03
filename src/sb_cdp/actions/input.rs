//! Mouse and keyboard input, delivered as trusted browser events.
//!
//! Clicks and keystrokes go through `Input.dispatchMouseEvent` and
//! `Input.dispatchKeyEvent`, so the page sees real (`isTrusted`) events rather
//! than ones synthesised by script. Reach these through [`Page::mouse`] and
//! [`Page::keyboard`], or let a `Locator` do it for you.

use std::time::Duration;

use serde_json::{Value, json};

use super::core::TabCore;
use super::types::Point;
use crate::error::SeleniumBaseError;

/// Pause between key presses, long enough for the page's handlers to run.
const KEY_DELAY: Duration = Duration::from_millis(8);

/// How many intermediate pointer moves a drag makes. HTML5 drag-and-drop
/// handlers only start once the pointer has actually travelled.
const DRAG_STEPS: u32 = 5;

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Button {
    /// The primary button.
    Left,
    /// The secondary (context menu) button.
    Right,
    /// The middle button.
    Middle,
}

impl Button {
    fn protocol_name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }

    /// The bit this button sets in the protocol's `buttons` mask.
    fn mask(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
            Self::Middle => 4,
        }
    }
}

/// The pointer of one tab.
///
/// Coordinates are viewport pixels from the top-left corner.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Page, Point};
///
/// # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// page.mouse().click(Point { x: 120.0, y: 80.0 }).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Mouse {
    tab: TabCore,
}

impl Mouse {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    fn event(kind: &str, at: Point, button: Option<Button>, pressed: u8, count: u8) -> Value {
        json!({
            "type": kind,
            "x": at.x,
            "y": at.y,
            "button": button.map_or("none", Button::protocol_name),
            "buttons": pressed,
            "clickCount": count,
        })
    }

    async fn dispatch(
        &self,
        kind: &str,
        at: Point,
        button: Option<Button>,
        pressed: u8,
        count: u8,
    ) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "Input.dispatchMouseEvent",
                Self::event(kind, at, button, pressed, count),
            )
            .await?;
        Ok(())
    }

    /// Moves the pointer.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn move_to(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.dispatch("mouseMoved", at, None, 0, 0).await
    }

    /// Presses a button at `at` and holds it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn down(&self, at: Point, button: Button) -> Result<(), SeleniumBaseError> {
        self.dispatch("mousePressed", at, Some(button), button.mask(), 1)
            .await
    }

    /// Releases a button at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn up(&self, at: Point, button: Button) -> Result<(), SeleniumBaseError> {
        self.dispatch("mouseReleased", at, Some(button), 0, 1).await
    }

    /// Moves to `at` and presses and releases `button` `times` times.
    ///
    /// Chrome holds a pointer move back until the next frame (about 33 ms in
    /// headless mode) before it answers, but it delivers that move ahead of
    /// the press that follows. So all the events go out together, in order, and
    /// the page sees the same sequence as before, in under a millisecond
    /// instead of waiting a frame for the move.
    async fn click_n(&self, at: Point, button: Button, times: u8) -> Result<(), SeleniumBaseError> {
        const METHOD: &str = "Input.dispatchMouseEvent";
        let mut commands = vec![(METHOD, Self::event("mouseMoved", at, None, 0, 0))];
        for count in 1..=times {
            commands.push((
                METHOD,
                Self::event("mousePressed", at, Some(button), button.mask(), count),
            ));
            commands.push((
                METHOD,
                Self::event("mouseReleased", at, Some(button), 0, count),
            ));
        }
        let mut events = self.tab.events();
        let dialog_opened = async {
            while let Some(event) = events.next().await {
                if event.method == "Page.javascriptDialogOpening" {
                    return super::types::PendingDialog::from_event(&event.params);
                }
            }
            std::future::pending::<super::types::PendingDialog>().await
        };
        tokio::select! {
            res = self.tab.execute_ordered(commands) => {
                res?;
            }
            dialog = dialog_opened => {
                self.tab.record_open_dialog(dialog);
            }
        }
        Ok(())
    }

    /// Clicks the primary button at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn click(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.click_n(at, Button::Left, 1).await
    }

    /// Double-clicks the primary button at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn double_click(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.click_n(at, Button::Left, 2).await
    }

    /// Clicks the secondary button at `at`, opening a context menu.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn right_click(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.click_n(at, Button::Right, 1).await
    }

    /// Drags from `from` to `to` with the primary button held.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn drag(&self, from: Point, to: Point) -> Result<(), SeleniumBaseError> {
        self.move_to(from).await?;
        self.down(from, Button::Left).await?;
        for step in 1..=DRAG_STEPS {
            let t = f64::from(step) / f64::from(DRAG_STEPS);
            let at = Point {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            };
            self.dispatch("mouseMoved", at, Some(Button::Left), Button::Left.mask(), 0)
                .await?;
        }
        self.up(to, Button::Left).await
    }

    /// Scrolls the wheel by `dx` / `dy` pixels with the pointer at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn wheel(&self, at: Point, dx: f64, dy: f64) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": at.x, "y": at.y, "deltaX": dx, "deltaY": dy }),
            )
            .await?;
        Ok(())
    }
}

pub use crate::base::net::Key;

/// The keyboard of one tab, acting on whatever has focus.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Key, Page};
///
/// # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// page.locator("#search").focus().await?;
/// page.keyboard().type_text("rust").await?;
/// page.keyboard().press(Key::Enter).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Keyboard {
    tab: TabCore,
}

impl Keyboard {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    /// Presses and releases one key.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn press(&self, key: Key) -> Result<(), SeleniumBaseError> {
        if matches!(key, Key::Enter | Key::Escape)
            && let Some(dialog) = self.tab.take_open_dialog()
        {
            let accept = key == Key::Enter;
            let mut params = json!({ "accept": accept });
            if accept && dialog.kind == "prompt" {
                params["promptText"] = json!(dialog.typed.unwrap_or(dialog.default_prompt));
            }
            match self
                .tab
                .execute("Page.handleJavaScriptDialog", params)
                .await
            {
                Ok(_) => return Ok(()),
                Err(error) if error.to_string().contains("No dialog is showing") => {}
                Err(error) => return Err(error),
            }
        }
        let (name, code, virtual_code) = key.descriptor();
        // Enter also produces a character, which is what submits a form.
        let text = (key == Key::Enter).then_some("\r");
        let mut down = json!({
            "type": if text.is_some() { "keyDown" } else { "rawKeyDown" },
            "key": name,
            "code": code,
            "windowsVirtualKeyCode": virtual_code,
            "nativeVirtualKeyCode": virtual_code,
        });
        if let Some(text) = text {
            down["text"] = json!(text);
        }
        self.tab.execute("Input.dispatchKeyEvent", down).await?;
        self.tab
            .execute(
                "Input.dispatchKeyEvent",
                json!({
                    "type": "keyUp",
                    "key": name,
                    "code": code,
                    "windowsVirtualKeyCode": virtual_code,
                    "nativeVirtualKeyCode": virtual_code,
                }),
            )
            .await?;
        Ok(())
    }

    /// Types `text` one character at a time.
    ///
    /// Each character is a separate key press, so the page sees what a person
    /// typing would produce. A newline presses [`Key::Enter`] and a tab
    /// presses [`Key::Tab`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn type_text(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        if self.tab.append_dialog_text(text.as_ref()) {
            return Ok(());
        }
        for ch in text.as_ref().chars() {
            self.type_char(ch).await?;
            tokio::time::sleep(KEY_DELAY).await;
        }
        Ok(())
    }

    /// Presses and releases the key that produces `ch`.
    ///
    /// A newline presses [`Key::Enter`] and a tab presses [`Key::Tab`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn type_char(&self, ch: char) -> Result<(), SeleniumBaseError> {
        if let Some(key) = crate::base::keys::Keys::to_key(ch) {
            return self.press(key).await;
        }
        match ch {
            '\n' | '\r' => self.press(Key::Enter).await,
            '\t' => self.press(Key::Tab).await,
            _ => {
                let typed = ch.to_string();
                let is_upper = ch.is_uppercase();
                let unmodified = if ch.is_ascii_uppercase() {
                    ch.to_ascii_lowercase().to_string()
                } else {
                    typed.clone()
                };
                let modifiers = if is_upper { 8 } else { 0 };

                if is_upper {
                    self.tab
                        .execute(
                            "Input.dispatchKeyEvent",
                            json!({
                                "type": "rawKeyDown",
                                "key": "Shift",
                                "code": "ShiftLeft",
                                "windowsVirtualKeyCode": 16,
                                "nativeVirtualKeyCode": 16,
                                "modifiers": 8,
                            }),
                        )
                        .await?;
                }

                self.tab
                    .execute(
                        "Input.dispatchKeyEvent",
                        json!({
                            "type": "keyDown",
                            "key": typed,
                            "text": typed,
                            "unmodifiedText": unmodified,
                            "modifiers": modifiers,
                        }),
                    )
                    .await?;
                self.tab
                    .execute(
                        "Input.dispatchKeyEvent",
                        json!({
                            "type": "keyUp",
                            "key": typed,
                            "modifiers": modifiers,
                        }),
                    )
                    .await?;

                if is_upper {
                    self.tab
                        .execute(
                            "Input.dispatchKeyEvent",
                            json!({
                                "type": "keyUp",
                                "key": "Shift",
                                "code": "ShiftLeft",
                                "windowsVirtualKeyCode": 16,
                                "nativeVirtualKeyCode": 16,
                                "modifiers": 0,
                            }),
                        )
                        .await?;
                }

                Ok(())
            }
        }
    }

    /// Inserts `text` in one step, as a paste would.
    ///
    /// Much faster than [`type_text`](Self::type_text), but it produces no
    /// per-character key events, so avoid it where the page might notice.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn insert_text(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        if self.tab.append_dialog_text(text.as_ref()) {
            return Ok(());
        }
        self.tab
            .execute("Input.insertText", json!({ "text": text.as_ref() }))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod dialog_input_tests {
    use std::sync::Arc;

    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::input::*;
    use crate::sb_cdp::page::Page;
    use crate::sb_cdp::types::{DEFAULT_TIMEOUT, PendingDialog};

    #[tokio::test]
    async fn keyboard_handles_prompt_alert_and_confirm_dialogs_recorded_on_page() {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(
            browser.clone(),
            Arc::from("T1"),
            Arc::from("S1"),
            DEFAULT_TIMEOUT,
        );

        // Alert accepted with Enter.
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({
                "type": "alert",
                "message": "I am a JS Alert"
            })));
        page.keyboard()
            .press(Key::Enter)
            .await
            .expect("accepts alert");

        // Confirm dismissed with Escape.
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({
                "type": "confirm",
                "message": "I am a JS Confirm"
            })));
        page.keyboard()
            .press(Key::Escape)
            .await
            .expect("dismisses confirm");

        // Prompt typed into and accepted with Enter.
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({
                "type": "prompt",
                "message": "I am a JS prompt"
            })));
        page.keyboard()
            .type_text("Here is my prompt answer")
            .await
            .expect("buffers prompt text");
        page.keyboard()
            .press(Key::Enter)
            .await
            .expect("submits prompt");

        let handled: Vec<Value> = mock
            .calls_to("Page.handleJavaScriptDialog")
            .into_iter()
            .map(|c| c.params)
            .collect();
        assert_eq!(
            handled,
            vec![
                json!({ "accept": true }),
                json!({ "accept": false }),
                json!({ "accept": true, "promptText": "Here is my prompt answer" }),
            ]
        );
    }

    #[tokio::test]
    async fn mouse_and_keyboard_dispatch_all_event_shapes_and_dialog_fallbacks() {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(
            browser.clone(),
            Arc::from("T1"),
            Arc::from("S1"),
            DEFAULT_TIMEOUT,
        );
        let at = Point { x: 40.0, y: 80.0 };

        page.mouse().move_to(at).await.expect("move_to");
        page.mouse()
            .down(at, Button::Middle)
            .await
            .expect("down middle");
        page.mouse()
            .up(at, Button::Middle)
            .await
            .expect("up middle");
        page.mouse().click(at).await.expect("click");
        page.mouse().double_click(at).await.expect("double_click");
        page.mouse().right_click(at).await.expect("right_click");
        page.mouse()
            .drag(at, Point { x: 140.0, y: 180.0 })
            .await
            .expect("drag");
        page.mouse().wheel(at, 10.0, -20.0).await.expect("wheel");

        let mouse_calls = mock.calls_to("Input.dispatchMouseEvent");
        assert!(mouse_calls.iter().any(|c| c.params["type"] == "mouseWheel"));
        assert!(mouse_calls.iter().any(|c| c.params["button"] == "right"));
        assert!(mouse_calls.iter().any(|c| c.params["button"] == "middle"));
        assert!(mouse_calls.iter().any(|c| c.params["clickCount"] == 2));

        // Keyboard: type_text with uppercase, lowercase, newline, tab, and insert_text.
        page.keyboard()
            .type_text("Ab\t\n")
            .await
            .expect("type_text");
        page.keyboard()
            .insert_text("pasted")
            .await
            .expect("insert_text");
        assert_eq!(mock.calls_to("Input.insertText").len(), 1);

        // Prompt insert_text buffers into the open dialog without sending Input.insertText.
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({
                "type": "prompt",
                "defaultPrompt": "fallback"
            })));
        page.keyboard()
            .insert_text("inserted-answer")
            .await
            .expect("buffers into prompt");
        assert_eq!(mock.calls_to("Input.insertText").len(), 1);
        page.keyboard()
            .press(Key::Enter)
            .await
            .expect("submits prompt");
        let handled = mock.calls_to("Page.handleJavaScriptDialog");
        assert_eq!(
            handled.last().unwrap().params,
            json!({ "accept": true, "promptText": "inserted-answer" })
        );

        // Non-prompt open dialog does not swallow insert_text.
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({ "type": "alert" })));
        assert!(!page.core().append_dialog_text("ignored"));
        let _ = page.core().take_open_dialog();

        // If Page.handleJavaScriptDialog reports "No dialog is showing", fall back to dispatchKeyEvent.
        mock.fail("Page.handleJavaScriptDialog", "No dialog is showing");
        page.core()
            .record_open_dialog(PendingDialog::from_event(&json!({ "type": "alert" })));
        let keys_before = mock.calls_to("Input.dispatchKeyEvent").len();
        page.keyboard()
            .press(Key::Enter)
            .await
            .expect("falls back to key dispatch");
        assert!(mock.calls_to("Input.dispatchKeyEvent").len() > keys_before);
    }

    #[test]
    fn all_key_descriptors_are_non_empty() {
        for key in [
            Key::Enter,
            Key::Tab,
            Key::Escape,
            Key::Backspace,
            Key::Delete,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Insert,
            Key::Space,
            Key::Pause,
            Key::Shift,
            Key::Control,
            Key::Alt,
            Key::Meta,
            Key::F1,
            Key::F2,
            Key::F3,
            Key::F4,
            Key::F5,
            Key::F6,
            Key::F7,
            Key::F8,
            Key::F9,
            Key::F10,
            Key::F11,
            Key::F12,
            Key::NumPad0,
            Key::NumPad1,
            Key::NumPad2,
            Key::NumPad3,
            Key::NumPad4,
            Key::NumPad5,
            Key::NumPad6,
            Key::NumPad7,
            Key::NumPad8,
            Key::NumPad9,
            Key::Multiply,
            Key::Add,
            Key::Subtract,
            Key::Decimal,
            Key::Divide,
        ] {
            let (name, code, vk) = key.descriptor();
            assert!(!name.is_empty() && !code.is_empty() && vk > 0);
        }
    }
}

//! Mouse and keyboard input, delivered as trusted browser events.
//!
//! Clicks and keystrokes go through `Input.dispatchMouseEvent` and
//! `Input.dispatchKeyEvent`, so the page sees real (`isTrusted`) events rather
//! than ones synthesised by script. Reach these through [`Page::mouse`] and
//! [`Page::keyboard`], or let a `Locator` do it for you.

use std::time::Duration;

use serde_json::json;

use super::core::TabCore;
use super::types::Point;
use crate::error::SeleniumBaseError;

/// Pause between key presses, long enough for the page's handlers to run.
const KEY_DELAY: Duration = Duration::from_millis(8);

/// How many intermediate pointer moves a drag makes. HTML5 drag-and-drop
/// handlers only start once the pointer has actually travelled.
const DRAG_STEPS: u32 = 5;

/// Protocol command name for synthetic pointer events.
const DISPATCH_MOUSE_EVENT: &str = "Input.dispatchMouseEvent";

/// Protocol command name for synthetic keyboard events.
const DISPATCH_KEY_EVENT: &str = "Input.dispatchKeyEvent";

#[derive(serde::Serialize)]
struct KeyEventParams<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
    #[serde(
        rename = "windowsVirtualKeyCode",
        skip_serializing_if = "Option::is_none"
    )]
    windows_virtual_key_code: Option<u32>,
    #[serde(
        rename = "nativeVirtualKeyCode",
        skip_serializing_if = "Option::is_none"
    )]
    native_virtual_key_code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(rename = "unmodifiedText", skip_serializing_if = "Option::is_none")]
    unmodified_text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    modifiers: Option<u8>,
}

const SHIFT_DOWN_PARAMS: KeyEventParams<'static> = KeyEventParams {
    kind: "rawKeyDown",
    key: "Shift",
    code: Some("ShiftLeft"),
    windows_virtual_key_code: Some(16),
    native_virtual_key_code: Some(16),
    text: None,
    unmodified_text: None,
    modifiers: Some(8),
};

const SHIFT_UP_PARAMS: KeyEventParams<'static> = KeyEventParams {
    kind: "keyUp",
    key: "Shift",
    code: Some("ShiftLeft"),
    windows_virtual_key_code: Some(16),
    native_virtual_key_code: Some(16),
    text: None,
    unmodified_text: None,
    modifiers: Some(0),
};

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

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MouseEventParams<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    x: f64,
    y: f64,
    button: &'a str,
    buttons: u8,
    click_count: u8,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MouseWheelParams {
    #[serde(rename = "type")]
    kind: &'static str,
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
}

impl Mouse {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    fn event_params(
        kind: &str,
        at: Point,
        button: Option<Button>,
        pressed: u8,
        count: u8,
    ) -> MouseEventParams<'_> {
        MouseEventParams {
            kind,
            x: at.x,
            y: at.y,
            button: button.map_or("none", Button::protocol_name),
            buttons: pressed,
            click_count: count,
        }
    }

    async fn dispatch(
        &self,
        kind: &str,
        at: Point,
        button: Option<Button>,
        pressed: u8,
        count: u8,
    ) -> Result<(), SeleniumBaseError> {
        let params = Self::event_params(kind, at, button, pressed, count);
        self.tab
            .execute_typed(DISPATCH_MOUSE_EVENT, &params)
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

    /// Moves to `at` and presses `button` in one ordered pipeline so the move
    /// does not wait a full headless compositor frame before the press leaves.
    pub(crate) async fn move_and_down(
        &self,
        at: Point,
        button: Button,
    ) -> Result<(), SeleniumBaseError> {
        let commands = [
            (
                DISPATCH_MOUSE_EVENT,
                Self::event_params("mouseMoved", at, None, 0, 0),
            ),
            (
                DISPATCH_MOUSE_EVENT,
                Self::event_params("mousePressed", at, Some(button), button.mask(), 1),
            ),
        ];
        self.dispatch_ordered(&commands).await
    }

    /// Sends an ordered batch of mouse events, returning early if a JavaScript
    /// dialog opens and blocks the browser from answering the remaining input.
    async fn dispatch_ordered<P: serde::Serialize + Sync>(
        &self,
        commands: &[(&str, P)],
    ) -> Result<(), SeleniumBaseError> {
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
            res = self.tab.execute_ordered_typed_unit(commands) => {
                res?;
            }
            dialog = dialog_opened => {
                self.tab.record_open_dialog(dialog);
            }
        }
        Ok(())
    }

    /// Moves to `at` and presses and releases `button` `times` times.
    ///
    /// Chrome holds a pointer move back until the next frame (about 33 ms in
    /// headless mode) before it answers, but it delivers that move ahead of
    /// the press that follows. So all the events go out together, in order, and
    /// the page sees the same sequence as before, in under a millisecond
    /// instead of waiting a frame for the move.
    async fn click_n(&self, at: Point, button: Button, times: u8) -> Result<(), SeleniumBaseError> {
        if times == 1 {
            let commands = [
                (
                    DISPATCH_MOUSE_EVENT,
                    Self::event_params("mouseMoved", at, None, 0, 0),
                ),
                (
                    DISPATCH_MOUSE_EVENT,
                    Self::event_params("mousePressed", at, Some(button), button.mask(), 1),
                ),
                (
                    DISPATCH_MOUSE_EVENT,
                    Self::event_params("mouseReleased", at, Some(button), 0, 1),
                ),
            ];
            return self.dispatch_ordered(&commands).await;
        }
        let mut commands = Vec::with_capacity(1 + usize::from(times) * 2);
        commands.push((
            DISPATCH_MOUSE_EVENT,
            Self::event_params("mouseMoved", at, None, 0, 0),
        ));
        for count in 1..=times {
            commands.push((
                DISPATCH_MOUSE_EVENT,
                Self::event_params("mousePressed", at, Some(button), button.mask(), count),
            ));
            commands.push((
                DISPATCH_MOUSE_EVENT,
                Self::event_params("mouseReleased", at, Some(button), 0, count),
            ));
        }
        self.dispatch_ordered(&commands).await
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
    /// The initial move, press, interpolated moves and release are sent in one
    /// ordered pipeline so intermediate pointer moves do not each wait a frame
    /// round-trip before the next step leaves, while preserving the exact event
    /// sequence the page observes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn drag(&self, from: Point, to: Point) -> Result<(), SeleniumBaseError> {
        let capacity = usize::try_from(DRAG_STEPS).unwrap_or(0).saturating_add(3);
        let mut commands = Vec::with_capacity(capacity);
        commands.push((
            DISPATCH_MOUSE_EVENT,
            Self::event_params("mouseMoved", from, None, 0, 0),
        ));
        commands.push((
            DISPATCH_MOUSE_EVENT,
            Self::event_params(
                "mousePressed",
                from,
                Some(Button::Left),
                Button::Left.mask(),
                1,
            ),
        ));
        for step in 1..=DRAG_STEPS {
            let t = f64::from(step) / f64::from(DRAG_STEPS);
            let at = Point {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            };
            commands.push((
                DISPATCH_MOUSE_EVENT,
                Self::event_params("mouseMoved", at, Some(Button::Left), Button::Left.mask(), 0),
            ));
        }
        commands.push((
            DISPATCH_MOUSE_EVENT,
            Self::event_params("mouseReleased", to, Some(Button::Left), 0, 1),
        ));
        self.dispatch_ordered(&commands).await
    }

    /// Scrolls the wheel by `dx` / `dy` pixels with the pointer at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn wheel(&self, at: Point, dx: f64, dy: f64) -> Result<(), SeleniumBaseError> {
        let params = MouseWheelParams {
            kind: "mouseWheel",
            x: at.x,
            y: at.y,
            delta_x: dx,
            delta_y: dy,
        };
        self.tab
            .execute_typed(DISPATCH_MOUSE_EVENT, &params)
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
        let commands = [
            (
                DISPATCH_KEY_EVENT,
                KeyEventParams {
                    kind: if text.is_some() {
                        "keyDown"
                    } else {
                        "rawKeyDown"
                    },
                    key: name,
                    code: Some(code),
                    windows_virtual_key_code: Some(virtual_code),
                    native_virtual_key_code: Some(virtual_code),
                    text,
                    unmodified_text: None,
                    modifiers: None,
                },
            ),
            (
                DISPATCH_KEY_EVENT,
                KeyEventParams {
                    kind: "keyUp",
                    key: name,
                    code: Some(code),
                    windows_virtual_key_code: Some(virtual_code),
                    native_virtual_key_code: Some(virtual_code),
                    text: None,
                    unmodified_text: None,
                    modifiers: None,
                },
            ),
        ];
        self.tab.execute_ordered_typed_unit(&commands).await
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
        let mut chars = text.as_ref().chars().peekable();
        while let Some(ch) = chars.next() {
            self.type_char(ch).await?;
            if chars.peek().is_some() {
                tokio::time::sleep(KEY_DELAY).await;
            }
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
                let mut typed_buf = [0_u8; 4];
                let typed: &str = ch.encode_utf8(&mut typed_buf);
                let is_upper = ch.is_uppercase();
                let mut unmodified_buf = [0_u8; 4];
                let unmodified: &str = if ch.is_ascii_uppercase() {
                    ch.to_ascii_lowercase().encode_utf8(&mut unmodified_buf)
                } else {
                    typed
                };
                let modifiers = if is_upper { 8 } else { 0 };
                let down = KeyEventParams {
                    kind: "keyDown",
                    key: typed,
                    code: None,
                    windows_virtual_key_code: None,
                    native_virtual_key_code: None,
                    text: Some(typed),
                    unmodified_text: Some(unmodified),
                    modifiers: Some(modifiers),
                };
                let up = KeyEventParams {
                    kind: "keyUp",
                    key: typed,
                    code: None,
                    windows_virtual_key_code: None,
                    native_virtual_key_code: None,
                    text: None,
                    unmodified_text: None,
                    modifiers: Some(modifiers),
                };
                if is_upper {
                    let commands = [
                        (DISPATCH_KEY_EVENT, SHIFT_DOWN_PARAMS),
                        (DISPATCH_KEY_EVENT, down),
                        (DISPATCH_KEY_EVENT, up),
                        (DISPATCH_KEY_EVENT, SHIFT_UP_PARAMS),
                    ];
                    self.tab.execute_ordered_typed_unit(&commands).await
                } else {
                    let commands = [(DISPATCH_KEY_EVENT, down), (DISPATCH_KEY_EVENT, up)];
                    self.tab.execute_ordered_typed_unit(&commands).await
                }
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

    use serde_json::Value;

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
            handled.last().expect("slice should be non-empty").params,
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

#[cfg(test)]
mod drag_pipeline_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::Message;

    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::client::Client;
    use crate::sb_cdp::core::{BrowserCore, TabCore};
    use crate::sb_cdp::input::{DRAG_STEPS, Mouse};
    use crate::sb_cdp::launch::LaunchOptions;
    use crate::sb_cdp::page::Page;
    use crate::sb_cdp::types::{DEFAULT_TIMEOUT, Point};

    fn expected_drag_params(from: Point, to: Point) -> Vec<Value> {
        let mut expected = vec![
            json!({
                "type": "mouseMoved", "x": from.x, "y": from.y,
                "button": "none", "buttons": 0, "clickCount": 0,
            }),
            json!({
                "type": "mousePressed", "x": from.x, "y": from.y,
                "button": "left", "buttons": 1, "clickCount": 1,
            }),
        ];
        for step in 1..=DRAG_STEPS {
            let t = f64::from(step) / f64::from(DRAG_STEPS);
            expected.push(json!({
                "type": "mouseMoved",
                "x": from.x + (to.x - from.x) * t,
                "y": from.y + (to.y - from.y) * t,
                "button": "left",
                "buttons": 1,
                "clickCount": 0,
            }));
        }
        expected.push(json!({
            "type": "mouseReleased", "x": to.x, "y": to.y,
            "button": "left", "buttons": 0, "clickCount": 1,
        }));
        expected
    }

    async fn ws_tab_connected_to(url: &str) -> TabCore {
        let client = Arc::new(Client::connect(url).await.expect("connect loopback ws"));
        let browser = BrowserCore::from_parts(
            client,
            None,
            None,
            None,
            ("127.0.0.1".to_owned(), 0),
            url.to_owned(),
            LaunchOptions::default(),
        );
        TabCore::new(browser, Arc::from("T1"), Arc::from("S1"), DEFAULT_TIMEOUT)
    }

    #[tokio::test]
    async fn drag_preserves_exact_mouse_event_sequence_and_interpolation() {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(browser, Arc::from("T1"), Arc::from("S1"), DEFAULT_TIMEOUT);
        let from = Point { x: 10.0, y: 20.0 };
        let to = Point { x: 110.0, y: 70.0 };

        page.mouse().drag(from, to).await.expect("drag succeeds");

        let sent: Vec<Value> = mock
            .calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .map(|c| c.params)
            .collect();
        assert_eq!(
            sent.len(),
            usize::try_from(DRAG_STEPS).expect("convert value") + 3
        );
        assert_eq!(sent, expected_drag_params(from, to));
    }

    #[tokio::test]
    async fn drag_propagates_first_browser_error() {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(browser, Arc::from("T1"), Arc::from("S1"), DEFAULT_TIMEOUT);
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        mock.on("Input.dispatchMouseEvent", move |_| {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            if n == 3 {
                Err("intermediate step rejected".to_owned())
            } else if n == 5 {
                Err("later step rejected".to_owned())
            } else {
                Ok(json!({}))
            }
        });

        let error = page
            .mouse()
            .drag(Point { x: 0.0, y: 0.0 }, Point { x: 50.0, y: 50.0 })
            .await
            .expect_err("drag should fail when a step is rejected");

        assert!(
            error.to_string().contains("intermediate step rejected"),
            "expected first error, got: {error}"
        );
    }

    #[tokio::test]
    async fn drag_pipelines_all_events_over_websocket_before_first_reply() {
        let from = Point { x: 10.0, y: 20.0 };
        let to = Point { x: 110.0, y: 70.0 };
        let total_expected = usize::try_from(DRAG_STEPS).expect("convert value") + 3;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let url = format!("ws://{}", listener.local_addr().expect("local addr"));

        // Collect every drag frame before sending the first response; serial
        // dispatch would deadlock waiting for response #1.
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept ws");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("ws handshake");
            let mut received = Vec::with_capacity(total_expected);
            while received.len() < total_expected {
                let Some(Ok(Message::Text(text))) = socket.next().await else {
                    panic!("socket closed after {} frames", received.len());
                };
                received.push(serde_json::from_str::<Value>(&text).expect("valid json"));
            }
            for frame in &received {
                let reply = json!({ "id": frame["id"], "result": {} }).to_string();
                socket
                    .send(Message::Text(reply.into()))
                    .await
                    .expect("send reply");
            }
            received
        });

        let tab = ws_tab_connected_to(&url).await;
        let mouse = Mouse::new(tab);
        tokio::time::timeout(Duration::from_secs(3), mouse.drag(from, to))
            .await
            .expect("pipelined drag must not wait on intermediate replies")
            .expect("drag succeeds");

        let received = server.await.expect("server task finishes");
        assert_eq!(received.len(), total_expected);
        let params: Vec<Value> = received
            .iter()
            .map(|frame| {
                assert_eq!(frame["method"], "Input.dispatchMouseEvent");
                assert_eq!(frame["sessionId"], "S1");
                frame["params"].clone()
            })
            .collect();
        assert_eq!(params, expected_drag_params(from, to));
    }

    #[tokio::test]
    async fn drag_unblocks_and_records_dialog_when_drop_opens_modal() {
        let total_expected = usize::try_from(DRAG_STEPS).expect("convert value") + 3;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let url = format!("ws://{}", listener.local_addr().expect("local addr"));

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept ws");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("ws handshake");
            for _ in 0..total_expected {
                let Some(Ok(Message::Text(_))) = socket.next().await else {
                    return;
                };
            }
            let event = json!({
                "method": "Page.javascriptDialogOpening",
                "sessionId": "S1",
                "params": { "type": "confirm", "message": "Move item?" },
            })
            .to_string();
            let _ = socket.send(Message::Text(event.into())).await;
            std::future::pending::<()>().await;
        });

        let tab = ws_tab_connected_to(&url).await;
        let mouse = Mouse::new(tab.clone());
        tokio::time::timeout(
            Duration::from_secs(3),
            mouse.drag(Point { x: 0.0, y: 0.0 }, Point { x: 40.0, y: 40.0 }),
        )
        .await
        .expect("dialog event unblocks drag")
        .expect("drag succeeds");

        let dialog = tab.take_open_dialog().expect("dialog recorded on tab");
        assert_eq!(dialog.kind, "confirm");
        server.abort();
    }
}
